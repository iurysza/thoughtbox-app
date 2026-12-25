//! Cancelable HTTP/HTTPS transport, request deadlines, and SSE-aware watchdog for [`super::AiClient`].
//!
//! Plain HTTP (`TcpStream`) polls in short 200 ms slices so cancellation (`CancelToken`),
//! idle silence, first-content-token deadlines, and total wall-clock deadlines drop the
//! socket immediately (sending TCP FIN so local servers like Ollama abort llama.cpp work).
//! HTTPS (`/usr/bin/curl`) runs a lightweight watcher that kills and reaps the child
//! process immediately on cancellation or deadline expiration.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{AiError, DEFAULT_IDLE, OfflineReason, Web, host_is_nearby};

/// Hard wall-clock cap from request start to completion.
pub const DEFAULT_TOTAL_TIMEOUT: Duration = Duration::from_secs(60);
/// Max wait from request start until the first visible content token arrives
/// (accommodates ~38 s local cold-start model load while preventing multi-minute hangs).
pub const DEFAULT_FIRST_CONTENT_TIMEOUT: Duration = Duration::from_secs(45);
/// Max wait after the first reasoning-only SSE chunk before visible content must arrive.
pub const DEFAULT_REASONING_TIMEOUT: Duration = Duration::from_secs(25);

const TCP_POLL_SLICE: Duration = Duration::from_millis(200);
const CURL_POLL_SLICE: Duration = Duration::from_millis(50);

/// Cooperative cancellation handle shared between UI actions and in-flight AI transport.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Timeouts enforced across an AI HTTP request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestTimeouts {
    /// Max silence between bytes received from the server.
    pub idle: Duration,
    /// Hard wall-clock deadline for the entire request.
    pub total: Duration,
    /// Max time from request start until the first visible content token arrives.
    pub first_content: Duration,
    /// Max time after the first reasoning-only chunk until visible content arrives.
    pub reasoning_without_content: Duration,
}

impl Default for RequestTimeouts {
    fn default() -> Self {
        Self {
            idle: DEFAULT_IDLE,
            total: DEFAULT_TOTAL_TIMEOUT,
            first_content: DEFAULT_FIRST_CONTENT_TIMEOUT,
            reasoning_without_content: DEFAULT_REASONING_TIMEOUT,
        }
    }
}

impl RequestTimeouts {
    /// Uniform timeout for simple non-streaming metadata requests (e.g. `GET /models`).
    pub fn simple(timeout: Duration) -> Self {
        Self {
            idle: timeout,
            total: timeout,
            first_content: timeout,
            reasoning_without_content: timeout,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AbortKind {
    Cancelled,
    Timeout,
}

impl AbortKind {
    pub(super) fn into_error(self) -> AiError {
        match self {
            Self::Cancelled => AiError::Cancelled,
            Self::Timeout => AiError::Timeout,
        }
    }
}

struct WatchState {
    last_activity: Instant,
    saw_content: bool,
    first_reasoning_at: Option<Instant>,
    aborted: Option<AbortKind>,
}

/// Shared deadline & cancellation tracker passed into both transport and SSE line loops.
#[derive(Clone)]
pub(super) struct RequestWatch {
    cancel: CancelToken,
    timeouts: RequestTimeouts,
    started: Instant,
    state: Arc<Mutex<WatchState>>,
}

impl RequestWatch {
    pub(super) fn new(timeouts: RequestTimeouts, cancel: CancelToken) -> Self {
        Self::with_start(timeouts, cancel, Instant::now())
    }

    pub(super) fn with_start(
        timeouts: RequestTimeouts,
        cancel: CancelToken,
        started: Instant,
    ) -> Self {
        let now = Instant::now();
        Self {
            cancel,
            timeouts,
            started,
            state: Arc::new(Mutex::new(WatchState {
                last_activity: now,
                saw_content: false,
                first_reasoning_at: None,
                aborted: None,
            })),
        }
    }

    /// Marks non-streaming metadata calls as not waiting for SSE content tokens.
    pub(super) fn for_metadata(timeout: Duration, cancel: CancelToken) -> Self {
        let watch = Self::new(RequestTimeouts::simple(timeout), cancel);
        watch.note_content();
        watch
    }

    pub(super) fn note_activity(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.last_activity = Instant::now();
    }

    pub(super) fn note_content(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.saw_content = true;
        state.last_activity = Instant::now();
    }

    pub(super) fn note_reasoning(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        state.first_reasoning_at.get_or_insert(now);
        state.last_activity = now;
    }

    pub(super) fn check(&self) -> Option<AbortKind> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(kind) = state.aborted {
            return Some(kind);
        }
        if self.cancel.is_cancelled() {
            state.aborted = Some(AbortKind::Cancelled);
            return Some(AbortKind::Cancelled);
        }
        let now = Instant::now();
        let total_expired = now >= self.started + self.timeouts.total;
        let idle_expired = now >= state.last_activity + self.timeouts.idle;
        let first_content_expired = !state.saw_content
            && (now >= self.started + self.timeouts.first_content
                || state
                    .first_reasoning_at
                    .is_some_and(|at| now >= at + self.timeouts.reasoning_without_content));
        if total_expired || idle_expired || first_content_expired {
            state.aborted = Some(AbortKind::Timeout);
            return Some(AbortKind::Timeout);
        }
        None
    }

    pub(super) fn aborted(&self) -> Option<AbortKind> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(kind) = state.aborted {
            return Some(kind);
        }
        drop(state);
        self.cancel.is_cancelled().then_some(AbortKind::Cancelled)
    }

    fn next_deadline(&self) -> Instant {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut deadline =
            (self.started + self.timeouts.total).min(state.last_activity + self.timeouts.idle);
        if !state.saw_content {
            deadline = deadline.min(self.started + self.timeouts.first_content);
            if let Some(at) = state.first_reasoning_at {
                deadline = deadline.min(at + self.timeouts.reasoning_without_content);
            }
        }
        deadline
    }

    fn remaining(&self) -> Duration {
        self.next_deadline()
            .saturating_duration_since(Instant::now())
    }
}

pub(super) fn io_error(error: &io::Error) -> AiError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => AiError::Timeout,
        io::ErrorKind::ConnectionRefused
        | io::ErrorKind::NotFound
        | io::ErrorKind::HostUnreachable
        | io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::AddrNotAvailable => AiError::Unreachable,
        _ => AiError::Lost,
    }
}

fn close_stream(stream: TcpStream) {
    match stream.shutdown(Shutdown::Both) {
        Ok(()) => {}
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotConnected
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
            ) => {}
        Err(err) => eprintln!("thoughtbox: tcp shutdown failed: {err}"),
    }
    drop(stream);
}

/// Polling `TcpStream` reader that wakes every 200 ms to honor cancellation and deadlines,
/// shutting down and dropping the socket immediately on abort.
struct WatchfulTcpReader {
    stream: Option<TcpStream>,
    watch: RequestWatch,
}

impl WatchfulTcpReader {
    fn new(stream: TcpStream, watch: RequestWatch) -> Self {
        Self {
            stream: Some(stream),
            watch,
        }
    }

    fn drop_stream(&mut self) {
        if let Some(stream) = self.stream.take() {
            close_stream(stream);
        }
    }
}

impl Drop for WatchfulTcpReader {
    fn drop(&mut self) {
        self.drop_stream();
    }
}

impl Read for WatchfulTcpReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(abort) = self.watch.check() {
                self.drop_stream();
                return Err(abort_io_error(abort));
            }
            let remaining = self.watch.remaining();
            if remaining.is_zero() {
                self.drop_stream();
                let abort = self.watch.check().unwrap_or(AbortKind::Timeout);
                return Err(abort_io_error(abort));
            }
            let Some(stream) = self.stream.as_mut() else {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"));
            };
            stream.set_read_timeout(Some(remaining.min(TCP_POLL_SLICE)))?;
            match stream.read(buf) {
                Ok(n) => {
                    if n > 0 {
                        self.watch.note_activity();
                    }
                    return Ok(n);
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }
}

fn abort_io_error(abort: AbortKind) -> io::Error {
    match abort {
        // Must NOT use `ErrorKind::Interrupted` because `BufRead::read_line`/`read_until`
        // and `Read::read_to_end` silently retry `Interrupted` in an infinite loop.
        AbortKind::Cancelled => {
            io::Error::new(io::ErrorKind::ConnectionAborted, "request cancelled")
        }
        AbortKind::Timeout => io::Error::new(io::ErrorKind::TimedOut, "request timed out"),
    }
}

/// Wrapper around `ChildStdout` that updates `RequestWatch` activity whenever bytes arrive.
struct ActivityReader<R> {
    inner: R,
    watch: RequestWatch,
}

impl<R: Read> Read for ActivityReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.inner.read(buf)?;
        if got > 0 {
            self.watch.note_activity();
        }
        Ok(got)
    }
}

fn kill_child(slot: &Mutex<Option<Child>>) {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = guard.as_mut() {
        match child.kill() {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::InvalidInput => {}
            Err(err) => eprintln!("thoughtbox: curl kill failed: {err}"),
        }
    }
}

/// Manages a running `/usr/bin/curl` child plus a watchdog thread that kills it on cancel/deadline.
struct CurlGuard {
    child: Arc<Mutex<Option<Child>>>,
    stderr: Option<ChildStderr>,
    stop: Arc<(Mutex<bool>, Condvar)>,
    watcher: Option<JoinHandle<()>>,
}

impl CurlGuard {
    fn start(mut child: Child, watch: RequestWatch) -> Self {
        let stderr = child.stderr.take();
        let child_slot = Arc::new(Mutex::new(Some(child)));
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let child_bg = Arc::clone(&child_slot);
        let stop_bg = Arc::clone(&stop);
        let watcher = thread::spawn(move || {
            let (lock, cvar) = &*stop_bg;
            loop {
                if watch.check().is_some() {
                    kill_child(&child_bg);
                    return;
                }
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if *guard {
                    return;
                }
                let (guard, _) = cvar
                    .wait_timeout(guard, CURL_POLL_SLICE)
                    .unwrap_or_else(|e| e.into_inner());
                if *guard {
                    return;
                }
            }
        });
        Self {
            child: child_slot,
            stderr,
            stop,
            watcher: Some(watcher),
        }
    }

    fn finish(&mut self, force_kill: bool) -> (Option<i32>, String) {
        let (lock, cvar) = &*self.stop;
        {
            let mut stopped = lock.lock().unwrap_or_else(|e| e.into_inner());
            *stopped = true;
            cvar.notify_all();
        }
        if force_kill {
            kill_child(&self.child);
        }
        if let Some(watcher) = self.watcher.take()
            && let Err(err) = watcher.join()
        {
            eprintln!("thoughtbox: curl watcher panicked: {err:?}");
        }
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        let code = child.and_then(|mut c| match c.wait() {
            Ok(status) => status.code(),
            Err(err) => {
                eprintln!("thoughtbox: curl wait failed: {err}");
                None
            }
        });
        let mut said = String::new();
        if let Some(mut stderr) = self.stderr.take()
            && let Err(err) = stderr.read_to_string(&mut said)
        {
            eprintln!("thoughtbox: curl stderr read failed: {err}");
        }
        (code, said)
    }
}

impl Drop for CurlGuard {
    fn drop(&mut self) {
        if self.watcher.is_some()
            || self
                .child
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
        {
            self.finish(true);
        }
    }
}

pub(super) struct Response {
    pub(super) status: u16,
    pub(super) mime: String,
    pub(super) body: Box<dyn BufRead>,
    watch: RequestWatch,
    /// curl child + watchdog, to be reaped once the body is read or dropped.
    curl: Option<CurlGuard>,
}

impl Response {
    /// After the body: reports cancellation/timeout first, then curl's exit code.
    pub(super) fn finish(mut self) -> Option<AiError> {
        // Drop the body reader first so sockets/pipes close before waiting on curl.
        self.body = Box::new(io::empty());
        if let Some(abort) = self.watch.aborted() {
            if let Some(mut curl) = self.curl.take() {
                curl.finish(true);
            }
            return Some(abort.into_error());
        }
        let mut curl = self.curl.take()?;
        let (code, said) = curl.finish(false);
        if let Some(abort) = self.watch.aborted() {
            return Some(abort.into_error());
        }
        curl_error(code, &said)
    }

    pub(super) fn watch(&self) -> &RequestWatch {
        &self.watch
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        // Ensure body reader (TcpStream / ChildStdout) closes before CurlGuard kills & reaps.
        self.body = Box::new(io::empty());
        if let Some(mut curl) = self.curl.take() {
            curl.finish(true);
        }
    }
}

pub(super) fn exchange(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    watch: RequestWatch,
) -> Result<Response, AiError> {
    if let Some(abort) = watch.check() {
        return Err(abort.into_error());
    }
    let web = Web::parse(url).ok_or(AiError::Offline(OfflineReason::NotAnAddress))?;
    if web.https {
        exchange_curl(method, url, headers, body, watch, false)
    } else if host_is_nearby(&web.host) {
        exchange_plain(method, &web, headers, body, watch)
    } else {
        Err(AiError::Offline(OfflineReason::InTheClear))
    }
}

pub(super) fn exchange_plain(
    method: &str,
    web: &Web,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    watch: RequestWatch,
) -> Result<Response, AiError> {
    if let Some(abort) = watch.check() {
        return Err(abort.into_error());
    }
    let addresses: Vec<_> = (web.host.as_str(), web.port)
        .to_socket_addrs()
        .map_err(|_| AiError::Unreachable)?
        .collect();
    let mut connected: Option<TcpStream> = None;
    let mut last_connect_err: Option<io::Error> = None;
    for addr in &addresses {
        if let Some(abort) = watch.check() {
            return Err(abort.into_error());
        }
        let connect_budget = watch.remaining().min(Duration::from_secs(15));
        if connect_budget.is_zero() {
            return Err(watch
                .check()
                .map_or(AiError::Timeout, AbortKind::into_error));
        }
        match TcpStream::connect_timeout(addr, connect_budget) {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(err) => last_connect_err = Some(err),
        }
    }
    let mut stream = match connected {
        Some(stream) => stream,
        None => {
            if let Some(abort) = watch.check() {
                return Err(abort.into_error());
            }
            return Err(last_connect_err
                .as_ref()
                .map_or(AiError::Unreachable, |err| match err.kind() {
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => AiError::Timeout,
                    _ => AiError::Unreachable,
                }));
        }
    };
    if let Some(abort) = watch.check() {
        close_stream(stream);
        return Err(abort.into_error());
    }
    let write_budget = watch.remaining().max(Duration::from_millis(1));
    stream
        .set_write_timeout(Some(write_budget))
        .map_err(|e| io_error(&e))?;
    let target = if web.path.is_empty() { "/" } else { &web.path };
    let query = web.rest.split('#').next().unwrap_or("");
    let mut head = format!(
        "{method} {target}{query} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: Thoughtbox\r\n",
        web.host_header()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    if let Err(err) = stream.write_all(head.as_bytes()) {
        close_stream(stream);
        return Err(watch
            .aborted()
            .map_or_else(|| io_error(&err), AbortKind::into_error));
    }
    if let Some(body) = body
        && let Err(err) = stream.write_all(body)
    {
        close_stream(stream);
        return Err(watch
            .aborted()
            .map_or_else(|| io_error(&err), AbortKind::into_error));
    }
    let mut reader = BufReader::new(WatchfulTcpReader::new(stream, watch.clone()));
    let (status, fields) = match read_head(&mut reader) {
        Ok(Some(head)) => head,
        Ok(None) => {
            return Err(watch.aborted().map_or(AiError::Lost, AbortKind::into_error));
        }
        Err(err) => {
            return Err(watch.aborted().map_or(err, AbortKind::into_error));
        }
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let mime = mime_of(field("content-type"));
    let body: Box<dyn BufRead> =
        if field("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
            Box::new(BufReader::new(Chunked {
                inner: reader,
                left: 0,
                done: false,
            }))
        } else if let Some(length) = field("content-length").and_then(|v| v.parse::<u64>().ok()) {
            Box::new(reader.take(length))
        } else {
            Box::new(reader)
        };
    Ok(Response {
        status,
        mime,
        body,
        watch,
        curl: None,
    })
}

fn mime_of(content_type: Option<&str>) -> String {
    content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

type Head = (u16, Vec<(String, String)>);

fn read_head(reader: &mut impl BufRead) -> Result<Option<Head>, AiError> {
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|e| io_error(&e))?;
        if read == 0 {
            return Ok(None);
        }
        let status: u16 = line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or(AiError::Lost)?;
        let mut fields = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).map_err(|e| io_error(&e))? == 0 {
                return Err(AiError::Lost);
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                fields.push((name.trim().to_string(), value.trim().to_string()));
            }
        }
        if !(100..200).contains(&status) {
            return Ok(Some((status, fields)));
        }
    }
}

/// Reads a chunked body as it arrives.
struct Chunked<R> {
    inner: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut line = String::new();
            if self.inner.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let size = line.trim().split(';').next().unwrap_or("").trim();
            self.left = usize::from_str_radix(size, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let want = buf.len().min(self.left);
        let got = self.inner.read(&mut buf[..want])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= got;
        if self.left == 0 {
            let mut end = [0u8; 2];
            self.inner.read_exact(&mut end)?;
        }
        Ok(got)
    }
}

/// curl's config syntax for one quoted value.
fn curl_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What curl reads on its standard input: the address, headers (the key among them) and
/// the body, so none of it shows in the process list.
pub(super) fn curl_config(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> String {
    let mut config = format!(
        "url = {}\nrequest = {}\n",
        curl_quote(url),
        curl_quote(method)
    );
    // No `Expect: 100-continue` pause before a large body.
    config.push_str("header = \"Expect:\"\n");
    for (name, value) in headers {
        config.push_str(&format!(
            "header = {}\n",
            curl_quote(&format!("{name}: {value}"))
        ));
    }
    if let Some(body) = body {
        config.push_str(&format!(
            "data-binary = {}\n",
            curl_quote(&String::from_utf8_lossy(body))
        ));
    }
    config
}

pub(super) fn exchange_curl(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    watch: RequestWatch,
    allow_http: bool,
) -> Result<Response, AiError> {
    if let Some(abort) = watch.check() {
        return Err(abort.into_error());
    }
    let idle_seconds = watch.timeouts.idle.as_secs().max(1).to_string();
    let total_seconds = watch.timeouts.total.as_secs().max(1).to_string();
    let mut child = Command::new(crate::platform::copy("/usr/bin/curl", "curl"))
        .args([
            "--silent",
            "--show-error",
            "--no-buffer",
            "--dump-header",
            "-",
        ])
        .args(["--proto", if allow_http { "=http,https" } else { "=https" }])
        .args([
            "--connect-timeout",
            "15",
            "--max-time",
            &total_seconds,
            "--speed-limit",
            "1",
            "--speed-time",
        ])
        .arg(&idle_seconds)
        .args(["--user-agent", "Thoughtbox", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AiError::Other(e.to_string()))?;
    let config = curl_config(method, url, headers, body);
    let stdin_result = match child.stdin.take() {
        Some(mut stdin) => stdin.write_all(config.as_bytes()).map_err(|e| io_error(&e)),
        None => Err(AiError::Lost),
    };
    if let Err(err) = stdin_result {
        if let Err(kill_err) = child.kill()
            && kill_err.kind() != io::ErrorKind::InvalidInput
        {
            eprintln!("thoughtbox: curl stdin cleanup kill failed: {kill_err}");
        }
        if let Err(wait_err) = child.wait() {
            eprintln!("thoughtbox: curl stdin cleanup wait failed: {wait_err}");
        }
        return Err(err);
    }
    let Some(stdout) = child.stdout.take() else {
        if let Err(kill_err) = child.kill()
            && kill_err.kind() != io::ErrorKind::InvalidInput
        {
            eprintln!("thoughtbox: curl stdout cleanup kill failed: {kill_err}");
        }
        if let Err(wait_err) = child.wait() {
            eprintln!("thoughtbox: curl stdout cleanup wait failed: {wait_err}");
        }
        return Err(AiError::Lost);
    };
    let mut guard = CurlGuard::start(child, watch.clone());
    let mut reader = BufReader::new(ActivityReader {
        inner: stdout,
        watch: watch.clone(),
    });
    let head = read_head(&mut reader);
    let (status, fields) = match head {
        Ok(Some(head)) => head,
        other => {
            drop(reader);
            if let Some(abort) = watch.aborted() {
                guard.finish(true);
                return Err(abort.into_error());
            }
            let (status, said) = guard.finish(false);
            if let Some(abort) = watch.aborted() {
                return Err(abort.into_error());
            }
            return Err(curl_error(status, &said).unwrap_or(match other {
                Err(error) => error,
                _ => AiError::Lost,
            }));
        }
    };
    let mime = mime_of(
        fields
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.as_str()),
    );
    Ok(Response {
        status,
        mime,
        body: Box::new(reader),
        watch,
        curl: Some(guard),
    })
}

fn curl_error(code: Option<i32>, said: &str) -> Option<AiError> {
    match code? {
        0 => None,
        6 | 7 => Some(AiError::Unreachable),
        28 => Some(AiError::Timeout),
        35 | 51 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 => {
            Some(AiError::Insecure)
        }
        18 | 52 | 55 | 56 | 92 => Some(AiError::Lost),
        code => Some(AiError::Other(format!(
            "curl exited {code}: {}",
            said.trim()
        ))),
    }
}

#[cfg(test)]
#[path = "ai_transport_tests.rs"]
mod ai_transport_tests;
