//! Local Unix-domain socket server for the `thoughtbox` CLI.
//! `ControlServer.swift`: newline-delimited JSON-RPC, one request per connection, a lock
//! file that keeps a second instance off a live socket, replay of repeated mutating
//! requests, and a drain on quit that refuses new requests while in-flight ones finish.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

pub const ALLOWED_METHODS: [&str; 12] = [
    "windows",
    "doc.read",
    "review.list",
    "review.comment",
    "review.suggest",
    "review.batch",
    "review.focus",
    "review.resolve",
    "review.delete",
    "review.clear",
    "review.open",
    "review.close",
];

const MUTATING_METHODS: [&str; 6] = [
    "review.comment",
    "review.suggest",
    "review.batch",
    "review.resolve",
    "review.delete",
    "review.clear",
];

/// Failures that may succeed on retry, so their answers are not replayed.
const TRANSIENT_CODES: [&str; 6] = [
    "not_ready",
    "shutting_down",
    "timeout",
    "no_window",
    "unknown_window",
    "bridge_error",
];

const MAX_REQUEST_BYTES: u64 = 4 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(15);
/// `sizeof(sockaddr_un.sun_path)` on macOS.
pub const SUN_PATH_LEN: usize = 104;

#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub details: Map<String, Value>,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            details: Map::new(),
        }
    }

    pub fn to_json(&self) -> Value {
        let mut out = self.details.clone();
        out.insert("code".into(), json!(self.code));
        out.insert("message".into(), json!(self.message));
        Value::Object(out)
    }
}

pub type Handler =
    Arc<dyn Fn(&str, &Map<String, Value>) -> Result<Map<String, Value>, RpcError> + Send + Sync>;

#[derive(Debug)]
pub enum StartError {
    AlreadyRunning(PathBuf),
    PathTooLong(PathBuf, usize),
    Io(&'static str, io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::AlreadyRunning(path) => {
                write!(
                    f,
                    "Another Thoughtbox is already listening at {}.",
                    path.display()
                )
            }
            StartError::PathTooLong(path, most) => {
                write!(
                    f,
                    "Control socket path exceeds {most} bytes: {}",
                    path.display()
                )
            }
            StartError::Io(call, err) => write!(f, "{call} failed: {err}"),
        }
    }
}

impl std::error::Error for StartError {}

/// Whether the server takes new requests, and how many are under way.
struct Lifecycle {
    state: Mutex<(bool, usize)>,
    wake_tx: UnixStream,
}

impl Lifecycle {
    fn new(wake_tx: UnixStream) -> Self {
        Self {
            state: Mutex::new((false, 0)),
            wake_tx,
        }
    }

    fn begin(&self) -> bool {
        let mut state = self.state.lock().expect("lifecycle lock");
        if state.0 {
            return false;
        }
        state.1 += 1;
        true
    }

    fn end(&self) {
        let drained = {
            let mut state = self.state.lock().expect("lifecycle lock");
            state.1 -= 1;
            state.0 && state.1 == 0
        };
        if drained {
            self.wake();
        }
    }

    fn quit(&self) {
        let drained = {
            let mut state = self.state.lock().expect("lifecycle lock");
            state.0 = true;
            state.1 == 0
        };
        if drained {
            self.wake();
        }
    }

    fn drained(&self) -> bool {
        let state = self.state.lock().expect("lifecycle lock");
        state.0 && state.1 == 0
    }

    fn wake(&self) {
        if let Err(err) = (&self.wake_tx).write(&[1u8])
            && err.kind() != io::ErrorKind::WouldBlock
        {
            eprintln!("[control] wake failed: {err}");
        }
    }
}

struct InFlightGuard<'a>(&'a Lifecycle);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Ends the server: new requests get `shutting_down`, in-flight ones finish, then
/// [`Server::run`] returns.
#[derive(Clone)]
pub struct QuitHandle(Arc<Lifecycle>);

impl QuitHandle {
    pub fn quit(&self) {
        self.0.quit();
    }
}

enum Entry {
    InFlight,
    Done {
        body: Map<String, Value>,
        cacheable: bool,
        at: Instant,
    },
}

/// Remembers answers to mutating requests by id for a minute (at most 128).
struct Dedup {
    state: Mutex<(HashMap<String, Entry>, VecDeque<String>)>,
    changed: Condvar,
}

enum Decision {
    Execute,
    Replay(Map<String, Value>),
}

const DEDUP_CAPACITY: usize = 128;
const DEDUP_TTL: Duration = Duration::from_secs(60);

impl Dedup {
    fn new() -> Self {
        Self {
            state: Mutex::new((HashMap::new(), VecDeque::new())),
            changed: Condvar::new(),
        }
    }

    fn begin(&self, key: &str) -> Decision {
        let mut state = self.state.lock().expect("dedup lock");
        loop {
            let (entries, order) = &mut *state;
            let now = Instant::now();
            order.retain(|k| match entries.get(k) {
                Some(Entry::Done { at, .. }) if now.duration_since(*at) > DEDUP_TTL => {
                    entries.remove(k);
                    false
                }
                _ => true,
            });
            match entries.get(key) {
                Some(Entry::InFlight) => {
                    state = self.changed.wait(state).expect("dedup lock");
                }
                Some(Entry::Done {
                    body,
                    cacheable: true,
                    ..
                }) => return Decision::Replay(body.clone()),
                Some(Entry::Done {
                    cacheable: false, ..
                })
                | None => {
                    entries.insert(key.to_string(), Entry::InFlight);
                    order.retain(|k| k != key);
                    order.push_back(key.to_string());
                    while order.len() > DEDUP_CAPACITY {
                        if let Some(old) = order.pop_front() {
                            entries.remove(&old);
                        }
                    }
                    return Decision::Execute;
                }
            }
        }
    }

    fn complete(&self, key: &str, body: &Map<String, Value>, cacheable: bool) {
        let mut state = self.state.lock().expect("dedup lock");
        state.0.insert(
            key.to_string(),
            Entry::Done {
                body: body.clone(),
                cacheable,
                at: Instant::now(),
            },
        );
        self.changed.notify_all();
    }
}

pub struct Server {
    socket_path: PathBuf,
    lock_path: PathBuf,
    listener: UnixListener,
    wake_rx: UnixStream,
    _lock: File,
    life: Arc<Lifecycle>,
    dedup: Arc<Dedup>,
}

impl Server {
    /// Takes `<socket>.lock`, replaces a stale socket file and listens.
    pub fn start(socket_path: &Path) -> Result<Self, StartError> {
        if socket_path.as_os_str().len() >= SUN_PATH_LEN {
            return Err(StartError::PathTooLong(
                socket_path.to_path_buf(),
                SUN_PATH_LEN - 1,
            ));
        }
        if let Some(parent) = socket_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| StartError::Io("create directory", e))?;
        }
        let mut lock_path = socket_path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock_path = PathBuf::from(lock_path);
        let lock = acquire_lock(&lock_path, socket_path)?;

        let (wake_rx, wake_tx) =
            UnixStream::pair().map_err(|e| StartError::Io("wake socketpair", e))?;
        wake_rx
            .set_nonblocking(true)
            .map_err(|e| StartError::Io("wake nonblocking", e))?;
        wake_tx
            .set_nonblocking(true)
            .map_err(|e| StartError::Io("wake nonblocking", e))?;

        // Holding the lock: a socket file left here is stale, from an earlier crash.
        let _ = fs::remove_file(socket_path);
        let listener = UnixListener::bind(socket_path).map_err(|e| StartError::Io("bind", e))?;
        let _ = fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600));
        listener
            .set_nonblocking(true)
            .map_err(|e| StartError::Io("listen", e))?;

        Ok(Self {
            socket_path: socket_path.to_path_buf(),
            lock_path,
            listener,
            wake_rx,
            _lock: lock,
            life: Arc::new(Lifecycle::new(wake_tx)),
            dedup: Arc::new(Dedup::new()),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn quit_handle(&self) -> QuitHandle {
        QuitHandle(Arc::clone(&self.life))
    }

    /// Serves until quit and drained, then removes the socket and lock files.
    pub fn run(self, handler: Handler) {
        loop {
            if self.life.drained() {
                break;
            }
            loop {
                if self.life.drained() {
                    break;
                }
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        let handler = Arc::clone(&handler);
                        let life = Arc::clone(&self.life);
                        let dedup = Arc::clone(&self.dedup);
                        thread::spawn(move || serve_client(stream, &handler, &life, &dedup));
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        eprintln!("[control] accept failed: {err}");
                        #[expect(
                            clippy::disallowed_methods,
                            reason = "control-socket server thread backoff after accept error to prevent busy-spin"
                        )]
                        thread::sleep(Duration::from_millis(50));
                        break;
                    }
                }
            }
            if self.life.drained() {
                break;
            }
            match wait_readable(&self.listener, &self.wake_rx) {
                Ok(wake_ready) => {
                    if wake_ready {
                        drain_wake(&self.wake_rx);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => {
                    eprintln!("[control] poll failed: {err}");
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "control-socket server thread backoff after poll error to prevent busy-spin"
                    )]
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
        let _ = fs::remove_file(&self.socket_path);
        let _ = fs::remove_file(&self.lock_path);
    }
}

#[repr(C)]
struct PollFd {
    fd: RawFd,
    events: i16,
    revents: i16,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
))]
type Nfds = u32;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
)))]
type Nfds = usize;

const POLLIN: i16 = 0x0001;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: Nfds, timeout: i32) -> i32;
}

/// Blocks until either `listener` has a pending connection or `wake_rx` signals shutdown.
/// Returns `Ok(true)` when `wake_rx` reported readiness.
fn wait_readable(listener: &UnixListener, wake_rx: &UnixStream) -> io::Result<bool> {
    let mut fds = [
        PollFd {
            fd: listener.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: wake_rx.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
    ];
    // SAFETY: `fds` is a valid 2-element `PollFd` array whose descriptors remain
    // open for the duration of this synchronous `poll(2)` call.
    let rc = unsafe { poll(fds.as_mut_ptr(), fds.len() as Nfds, -1) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(fds[1].revents != 0)
    }
}

fn drain_wake(wake_rx: &UnixStream) {
    let mut buf = [0u8; 64];
    loop {
        match (&*wake_rx).read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
            Err(err) => {
                eprintln!("[control] wake read failed: {err}");
                break;
            }
        }
    }
}

fn acquire_lock(lock_path: &Path, socket_path: &Path) -> Result<File, StartError> {
    for _ in 0..5 {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|e| StartError::Io("open lock", e))?;
        let _ = fs::set_permissions(lock_path, fs::Permissions::from_mode(0o600));
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                return Err(StartError::AlreadyRunning(socket_path.to_path_buf()));
            }
            Err(fs::TryLockError::Error(e)) => return Err(StartError::Io("flock", e)),
        }
        // The previous owner unlinks the lock file on stop; retake it if it was replaced.
        let held = file.metadata().map_err(|e| StartError::Io("fstat", e))?;
        if let Ok(named) = fs::metadata(lock_path)
            && named.ino() == held.ino()
            && named.dev() == held.dev()
        {
            return Ok(file);
        }
    }
    Err(StartError::AlreadyRunning(socket_path.to_path_buf()))
}

fn read_request(stream: &UnixStream) -> Option<Vec<u8>> {
    let mut reader = BufReader::new(stream.take(MAX_REQUEST_BYTES));
    let mut line = Vec::new();
    match reader.read_until(b'\n', &mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => {
            if line.last() == Some(&b'\n') {
                line.pop();
            } else if line.len() as u64 >= MAX_REQUEST_BYTES {
                return None;
            }
            if line.is_empty() { None } else { Some(line) }
        }
    }
}

fn send(stream: &mut UnixStream, payload: &Value) {
    let mut bytes = serde_json::to_vec(payload).unwrap_or_else(|_| {
        br#"{"id":null,"ok":false,"error":{"code":"encode_error","message":"Could not encode response."}}"#.to_vec()
    });
    bytes.push(b'\n');
    let _ = stream.write_all(&bytes);
    let _ = stream.flush();
}

fn refuse(stream: &mut UnixStream, id: Value, code: &str, message: &str) {
    send(
        stream,
        &json!({ "id": id, "ok": false, "error": RpcError::new(code, message).to_json() }),
    );
}

fn request_key(id: &Value) -> Option<String> {
    match id {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn serve_client(mut stream: UnixStream, handler: &Handler, life: &Lifecycle, dedup: &Dedup) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let Some(line) = read_request(&stream) else {
        refuse(
            &mut stream,
            Value::Null,
            "invalid_request",
            "Empty or oversized JSON-RPC request.",
        );
        return;
    };
    let Ok(parsed) = serde_json::from_slice::<Value>(&line) else {
        refuse(
            &mut stream,
            Value::Null,
            "invalid_json",
            "Malformed JSON request.",
        );
        return;
    };
    let Some((request, method)) = parsed.as_object().and_then(|req| {
        req.get("method")
            .and_then(Value::as_str)
            .map(|m| (req, m.to_string()))
    }) else {
        refuse(
            &mut stream,
            Value::Null,
            "invalid_request",
            "Request must be a JSON object with a string `method`.",
        );
        return;
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let params = request
        .get("params")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if !ALLOWED_METHODS.contains(&method.as_str()) {
        let message = format!(
            "Method \"{method}\" is not supported. Thoughtbox's CLI only allows read and review operations."
        );
        refuse(&mut stream, id, "unknown_method", &message);
        return;
    }

    if !life.begin() {
        refuse(&mut stream, id, "shutting_down", "Thoughtbox is quitting.");
        return;
    }
    let _in_flight = InFlightGuard(life);

    let key = request_key(&id)
        .filter(|_| MUTATING_METHODS.contains(&method.as_str()))
        .map(|k| format!("{method}\u{1f}{k}"));
    let decision = key.as_deref().map_or(Decision::Execute, |k| dedup.begin(k));
    let mut body = match decision {
        Decision::Replay(body) => body,
        Decision::Execute => {
            let (body, cacheable) = match handler(&method, &params) {
                Ok(result) => (object(json!({ "ok": true, "result": result })), true),
                Err(err) => {
                    let cacheable = !TRANSIENT_CODES.contains(&err.code.as_str());
                    (
                        object(json!({ "ok": false, "error": err.to_json() })),
                        cacheable,
                    )
                }
            };
            if let Some(k) = &key {
                dedup.complete(k, &body, cacheable);
            }
            body
        }
    };
    body.insert("id".into(), id);
    send(&mut stream, &Value::Object(body));
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    static NEXT_TEST: AtomicUsize = AtomicUsize::new(0);

    fn temp_socket() -> (PathBuf, PathBuf) {
        let dir = PathBuf::from("/tmp").join(format!(
            "tb-srv-{}-{}",
            std::process::id(),
            NEXT_TEST.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("control.sock");
        (dir, sock)
    }

    fn rpc(socket: &Path, id: &str, method: &str) -> (Value, Duration) {
        let payload = format!(r#"{{"id":"{id}","method":"{method}","params":{{}}}}"#) + "\n";
        let started = Instant::now();
        let mut stream = UnixStream::connect(socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(payload.as_bytes()).unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let elapsed = started.elapsed();
        let value = serde_json::from_str(&line).unwrap();
        (value, elapsed)
    }

    #[test]
    fn immediate_rpc_dispatch_has_no_poll_tick_delay() {
        let (dir, sock) = temp_socket();
        let server = Server::start(&sock).unwrap();
        let quit = server.quit_handle();
        let handler: Handler = Arc::new(|_method, _params| {
            let mut out = Map::new();
            out.insert("windows".into(), json!([]));
            Ok(out)
        });
        let handle = thread::spawn(move || server.run(handler));

        // Warmup request so the server thread is parked in poll(2).
        let (warm, _) = rpc(&sock, "warm", "windows");
        assert_eq!(warm["ok"], true);

        let mut samples = Vec::with_capacity(20);
        for i in 0..20 {
            let (resp, elapsed) = rpc(&sock, &format!("r-{i}"), "windows");
            assert_eq!(resp["ok"], true);
            assert_eq!(resp["id"], format!("r-{i}"));
            samples.push(elapsed);
        }
        samples.sort();
        let median = samples[samples.len() / 2];
        assert!(
            median < Duration::from_millis(2),
            "expected event-driven median RPC latency < 2ms, got {median:?} (samples: {samples:?})"
        );

        let quit_started = Instant::now();
        quit.quit();
        handle.join().unwrap();
        assert!(
            quit_started.elapsed() < Duration::from_millis(250),
            "server should wake immediately on quit"
        );
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_wakes_idle_server_immediately() {
        let (dir, sock) = temp_socket();
        let server = Server::start(&sock).unwrap();
        let quit = server.quit_handle();
        let handler: Handler = Arc::new(|_, _| Ok(Map::new()));
        let handle = thread::spawn(move || server.run(handler));

        // Allow accept loop to park in blocking poll(2).
        #[expect(
            clippy::disallowed_methods,
            reason = "test lets server thread park in blocking poll(2) before sending quit"
        )]
        thread::sleep(Duration::from_millis(20));

        let started = Instant::now();
        quit.quit();
        handle.join().unwrap();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "idle server took {elapsed:?} to wake on quit"
        );
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_drains_in_flight_request_then_wakes_immediately() {
        let (dir, sock) = temp_socket();
        let server = Server::start(&sock).unwrap();
        let quit = server.quit_handle();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let handler: Handler = Arc::new(move |method, _| {
            if method == "doc.read" {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().unwrap().recv();
            }
            let mut out = Map::new();
            out.insert("done".into(), json!(true));
            Ok(out)
        });
        let handle = thread::spawn(move || server.run(handler));

        let sock_first = sock.clone();
        let first = thread::spawn(move || rpc(&sock_first, "slow", "doc.read"));
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        quit.quit();

        // While draining, new connections must still be accepted immediately and refused.
        let (refused, refused_dt) = rpc(&sock, "late", "windows");
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["error"]["code"], "shutting_down");
        assert!(
            refused_dt < Duration::from_millis(200),
            "refusal took {refused_dt:?}"
        );

        let drain_started = Instant::now();
        release_tx.send(()).unwrap();
        let (first_resp, _) = first.join().unwrap();
        assert_eq!(first_resp["ok"], true);
        handle.join().unwrap();
        let drain_elapsed = drain_started.elapsed();
        assert!(
            drain_elapsed < Duration::from_millis(200),
            "drained server took {drain_elapsed:?} to exit"
        );
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
