//! Check for Updates: asks GitHub which release is the latest and whether it is newer.
//!
//! Checks GitHub releases for a newer Thoughtbox build. An available update points at the
//! release's zip, or its page, for the person to open.
//!
//! - A version is exactly three dot-separated numbers (`1.2.3`), each under ten digits.
//!   A release tag is `v` and a version.
//! - The feed is GitHub's `releases/latest` JSON. Notes are the `- ` lines under the
//!   body's `## What changed` heading.
//! - Requests go out over https with `/usr/bin/curl`, or over plain http with std alone,
//!   but plain http only to this Mac or its own network (as the original's tests do).
//!   Redirects are never followed.
//!
//! Everything here blocks; call [`check_updates`] off the UI thread.

use std::cmp::Ordering;
use std::fmt;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;

/// Default GitHub releases feed for Thoughtbox.
pub const DEFAULT_FEED: &str =
    "https://api.github.com/repos/iurysza/thoughtbox-app/releases/latest";
/// The release asset that holds the app: `Thoughtbox-<version>-arm64.zip` (or `Thoughtbox-<version>.zip`).
pub const ASSET_PREFIX: &str = "Thoughtbox-";
/// The most the feed's answer may take, in seconds.
pub const TIMEOUT_SECONDS: u64 = 30;
const LARGEST_FEED: usize = 5_000_000;

/// A release version: three numbers, compared in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// `1.2.3`, and nothing looser: no `v`, no pre-release, no missing parts.
    pub fn parse(text: &str) -> Option<Version> {
        let parts: Vec<&str> = text.split('.').collect();
        if parts.len() != 3
            || !parts
                .iter()
                .all(|p| !p.is_empty() && p.len() < 10 && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        Some(Version {
            major: parts[0].parse().ok()?,
            minor: parts[1].parse().ok()?,
            patch: parts[2].parse().ok()?,
        })
    }

    /// A release tag: `v1.2.3`.
    pub fn from_tag(tag: &str) -> Option<Version> {
        tag.strip_prefix('v').and_then(Version::parse)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Compares two version strings, or `None` when either is not a version.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    Some(Version::parse(a)?.cmp(&Version::parse(b)?))
}

/// What the feed says of the latest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The `Thoughtbox-<version>.zip` asset, if the release has one.
    pub zip: Option<String>,
    /// The release's web page.
    pub page: Option<String>,
    pub notes: Vec<String>,
}

impl Release {
    /// Where to send the person: the zip, else the page.
    pub fn url(&self) -> Option<&str> {
        self.zip.as_deref().or(self.page.as_deref())
    }
}

/// Where a check stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        url: String,
        notes: Vec<String>,
    },
    Failed(String),
}

impl UpdateState {
    pub fn is_busy(&self) -> bool {
        matches!(self, UpdateState::Checking)
    }

    /// The state a new check starts in, or `None` while one is running.
    pub fn start(&self) -> Option<UpdateState> {
        (!self.is_busy()).then_some(UpdateState::Checking)
    }
}

#[derive(Deserialize)]
struct Feed {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Reads GitHub's `releases/latest` answer. Errors are a line a person can read.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let feed: Feed = serde_json::from_str(json).map_err(|_| {
        "Thoughtbox could not read GitHub\u{2019}s answer. It does not say what the latest release is."
            .to_string()
    })?;
    let version = Version::from_tag(&feed.tag_name).ok_or_else(|| {
        format!(
            "Thoughtbox could not read GitHub\u{2019}s answer. The latest release is tagged \u{201C}{}\u{201D}, which is not a version.",
            feed.tag_name
        )
    })?;
    let arm64_name = format!("{ASSET_PREFIX}{version}-arm64.zip");
    let legacy_name = format!("{ASSET_PREFIX}{version}.zip");
    let linux_name = format!(
        "thoughtbox-{version}-linux-{}.tar.gz",
        std::env::consts::ARCH
    );
    let names = if crate::platform::MACOS {
        [arm64_name, legacy_name]
    } else {
        [linux_name.clone(), linux_name]
    };
    let zip = feed
        .assets
        .iter()
        .find(|a| a.name == names[0])
        .or_else(|| feed.assets.iter().find(|a| a.name == names[1]))
        .map(|a| a.browser_download_url.clone());
    Ok(Release {
        version,
        zip,
        page: feed.html_url.filter(|u| !u.is_empty()),
        notes: notes_from(feed.body.as_deref().unwrap_or("")),
    })
}

/// The `- ` lines under `## What changed`, until the next `## ` heading.
pub fn notes_from(body: &str) -> Vec<String> {
    let mut in_changes = false;
    let mut found = Vec::new();
    for line in body.lines() {
        if line.starts_with("## ") {
            in_changes = line.trim() == "## What changed";
        } else if in_changes && let Some(note) = line.strip_prefix("- ") {
            found.push(note.trim().to_string());
        }
    }
    found
}

/// Asks `endpoint_url` for the latest release and compares it with `current_version`.
/// Returns `UpToDate`, `Available` or `Failed`, never `Idle` or `Checking`.
pub fn check_updates(endpoint_url: &str, current_version: &str) -> UpdateState {
    check_updates_skipping(endpoint_url, current_version, None)
}

/// The same, but a release the person chose to skip counts as up to date (the
/// original's automatic daily check).
pub fn check_updates_skipping(
    endpoint_url: &str,
    current_version: &str,
    skipped: Option<&str>,
) -> UpdateState {
    match latest(endpoint_url).and_then(|release| decide(release, current_version, skipped)) {
        Ok(state) => state,
        Err(message) => UpdateState::Failed(message),
    }
}

fn decide(release: Release, current: &str, skipped: Option<&str>) -> Result<UpdateState, String> {
    let current = Version::parse(current.trim_start_matches('v')).ok_or_else(|| {
        format!("This copy\u{2019}s version, \u{201C}{current}\u{201D}, is not a version.")
    })?;
    if release.version <= current || skipped.and_then(Version::parse) == Some(release.version) {
        return Ok(UpdateState::UpToDate);
    }
    let url = release.url().ok_or_else(|| {
        format!(
            "The latest release, {}, has no app to download. It has no {ASSET_PREFIX}{}-arm64.zip.",
            release.version, release.version
        )
    })?;
    if !allowed(url) {
        return Err(off_limits(url));
    }
    Ok(UpdateState::Available {
        version: release.version.to_string(),
        url: url.to_string(),
        notes: release.notes.clone(),
    })
}

fn latest(feed: &str) -> Result<Release, String> {
    if !allowed(feed) {
        return Err(off_limits(feed));
    }
    let agent = format!("Thoughtbox/{}", env!("CARGO_PKG_VERSION"));
    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", "2022-11-28"),
        ("User-Agent", agent.as_str()),
    ];
    let (status, body) = get(feed, &headers, Duration::from_secs(TIMEOUT_SECONDS))?;
    if status != 200 {
        return Err(format!(
            "GitHub did not say which release is the latest. It answered {status}, \u{201C}{}\u{201D}. Try again later.",
            reason_phrase(status)
        ));
    }
    parse_release(&String::from_utf8_lossy(&body))
}

fn off_limits(url: &str) -> String {
    let host = Url::parse(url).map_or_else(|| "this address".to_string(), |u| u.host);
    format!("Thoughtbox asks for updates only over https, and {host} is not.")
}

/// https anywhere; plain http only to this Mac or its own network.
pub fn allowed(url: &str) -> bool {
    Url::parse(url).is_some_and(|u| u.https || is_nearby(&u.host))
}

/// The host is this Mac, a private IPv4 or IPv6 address, or a bare or `.local` name.
fn is_nearby(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback() || first & 0xffc0 == 0xfe80 || first & 0xfe00 == 0xfc00
        }
        Err(_) => {
            let looks_numeric = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            !host.is_empty() && !looks_numeric && (!host.contains('.') || host.ends_with(".local"))
        }
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        301 | 302 | 307 | 308 => "moved",
        400 => "bad request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not found",
        429 => "too many requests",
        500 => "internal server error",
        502 => "bad gateway",
        503 => "service unavailable",
        _ => "unexpected answer",
    }
}

// ---------------------------------------------------------------------------------------
// A minimal GET

#[derive(Debug, Clone, PartialEq, Eq)]
struct Url {
    https: bool,
    host: String,
    port: u16,
    /// Path and query, starting with `/`.
    target: String,
}

impl Url {
    fn parse(url: &str) -> Option<Url> {
        let (scheme, rest) = url.split_once("://")?;
        let https = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let tail = tail.split('#').next().unwrap_or("");
        if authority.contains('@') || authority.is_empty() {
            return None;
        }
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (inside, after) = v6.split_once(']')?;
            (format!("[{inside}]"), after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host.to_string(), Some(port)),
                None => (authority.to_string(), None),
            }
        };
        let port = match port {
            Some(p) => p.parse().ok()?,
            None if https => 443,
            None => 80,
        };
        let target = match tail {
            "" => "/".to_string(),
            t if t.starts_with('?') => format!("/{t}"),
            t => t.to_string(),
        };
        (!host.is_empty()).then(|| Url {
            https,
            host: host.to_ascii_lowercase(),
            port,
            target,
        })
    }
}

fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    let parsed =
        Url::parse(url).ok_or_else(|| "The update address is not a web address.".to_string())?;
    if parsed.https {
        get_with_curl(url, headers, timeout)
    } else {
        get_plain(&parsed, headers, timeout)
    }
}

fn unreachable_github(detail: impl fmt::Display) -> String {
    format!("Thoughtbox could not reach GitHub. {detail}")
}

fn get_with_curl(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let mut command = Command::new(crate::platform::copy("/usr/bin/curl", "curl"));
    command
        .args([
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--max-time",
        ])
        .arg(timeout.as_secs().max(1).to_string())
        .args(["--max-filesize", &LARGEST_FEED.to_string()])
        .args(["--output", "-", "--write-out", "\n%{http_code}"]);
    for (name, value) in headers {
        command.arg("--header").arg(format!("{name}: {value}"));
    }
    let output = command
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(unreachable_github)?;
    if !output.status.success() {
        return Err(unreachable_github(
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    let mut body = output.stdout;
    let split = body.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let status = String::from_utf8_lossy(&body[split..])
        .trim()
        .parse()
        .unwrap_or(0);
    body.truncate(split);
    Ok((status, body))
}

fn get_plain(
    url: &Url,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let host = url.host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<_> = (host, url.port)
        .to_socket_addrs()
        .map_err(unreachable_github)?
        .collect();
    let mut stream = addresses
        .iter()
        .find_map(|a| TcpStream::connect_timeout(a, timeout).ok())
        .ok_or_else(|| unreachable_github("Nothing answered at that address."))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(unreachable_github)?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(unreachable_github)?;
    let mut request = format!(
        "GET {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n",
        url.target, url.host, url.port
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(unreachable_github)?;
    let mut raw = Vec::new();
    stream
        .take(LARGEST_FEED as u64 + 65_536)
        .read_to_end(&mut raw)
        .map_err(unreachable_github)?;
    parse_response(&raw).ok_or_else(|| unreachable_github("Its answer was not HTTP."))
}

/// Status and body of a whole HTTP/1.x response, de-chunked.
fn parse_response(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let mut chunked = false;
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().contains("chunked");
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse::<usize>().ok();
        }
    }
    let body = &raw[end + 4..];
    let body = if chunked {
        dechunk(body)?
    } else if let Some(length) = length {
        body.get(..length)?.to_vec()
    } else {
        body.to_vec()
    };
    Some((status, body))
}

fn dechunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&body[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    /// Serves one canned answer per connection on a loopback port and hands back each
    /// request it read.
    fn serve(answers: Vec<String>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    request.push(byte[0]);
                }
                tx.send(String::from_utf8(request).unwrap()).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        (base, rx)
    }

    fn json_answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    const NOTES: &str = "## What changed\n\n- One change.\n- Another change, on a line of its own.\n\n## The download\n\n- Not a change.\n";

    fn release_json(tag: &str, base: &str, with_zip: bool) -> String {
        let file = format!("Thoughtbox-{}.zip", tag.trim_start_matches('v'));
        let assets = if with_zip {
            serde_json::json!([{
                "name": file,
                "browser_download_url": format!("{base}/download/{file}"),
                "content_type": "application/zip"
            }])
        } else {
            serde_json::json!([])
        };
        serde_json::json!({
            "tag_name": tag,
            "name": format!("Thoughtbox {tag}"),
            "html_url": format!("{base}/page"),
            "body": NOTES,
            "assets": assets,
        })
        .to_string()
    }

    #[test]
    fn versions_parse_strictly_and_compare_numerically() {
        assert_eq!(
            Version::parse("1.2.3"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        for bad in [
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.x",
            "1..3",
            "",
            "1.2.-3",
            "1.2.3-beta",
            "1234567890.0.0",
            " 1.2.3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Version::parse("01.2.3").unwrap().to_string(), "1.2.3");
        assert_eq!(Version::from_tag("v0.10.0").unwrap().to_string(), "0.10.0");
        assert_eq!(Version::from_tag("0.10.0"), None);
        assert_eq!(Version::from_tag("nightly"), None);
        assert_eq!(compare("0.10.0", "0.9.9"), Some(Ordering::Greater));
        assert_eq!(compare("1.0.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare("1.9.9", "2.0.0"), Some(Ordering::Less));
        assert_eq!(compare("1.0.10", "1.0.9"), Some(Ordering::Greater));
        assert_eq!(compare("1.0", "1.0.0"), None);
    }

    #[test]
    fn notes_are_the_bullets_under_what_changed() {
        assert_eq!(
            notes_from(NOTES),
            ["One change.", "Another change, on a line of its own."]
        );
        assert!(notes_from("").is_empty());
        assert!(notes_from("- loose\n## Other\n- no").is_empty());
        assert_eq!(
            notes_from("## What changed  \n-  spaced  \n* star\n"),
            ["spaced"]
        );
    }

    #[test]
    fn parses_githubs_release_json() {
        let release = parse_release(&release_json("v2.1.0", "https://gh.test", true)).unwrap();
        assert_eq!(release.version.to_string(), "2.1.0");
        assert_eq!(
            release.zip.as_deref(),
            Some("https://gh.test/download/Thoughtbox-2.1.0.zip")
        );
        assert_eq!(release.page.as_deref(), Some("https://gh.test/page"));
        assert_eq!(release.url(), release.zip.as_deref());
        assert_eq!(release.notes.len(), 2);

        let arm64_json = serde_json::json!({
            "tag_name": "v2.2.0",
            "html_url": "https://gh.test/page",
            "assets": [
                {
                    "name": "Thoughtbox-2.2.0.zip",
                    "browser_download_url": "https://gh.test/download/Thoughtbox-2.2.0.zip"
                },
                {
                    "name": "Thoughtbox-2.2.0-arm64.zip",
                    "browser_download_url": "https://gh.test/download/Thoughtbox-2.2.0-arm64.zip"
                }
            ]
        })
        .to_string();
        let arm64 = parse_release(&arm64_json).unwrap();
        assert_eq!(
            arm64.zip.as_deref(),
            Some("https://gh.test/download/Thoughtbox-2.2.0-arm64.zip")
        );

        let bare = parse_release(&release_json("v2.1.0", "https://gh.test", false)).unwrap();
        assert_eq!(bare.zip, None);
        assert_eq!(bare.url(), Some("https://gh.test/page"));

        let minimal = parse_release(r#"{"tag_name":"v1.0.0"}"#).unwrap();
        assert_eq!(
            (minimal.zip, minimal.page, minimal.notes.len()),
            (None, None, 0)
        );

        let untagged =
            parse_release(&release_json("nightly", "https://gh.test", true)).unwrap_err();
        assert!(
            untagged.contains("\u{201C}nightly\u{201D}, which is not a version"),
            "{untagged}"
        );
        let broken = parse_release("This is not what GitHub says.").unwrap_err();
        assert!(broken.contains("could not read GitHub"), "{broken}");
    }

    #[test]
    fn state_transitions() {
        assert_eq!(UpdateState::Idle.start(), Some(UpdateState::Checking));
        assert_eq!(
            UpdateState::Failed("x".into()).start(),
            Some(UpdateState::Checking)
        );
        assert_eq!(UpdateState::UpToDate.start(), Some(UpdateState::Checking));
        assert_eq!(UpdateState::Checking.start(), None);
        assert!(UpdateState::Checking.is_busy());
        assert!(!UpdateState::Idle.is_busy());
    }

    #[test]
    fn finds_an_update_on_a_mock_github() {
        let body = release_json("v99.0.0", "http://127.0.0.1:9", true);
        let (base, requests) = serve(vec![json_answer("200 OK", &body)]);
        let state = check_updates(&format!("{base}/good/releases/latest"), "1.4.2");
        assert_eq!(
            state,
            UpdateState::Available {
                version: "99.0.0".into(),
                url: "http://127.0.0.1:9/download/Thoughtbox-99.0.0.zip".into(),
                notes: vec![
                    "One change.".into(),
                    "Another change, on a line of its own.".into()
                ],
            }
        );
        let request = requests.recv().unwrap();
        assert!(
            request.starts_with("GET /good/releases/latest HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.contains("Accept: application/vnd.github+json\r\n"));
        assert!(request.contains("X-GitHub-Api-Version: 2022-11-28\r\n"));
        assert!(request.contains("User-Agent: Thoughtbox/"));
    }

    #[test]
    fn current_older_and_skipped_releases_are_up_to_date() {
        let (base, _rx) = serve(vec![
            json_answer(
                "200 OK",
                &release_json("v1.4.2", "http://127.0.0.1:1", true),
            ),
            json_answer(
                "200 OK",
                &release_json("v0.9.0", "http://127.0.0.1:1", true),
            ),
            json_answer(
                "200 OK",
                &release_json("v2.0.0", "http://127.0.0.1:1", true),
            ),
            json_answer(
                "200 OK",
                &release_json("v2.0.0", "http://127.0.0.1:1", true),
            ),
        ]);
        let feed = format!("{base}/releases/latest");
        assert_eq!(check_updates(&feed, "1.4.2"), UpdateState::UpToDate);
        assert_eq!(check_updates(&feed, "v1.4.2"), UpdateState::UpToDate);
        assert_eq!(
            check_updates_skipping(&feed, "1.4.2", Some("2.0.0")),
            UpdateState::UpToDate
        );
        assert!(matches!(
            check_updates_skipping(&feed, "1.4.2", Some("1.9.0")),
            UpdateState::Available { version, .. } if version == "2.0.0"
        ));
    }

    #[test]
    fn chunked_answers_are_read() {
        let body = release_json("v3.0.0", "http://127.0.0.1:9", true);
        let (a, b) = body.split_at(body.len() / 2);
        let answer = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x};ext=1\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        );
        let (base, _rx) = serve(vec![answer]);
        assert!(matches!(
            check_updates(&format!("{base}/r"), "1.0.0"),
            UpdateState::Available { version, .. } if version == "3.0.0"
        ));
    }

    #[test]
    fn failures_say_what_went_wrong() {
        let (base, _rx) = serve(vec![
            json_answer("404 Not Found", r#"{"message":"Not Found"}"#),
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\nThis is not what GitHub says."
                .into(),
            json_answer(
                "200 OK",
                &release_json("nightly", "http://127.0.0.1:1", true),
            ),
            json_answer("200 OK", r#"{"tag_name":"v99.0.0","assets":[]}"#),
            json_answer(
                "200 OK",
                &release_json("v99.0.0", "http://example.com", true),
            ),
        ]);
        let feed = format!("{base}/x");
        let failed = |state: UpdateState| match state {
            UpdateState::Failed(message) => message,
            other => panic!("expected a failure, got {other:?}"),
        };
        let missing = failed(check_updates(&feed, "1.0.0"));
        assert!(
            missing.contains("answered 404, \u{201C}not found\u{201D}"),
            "{missing}"
        );
        assert!(failed(check_updates(&feed, "1.0.0")).contains("could not read GitHub"));
        assert!(failed(check_updates(&feed, "1.0.0")).contains("which is not a version"));
        let bare = failed(check_updates(&feed, "1.0.0"));
        assert!(bare.contains("has no app to download"), "{bare}");
        let away = failed(check_updates(&feed, "1.0.0"));
        assert!(
            away.contains("only over https, and example.com is not"),
            "{away}"
        );
        let release = parse_release(&release_json("v2.0.0", "https://gh.test", true)).unwrap();
        let dev = decide(release, "dev", None).unwrap_err();
        assert!(
            dev.contains("\u{201C}dev\u{201D}, is not a version"),
            "{dev}"
        );
    }

    #[test]
    fn refuses_plain_http_off_this_network_and_nothing_listening() {
        let far = check_updates("http://example.com/releases/latest", "1.0.0");
        assert_eq!(
            far,
            UpdateState::Failed(
                "Thoughtbox asks for updates only over https, and example.com is not.".into()
            )
        );
        assert!(matches!(
            check_updates("ftp://x/y", "1.0.0"),
            UpdateState::Failed(_)
        ));
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let closed = check_updates(&format!("http://127.0.0.1:{port}/r"), "1.0.0");
        assert!(
            matches!(&closed, UpdateState::Failed(m) if m.contains("could not reach GitHub")),
            "{closed:?}"
        );
    }

    #[test]
    fn addresses_and_nearby_hosts() {
        let url = Url::parse("HTTPS://API.github.com/repos/a/b/releases/latest?x=1#frag").unwrap();
        assert_eq!(
            url,
            Url {
                https: true,
                host: "api.github.com".into(),
                port: 443,
                target: "/repos/a/b/releases/latest?x=1".into()
            }
        );
        assert_eq!(Url::parse("http://[::1]:8080").unwrap().target, "/");
        assert_eq!(Url::parse("http://[::1]:8080").unwrap().port, 8080);
        assert_eq!(Url::parse("http://h?q").unwrap().target, "/?q");
        assert_eq!(Url::parse("http://user@h/"), None);
        assert_eq!(Url::parse("http://h:notaport/"), None);
        assert_eq!(Url::parse("mailto:x"), None);
        assert_eq!(
            DEFAULT_FEED,
            "https://api.github.com/repos/iurysza/thoughtbox-app/releases/latest"
        );
        assert!(allowed(DEFAULT_FEED));
        for near in [
            "http://127.0.0.1:1/",
            "http://localhost/",
            "http://10.0.0.2/",
            "http://192.168.1.4/",
            "http://172.20.0.1/",
            "http://169.254.1.1/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://mac.local/",
            "http://studio/",
        ] {
            assert!(allowed(near), "{near}");
        }
        for far in [
            "http://8.8.8.8/",
            "http://example.com/",
            "http://172.32.0.1/",
            "http://0x7f.0.0.1/",
            "http://2130706433/",
            "http://[2001:db8::1]/",
        ] {
            assert!(!allowed(far), "{far}");
        }
    }

    #[test]
    fn responses_parse_with_and_without_lengths() {
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhiEXTRA"),
            Some((200, b"hi".to_vec()))
        );
        assert_eq!(
            parse_response(b"HTTP/1.0 503 Busy\r\n\r\nbody"),
            Some((503, b"body".to_vec()))
        );
        assert_eq!(parse_response(b"garbage"), None);
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"),
            None
        );
    }
}
