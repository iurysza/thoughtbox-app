//! OpenRouter OAuth PKCE flow, loopback callback listener, token exchange, and credit balance
//! lookup. Pure cryptographic/URL/parsing core plus background-thread I/O (never call on UI).

use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::ai_transport::{CancelToken, RequestWatch, exchange};
use super::words_in;

pub const OPENROUTER_AUTH_ORIGIN: &str = "https://openrouter.ai/auth";
pub const OPENROUTER_AUTH_KEYS_URL: &str = "https://openrouter.ai/api/v1/auth/keys";
pub const OPENROUTER_KEY_URL: &str = "https://openrouter.ai/api/v1/key";
pub const OPENROUTER_CREDITS_URL: &str = "https://openrouter.ai/api/v1/credits";
pub const OPENROUTER_CREDITS_PAGE_URL: &str = "https://openrouter.ai/credits";
pub const OPENROUTER_REFERER: &str = "https://thoughtbox.iurysouza.dev";
pub const OPENROUTER_TITLE: &str = "Thoughtbox";

/// Maximum wait for the browser OAuth callback before closing the ephemeral loopback listener.
pub const DEFAULT_PKCE_TIMEOUT: Duration = Duration::from_secs(300);
const ACCEPT_POLL_SLICE: Duration = Duration::from_millis(50);
const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(5);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(20);
const BALANCE_TIMEOUT: Duration = Duration::from_secs(10);

/// Appends standard OpenRouter attribution headers to an outbound header list.
pub fn append_attribution_headers(headers: &mut Vec<(String, String)>) {
    headers.push(("HTTP-Referer".to_string(), OPENROUTER_REFERER.to_string()));
    headers.push(("X-Title".to_string(), OPENROUTER_TITLE.to_string()));
}

// ---------------------------------------------------------------------------
// Pure PKCE crypto & URL helpers (zero external deps, zero unsafe)

const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// RFC 4648 Section 5 base64url encoding without `=` padding.
pub fn base64url_nopad(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(BASE64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[((n >> 6) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[(n & 0x3f) as usize] as char);
    }
    if rem.len() == 1 {
        let n = (rem[0] as u32) << 16;
        out.push(BASE64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
    } else if rem.len() == 2 {
        let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
        out.push(BASE64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        out.push(BASE64URL_ALPHABET[((n >> 6) & 0x3f) as usize] as char);
    }
    out
}

/// Pure FIPS 180-4 SHA-256 digest.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut digest = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

/// Derives RFC 7636 S256 `code_challenge = base64url_nopad(SHA256(code_verifier))`.
pub fn pkce_s256_challenge(code_verifier: &str) -> String {
    base64url_nopad(&sha256(code_verifier.as_bytes()))
}

/// PKCE verifier + S256 challenge pair. `Debug` redacts the verifier.
#[derive(Clone, PartialEq, Eq)]
pub struct PkcePair {
    verifier: String,
    challenge: String,
}

impl PkcePair {
    pub fn from_entropy(bytes: &[u8; 32]) -> Self {
        let verifier = base64url_nopad(bytes);
        let challenge = pkce_s256_challenge(&verifier);
        Self {
            verifier,
            challenge,
        }
    }

    /// Generates 32 cryptographically random bytes from `/dev/urandom` (call off UI thread).
    pub fn generate() -> Result<Self, PkceError> {
        let mut bytes = [0u8; 32];
        let mut urandom = File::open("/dev/urandom")
            .map_err(|err| PkceError::Entropy(format!("could not open /dev/urandom: {err}")))?;
        urandom
            .read_exact(&mut bytes)
            .map_err(|err| PkceError::Entropy(format!("could not read random bytes: {err}")))?;
        Ok(Self::from_entropy(&bytes))
    }

    pub fn verifier(&self) -> &str {
        &self.verifier
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

impl fmt::Debug for PkcePair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PkcePair")
            .field("verifier", &"<redacted>")
            .field("challenge", &self.challenge)
            .finish()
    }
}

/// Builds the official OpenRouter PKCE authorization URL targeting the ephemeral loopback port.
pub fn build_auth_url(port: u16, code_challenge: &str) -> String {
    format!(
        "{OPENROUTER_AUTH_ORIGIN}?callback_url=http%3A%2F%2F127.0.0.1%3A{port}%2Fcallback&code_challenge={code_challenge}&code_challenge_method=S256"
    )
}

// ---------------------------------------------------------------------------
// Callback HTTP parsing & HTML responses

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackAction {
    /// Browser redirected to `/callback?code=...`.
    Code(String),
    /// User denied or OpenRouter returned an OAuth error parameter.
    Denied(String),
    /// `/callback` arrived without a usable `code` or `error`.
    Malformed,
    /// Unrelated request (e.g. `/favicon.ico`); reply 404 and keep listening.
    Ignore,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses an incoming HTTP request line from the loopback PKCE listener.
pub fn parse_callback_request(request_line: &str) -> CallbackAction {
    let mut parts = request_line.split_whitespace();
    let Some(method) = parts.next() else {
        return CallbackAction::Malformed;
    };
    let Some(target) = parts.next() else {
        return CallbackAction::Malformed;
    };
    let target = target.split('#').next().unwrap_or(target);
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    if path != "/callback" {
        return CallbackAction::Ignore;
    }
    if method.eq_ignore_ascii_case("OPTIONS") || method.eq_ignore_ascii_case("HEAD") {
        return CallbackAction::Ignore;
    }
    if !method.eq_ignore_ascii_case("GET") {
        return CallbackAction::Malformed;
    }
    let Some(query) = query else {
        return CallbackAction::Malformed;
    };
    let mut code: Option<String> = None;
    let mut error: Option<String> = None;
    let mut error_description: Option<String> = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        let key = percent_decode(raw_k);
        let value = percent_decode(raw_v).trim().to_string();
        if value.is_empty() {
            continue;
        }
        match key.as_str() {
            "code" => code = Some(value),
            "error" => error = Some(value),
            "error_description" => error_description = Some(value),
            _ => {}
        }
    }
    if let Some(desc) = error_description.or(error) {
        return CallbackAction::Denied(desc);
    }
    match code {
        Some(code) => CallbackAction::Code(code),
        None => CallbackAction::Malformed,
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Renders the dark Thoughtbox-styled confirmation HTML returned to the browser on callback.
pub fn callback_html(success: bool, headline: &str, detail: &str) -> String {
    let dot_color = if success { "#4ade80" } else { "#f87171" };
    let headline = escape_html(headline);
    let detail = escape_html(detail);
    format!(
        "<!doctype html>\
<html lang=\"en\">\
<head>\
<meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>Thoughtbox</title>\
<style>\
*{{box-sizing:border-box;margin:0;padding:0}}\
body{{min-height:100vh;display:flex;align-items:center;justify-content:center;\
background:#121214;color:#f5f5f7;font-family:-apple-system,BlinkMacSystemFont,'SF Pro Text',sans-serif;\
padding:24px}}\
.card{{max-width:420px;width:100%;background:#1c1c1f;border:1px solid rgba(255,255,255,0.11);\
border-radius:12px;padding:28px 26px;box-shadow:0 18px 42px rgba(0,0,0,0.45)}}\
.brand{{display:flex;align-items:center;gap:8px;font-size:12px;font-weight:600;\
letter-spacing:0.04em;text-transform:uppercase;color:#a8a8b2;margin-bottom:14px}}\
.dot{{width:8px;height:8px;border-radius:999px;background:{dot_color}}}\
h1{{font-size:18px;font-weight:600;line-height:1.35;margin-bottom:8px}}\
p{{font-size:14px;line-height:1.5;color:#a8a8b2}}\
</style>\
</head>\
<body>\
<main class=\"card\">\
<div class=\"brand\"><span class=\"dot\"></span>Thoughtbox</div>\
<h1>{headline}</h1>\
<p>{detail}</p>\
</main>\
</body>\
</html>"
    )
}

fn http_html_response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

// ---------------------------------------------------------------------------
// Cancellation, errors, and loopback listener session

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PkceError {
    Entropy(String),
    Listener(String),
    Cancelled,
    TimedOut,
    Denied(String),
    MalformedCallback,
    Exchange(String),
}

impl PkceError {
    /// Clean, single-sentence copy suitable for Settings > AI inline display.
    pub fn user_message(&self) -> String {
        match self {
            Self::Cancelled => String::new(),
            Self::TimedOut => {
                "Sign-in timed out after 5 minutes. Try connecting again.".to_string()
            }
            Self::Denied(reason) if reason.eq_ignore_ascii_case("access_denied") => {
                "OpenRouter sign-in was cancelled in the browser.".to_string()
            }
            Self::Denied(reason) => format!("OpenRouter sign-in was declined: {reason}"),
            Self::MalformedCallback => {
                "Received an invalid callback from OpenRouter. Try connecting again.".to_string()
            }
            Self::Exchange(reason) => format!("Could not complete OpenRouter sign-in: {reason}"),
            Self::Listener(_) => {
                "Could not start local sign-in listener. Try pasting an API key instead."
                    .to_string()
            }
            Self::Entropy(_) => {
                "Could not initialize secure sign-in. Try pasting an API key instead.".to_string()
            }
        }
    }
}

/// Cooperative cancel handle backed by an `AtomicBool` and `Condvar` so the loopback listener
/// wakes up and releases its socket immediately on Cancel or window close.
#[derive(Clone, Default)]
pub struct PkceCancel {
    flag: Arc<AtomicBool>,
    signal: Arc<(Mutex<bool>, Condvar)>,
}

impl PkceCancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        let (lock, cvar) = &*self.signal;
        let mut stopped = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *stopped = true;
        cvar.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    fn wait_slice(&self, slice: Duration) -> bool {
        if self.is_cancelled() {
            return true;
        }
        let (lock, cvar) = &*self.signal;
        let guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *guard {
            return true;
        }
        let (guard, _) = cvar
            .wait_timeout(guard, slice)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard || self.is_cancelled()
    }
}

/// Bound ephemeral loopback listener ready to accept OpenRouter's OAuth callback.
pub struct PkceSession {
    listener: TcpListener,
    auth_url: String,
    pkce: PkcePair,
}

impl PkceSession {
    /// Generates a fresh PKCE challenge and binds `127.0.0.1:0` off the UI thread.
    pub fn bind() -> Result<Self, PkceError> {
        let pkce = PkcePair::generate()?;
        let listener =
            TcpListener::bind("127.0.0.1:0").map_err(|err| PkceError::Listener(err.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(|err| PkceError::Listener(err.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|err| PkceError::Listener(err.to_string()))?
            .port();
        let auth_url = build_auth_url(port, pkce.challenge());
        Ok(Self {
            listener,
            auth_url,
            pkce,
        })
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.listener.local_addr().unwrap().port()
    }

    pub fn auth_url(&self) -> &str {
        &self.auth_url
    }

    pub fn verifier(&self) -> &str {
        self.pkce.verifier()
    }

    /// Waits for the browser callback up to `timeout`, waking immediately on `cancel`.
    pub fn wait_for_code(
        &self,
        cancel: &PkceCancel,
        timeout: Duration,
    ) -> Result<String, PkceError> {
        let started = Instant::now();
        loop {
            if cancel.is_cancelled() {
                return Err(PkceError::Cancelled);
            }
            if started.elapsed() >= timeout {
                return Err(PkceError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => match handle_callback_connection(stream) {
                    CallbackAction::Code(code) => return Ok(code),
                    CallbackAction::Denied(reason) => return Err(PkceError::Denied(reason)),
                    CallbackAction::Malformed => return Err(PkceError::MalformedCallback),
                    CallbackAction::Ignore => continue,
                },
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    let remaining = timeout.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return Err(PkceError::TimedOut);
                    }
                    if cancel.wait_slice(remaining.min(ACCEPT_POLL_SLICE)) {
                        return Err(PkceError::Cancelled);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(PkceError::Listener(err.to_string())),
            }
        }
    }
}

fn handle_callback_connection(mut stream: TcpStream) -> CallbackAction {
    if let Err(err) = stream.set_nonblocking(false) {
        eprintln!("thoughtbox: pkce callback set_nonblocking failed: {err}");
    }
    if let Err(err) = stream.set_read_timeout(Some(CALLBACK_READ_TIMEOUT)) {
        eprintln!("thoughtbox: pkce callback read timeout failed: {err}");
    }
    if let Err(err) = stream.set_write_timeout(Some(CALLBACK_READ_TIMEOUT)) {
        eprintln!("thoughtbox: pkce callback write timeout failed: {err}");
    }
    let request_line = {
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return CallbackAction::Ignore,
            Ok(_) => line,
        }
    };
    let action = parse_callback_request(&request_line);
    let response = match &action {
        CallbackAction::Code(_) => http_html_response(
            "200 OK",
            &callback_html(
                true,
                "Connected to Thoughtbox.",
                "You can close this tab and return to Thoughtbox.",
            ),
        ),
        CallbackAction::Denied(_) => http_html_response(
            "200 OK",
            &callback_html(
                false,
                "Sign-in cancelled.",
                "You can close this tab and return to Thoughtbox.",
            ),
        ),
        CallbackAction::Malformed => http_html_response(
            "400 Bad Request",
            &callback_html(
                false,
                "Invalid sign-in response.",
                "You can close this tab and try again in Thoughtbox.",
            ),
        ),
        CallbackAction::Ignore => {
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
        }
    };
    if let Err(err) = stream.write_all(response.as_bytes()) {
        eprintln!("thoughtbox: pkce callback write failed: {err}");
    }
    if let Err(err) = stream.flush() {
        eprintln!("thoughtbox: pkce callback flush failed: {err}");
    }
    if let Err(err) = stream.shutdown(Shutdown::Both)
        && !matches!(
            err.kind(),
            io::ErrorKind::NotConnected
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::ConnectionReset
        )
    {
        eprintln!("thoughtbox: pkce callback shutdown failed: {err}");
    }
    action
}

// ---------------------------------------------------------------------------
// Token exchange & credit balance lookup

/// Exchanges an OpenRouter OAuth authorization code + PKCE verifier for an API key.
pub fn exchange_code(
    code: &str,
    code_verifier: &str,
    cancel: &CancelToken,
) -> Result<String, PkceError> {
    exchange_code_at(OPENROUTER_AUTH_KEYS_URL, code, code_verifier, cancel)
}

pub fn exchange_code_at(
    url: &str,
    code: &str,
    code_verifier: &str,
    cancel: &CancelToken,
) -> Result<String, PkceError> {
    let payload = json!({
        "code": code,
        "code_verifier": code_verifier,
        "code_challenge_method": "S256",
    });
    let bytes = serde_json::to_vec(&payload)
        .map_err(|err| PkceError::Exchange(format!("could not encode request: {err}")))?;
    let mut headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    append_attribution_headers(&mut headers);
    let mut response = exchange(
        "POST",
        url,
        &headers,
        Some(&bytes),
        RequestWatch::for_metadata(EXCHANGE_TIMEOUT, cancel.clone()),
    )
    .map_err(|err| match err {
        super::AiError::Cancelled => PkceError::Cancelled,
        other => PkceError::Exchange(other.reason()),
    })?;
    let status = response.status;
    let mut body = Vec::new();
    let read_res = (&mut response.body).take(65_536).read_to_end(&mut body);
    let finish_err = response.finish();
    if let Err(err) = read_res {
        return Err(PkceError::Exchange(format!(
            "failed reading response: {err}"
        )));
    }
    if !(200..300).contains(&status) {
        let reason =
            words_in(&body, None).unwrap_or_else(|| format!("server returned HTTP {status}"));
        return Err(PkceError::Exchange(reason));
    }
    if let Some(err) = finish_err {
        return Err(PkceError::Exchange(err.reason()));
    }
    parse_exchanged_key(&body)
}

pub fn parse_exchanged_key(body: &[u8]) -> Result<String, PkceError> {
    let parsed: Value = serde_json::from_slice(body)
        .map_err(|_| PkceError::Exchange("response was not valid JSON.".to_string()))?;
    let key = parsed
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PkceError::Exchange("OpenRouter did not return an API key.".to_string()))?;
    Ok(key.to_string())
}

/// Parses `GET /api/v1/key` JSON for `data.limit_remaining`. Returns `None` when null or absent.
pub fn parse_key_limit_remaining(body: &[u8]) -> Option<f64> {
    let parsed: Value = serde_json::from_slice(body).ok()?;
    let value = parsed.pointer("/data/limit_remaining")?.as_f64()?;
    value.is_finite().then(|| value.max(0.0))
}

/// Parses `GET /api/v1/credits` JSON for `data.total_credits - data.total_usage`.
pub fn parse_credits_remaining(body: &[u8]) -> Option<f64> {
    let parsed: Value = serde_json::from_slice(body).ok()?;
    let total = parsed.pointer("/data/total_credits")?.as_f64()?;
    let used = parsed.pointer("/data/total_usage")?.as_f64()?;
    (total.is_finite() && used.is_finite()).then(|| (total - used).max(0.0))
}

fn fetch_openrouter_json(url: &str, api_key: &str) -> Option<Vec<u8>> {
    let mut headers = vec![
        ("Accept".to_string(), "application/json".to_string()),
        ("Authorization".to_string(), format!("Bearer {api_key}")),
    ];
    append_attribution_headers(&mut headers);
    let mut response = exchange(
        "GET",
        url,
        &headers,
        None,
        RequestWatch::for_metadata(BALANCE_TIMEOUT, CancelToken::new()),
    )
    .ok()?;
    if !(200..300).contains(&response.status) {
        if let Some(err) = response.finish() {
            eprintln!("thoughtbox: openrouter balance status finish warning: {err}");
        }
        return None;
    }
    let mut body = Vec::new();
    let read_ok = (&mut response.body)
        .take(65_536)
        .read_to_end(&mut body)
        .is_ok();
    if let Some(err) = response.finish() {
        eprintln!("thoughtbox: openrouter balance stream finish warning: {err}");
    }
    read_ok.then_some(body)
}

/// Fetches remaining OpenRouter credit balance (`GET /key` `data.limit_remaining`, falling back to
/// `GET /credits` `total_credits - total_usage`). Never fails hard; returns `None` on any error.
pub fn fetch_balance(api_key: &str) -> Option<f64> {
    fetch_balance_at(OPENROUTER_KEY_URL, OPENROUTER_CREDITS_URL, api_key)
}

pub fn fetch_balance_at(key_url: &str, credits_url: &str, api_key: &str) -> Option<f64> {
    if api_key.trim().is_empty() {
        return None;
    }
    if let Some(body) = fetch_openrouter_json(key_url, api_key)
        && let Some(remaining) = parse_key_limit_remaining(&body)
    {
        return Some(remaining);
    }
    let credits_body = fetch_openrouter_json(credits_url, api_key)?;
    parse_credits_remaining(&credits_body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn sha256_and_pkce_s256_match_rfc_7636_test_vector() {
        // NIST empty string SHA-256
        let empty = sha256(b"");
        let empty_hex: String = empty.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            empty_hex,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // RFC 7636 Appendix B exact PKCE S256 test vector
        let entropy: [u8; 32] = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212,
            37, 77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
        ];
        let pair = PkcePair::from_entropy(&entropy);
        assert_eq!(
            pair.verifier(),
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
        );
        assert_eq!(
            pair.challenge(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(!pair.verifier().contains('='));
        assert!(!pair.challenge().contains('='));
        assert!(!format!("{pair:?}").contains(pair.verifier()));
    }

    #[test]
    fn auth_url_builder_encodes_loopback_callback_and_s256_challenge() {
        let url = build_auth_url(43210, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(
            url,
            "https://openrouter.ai/auth?callback_url=http%3A%2F%2F127.0.0.1%3A43210%2Fcallback&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"
        );
    }

    #[test]
    fn callback_request_parser_handles_success_error_malformed_and_favicon() {
        assert_eq!(
            parse_callback_request("GET /callback?code=or-code-123%2F456 HTTP/1.1"),
            CallbackAction::Code("or-code-123/456".to_string())
        );
        assert_eq!(
            parse_callback_request("GET /callback?error=access_denied HTTP/1.1"),
            CallbackAction::Denied("access_denied".to_string())
        );
        assert_eq!(
            parse_callback_request(
                "GET /callback?error=access_denied&error_description=User+declined HTTP/1.1"
            ),
            CallbackAction::Denied("User declined".to_string())
        );
        assert_eq!(
            parse_callback_request("GET /callback HTTP/1.1"),
            CallbackAction::Malformed
        );
        assert_eq!(
            parse_callback_request("GET /callback?code= HTTP/1.1"),
            CallbackAction::Malformed
        );
        assert_eq!(
            parse_callback_request("POST /callback?code=abc HTTP/1.1"),
            CallbackAction::Malformed
        );
        assert_eq!(
            parse_callback_request("GET /favicon.ico HTTP/1.1"),
            CallbackAction::Ignore
        );
        assert_eq!(
            parse_callback_request("OPTIONS /callback HTTP/1.1"),
            CallbackAction::Ignore
        );
    }

    #[test]
    fn credit_balance_parser_handles_key_limit_credits_fallback_and_null() {
        let key_with_limit = br#"{"data":{"label":"Thoughtbox","limit_remaining":4.82}}"#;
        assert_eq!(parse_key_limit_remaining(key_with_limit), Some(4.82));

        let key_with_null = br#"{"data":{"label":"Thoughtbox","limit_remaining":null}}"#;
        assert_eq!(parse_key_limit_remaining(key_with_null), None);

        let key_zero = br#"{"data":{"limit_remaining":0.0}}"#;
        assert_eq!(parse_key_limit_remaining(key_zero), Some(0.0));

        let key_negative = br#"{"data":{"limit_remaining":-1.5}}"#;
        assert_eq!(parse_key_limit_remaining(key_negative), Some(0.0));

        let credits_ok = br#"{"data":{"total_credits":10.0,"total_usage":5.18}}"#;
        let rem = parse_credits_remaining(credits_ok).unwrap();
        assert!((rem - 4.82).abs() < 1e-6);

        let credits_exhausted = br#"{"data":{"total_credits":5.0,"total_usage":5.25}}"#;
        assert_eq!(parse_credits_remaining(credits_exhausted), Some(0.0));

        assert_eq!(parse_key_limit_remaining(b"not json"), None);
        assert_eq!(parse_credits_remaining(br#"{"data":{}}"#), None);
    }

    #[test]
    fn end_to_end_pkce_loopback_callback_and_auth_keys_exchange() {
        // 1. Bind ephemeral PKCE loopback listener.
        let session = PkceSession::bind().unwrap();
        let port = session.port();
        assert!(
            session
                .auth_url()
                .contains(&format!("%3A{port}%2Fcallback"))
        );

        // 2. Start mock /api/v1/auth/keys + /api/v1/key + /api/v1/credits HTTP server.
        let mock_api = TcpListener::bind("127.0.0.1:0").unwrap();
        let mock_origin = format!("http://{}", mock_api.local_addr().unwrap());
        let expected_verifier = session.verifier().to_string();
        let api_thread = thread::spawn(move || {
            let mut seen_requests = Vec::new();
            for _ in 0..3 {
                let (mut stream, _) = mock_api.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let content_len = head
                    .lines()
                    .find_map(|l| {
                        let (n, v) = l.split_once(':')?;
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    reader.read_exact(&mut body).unwrap();
                }
                let body_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let req_line = head.lines().next().unwrap_or("").to_string();
                seen_requests.push((req_line.clone(), head.clone(), body_json.clone()));

                let reply_json = if req_line.starts_with("POST /api/v1/auth/keys") {
                    assert_eq!(body_json["code"], "test-auth-code-99");
                    assert_eq!(body_json["code_verifier"], expected_verifier);
                    assert_eq!(body_json["code_challenge_method"], "S256");
                    json!({ "key": "sk-or-v1-mock" })
                } else if req_line.starts_with("GET /api/v1/key") {
                    // Simulate unlimited key (limit_remaining: null) so credits fallback runs.
                    assert!(head.contains("Authorization: Bearer sk-or-v1-mock"));
                    json!({ "data": { "limit_remaining": null } })
                } else {
                    assert!(req_line.starts_with("GET /api/v1/credits"));
                    assert!(head.contains("Authorization: Bearer sk-or-v1-mock"));
                    json!({ "data": { "total_credits": 10.0, "total_usage": 5.18 } })
                };
                let text = reply_json.to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
            seen_requests
        });

        // 3. Simulate browser hitting /favicon.ico first, then /callback?code=...
        let browser = thread::spawn(move || {
            let mut fav = TcpStream::connect(("127.0.0.1", port)).unwrap();
            fav.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            let mut fav_resp = String::new();
            fav.read_to_string(&mut fav_resp).unwrap();
            assert!(fav_resp.starts_with("HTTP/1.1 404"));

            let mut cb = TcpStream::connect(("127.0.0.1", port)).unwrap();
            cb.write_all(
                b"GET /callback?code=test-auth-code-99 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            )
            .unwrap();
            let mut cb_resp = String::new();
            cb.read_to_string(&mut cb_resp).unwrap();
            assert!(cb_resp.starts_with("HTTP/1.1 200 OK"));
            assert!(cb_resp.contains("Connected to Thoughtbox."));
            assert!(cb_resp.contains("You can close this tab and return to Thoughtbox."));
        });

        let cancel = PkceCancel::new();
        let code = session
            .wait_for_code(&cancel, Duration::from_secs(5))
            .unwrap();
        assert_eq!(code, "test-auth-code-99");
        browser.join().unwrap();

        // 4. Exchange code for key via mock /api/v1/auth/keys.
        let exchanged = exchange_code_at(
            &format!("{mock_origin}/api/v1/auth/keys"),
            &code,
            session.verifier(),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(exchanged, "sk-or-v1-mock");

        // 5. Fetch balance via /api/v1/key (null) -> /api/v1/credits fallback.
        let balance = fetch_balance_at(
            &format!("{mock_origin}/api/v1/key"),
            &format!("{mock_origin}/api/v1/credits"),
            &exchanged,
        )
        .unwrap();
        assert!((balance - 4.82).abs() < 1e-6);

        let seen = api_thread.join().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(
            seen[0]
                .1
                .contains("HTTP-Referer: https://thoughtbox.iurysouza.dev")
        );
        assert!(seen[0].1.contains("X-Title: Thoughtbox"));
    }

    #[test]
    fn pkce_listener_honors_cancel_immediately() {
        let session = PkceSession::bind().unwrap();
        let cancel = PkceCancel::new();
        let trigger = cancel.clone();
        let waiter = thread::spawn(move || session.wait_for_code(&cancel, Duration::from_secs(30)));
        trigger.cancel();
        let err = waiter.join().unwrap().unwrap_err();
        assert_eq!(err, PkceError::Cancelled);
    }
}
