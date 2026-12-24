//! thoughtbox CLI + control-socket integration tests. Each test starts a real `thoughtbox-host`
//! on a real Unix socket in an isolated scratch directory and drives it with the real `thoughtbox` binary.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const CLI: &str = env!("CARGO_BIN_EXE_thoughtbox");
const HOST: &str = env!("CARGO_BIN_EXE_thoughtbox-host");

const DRAFT: &str = "# CLI Integration Draft\n\nThis clear opening feels very good and sets a steady rhythm for readers.\n\nThe closing paragraph keeps a steady rhythm all the way to the end.\n";

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh scratch directory guaranteed to leave enough room for a macOS Unix domain socket
/// (`sun_path` <= 103 bytes) even when running inside a deeply nested git worktree.
fn scratch() -> PathBuf {
    let tag = format!(
        "c{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    );
    let target_candidate = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&tag);
    // Reserve space for `/control.sock.lock` (18 bytes) inside the directory.
    let dir = if target_candidate.as_os_str().len() + 20 <= 103 {
        target_candidate
    } else {
        PathBuf::from("/tmp").join(format!("tb-{tag}"))
    };
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Host {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    socket: PathBuf,
}

impl Host {
    fn start(socket: &Path, args: &[&str]) -> Host {
        let mut child = Command::new(HOST)
            .arg("--socket")
            .arg(socket)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn thoughtbox-host");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut host = Host {
            child,
            stdin,
            stdout,
            socket: socket.to_path_buf(),
        };
        let ready = host.line();
        assert!(
            ready.starts_with("ready "),
            "host did not get ready: {ready:?}\n{}",
            host.stderr()
        );
        host
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        line.trim_end().to_string()
    }

    fn stderr(&mut self) -> String {
        let _ = self.child.kill();
        let mut err = String::new();
        if let Some(mut stream) = self.child.stderr.take() {
            let _ = stream.read_to_string(&mut err);
        }
        err
    }

    fn send(&mut self, command: &str) -> String {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{command}").unwrap();
        stdin.flush().unwrap();
        self.line()
    }

    fn cli(&self, args: &[&str]) -> Output {
        thoughtbox_cli(&self.socket, args, None)
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cli(args);
        assert!(
            out.status.success(),
            "thoughtbox {args:?} failed ({:?})\nstdout: {}\nstderr: {}",
            out.status,
            text(&out.stdout),
            text(&out.stderr)
        );
        text(&out.stdout)
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).expect("JSON stdout")
    }

    /// Runs a command that must fail and returns its JSON error object.
    fn fails(&self, args: &[&str]) -> Value {
        let out = self.cli(args);
        assert!(
            !out.status.success(),
            "expected failure: thoughtbox {args:?}\nstdout: {}",
            text(&out.stdout)
        );
        let err: Value = serde_json::from_str(&text(&out.stderr)).expect("JSON stderr");
        assert_eq!(err["ok"], false);
        err["error"].clone()
    }

    fn wait_exit(&mut self, limit: Duration) -> std::process::ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                started.elapsed() < limit,
                "host did not exit within {limit:?}"
            );
            #[expect(
                clippy::disallowed_methods,
                reason = "test polls child host exit status with timeout"
            )]
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn thoughtbox_cli(socket: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(CLI)
        .arg("--socket")
        .arg(socket)
        .args(args)
        .env_remove("THOUGHTBOX_SOCKET")
        .env_remove("WRITEON_SOCKET")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn thoughtbox");
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn draft(dir: &Path) -> PathBuf {
    let path = dir.join("draft.md");
    fs::write(&path, DRAFT).unwrap();
    path
}

#[test]
fn offline_socket_is_a_connection_error() {
    let dir = scratch();
    let out = thoughtbox_cli(&dir.join("control.sock"), &["windows", "--json"], None);
    assert_eq!(out.status.code(), Some(1));
    let err: Value = serde_json::from_str(&text(&out.stderr)).unwrap();
    assert_eq!(err["error"]["code"], "connection_failed");
    assert!(out.stdout.is_empty());

    let human = thoughtbox_cli(&dir.join("control.sock"), &["windows"], None);
    assert_eq!(human.status.code(), Some(1));
    assert!(
        text(&human.stderr).starts_with("error: Thoughtbox is not running"),
        "{}",
        text(&human.stderr)
    );
}

#[test]
fn direct_edit_commands_are_usage_errors() {
    let dir = scratch();
    let socket = dir.join("control.sock");
    for bad in [
        "edit", "insert", "replace", "delete", "bold", "italic", "ghost",
    ] {
        let out = thoughtbox_cli(&socket, &[bad], None);
        assert_eq!(out.status.code(), Some(2), "{bad} must exit 2");
        assert!(
            text(&out.stderr).contains("direct editing is not allowed"),
            "{bad}: {}",
            text(&out.stderr)
        );
    }
    let json = thoughtbox_cli(&socket, &["review", "comment", "--json"], None);
    assert_eq!(json.status.code(), Some(2));
    let err: Value = serde_json::from_str(&text(&json.stderr)).unwrap();
    assert_eq!(err["error"]["code"], "usage");
    assert_eq!(
        err["error"]["message"],
        "`review comment` requires --body <text>."
    );

    let bad_int = thoughtbox_cli(
        &socket,
        &["review", "comment", "--block", "two", "--body", "x"],
        None,
    );
    assert_eq!(bad_int.status.code(), Some(2));
    assert_eq!(
        text(&bad_int.stderr).trim(),
        "error: Option --block expects an integer, got \"two\"."
    );

    let help = thoughtbox_cli(&socket, &["--help"], None);
    assert!(help.status.success());
    let help_stdout = text(&help.stdout);
    assert!(help_stdout.starts_with("thoughtbox — read-and-review CLI for Thoughtbox"));
    assert!(
        help_stdout.contains("-V, --version"),
        "help output should document -V, --version:\n{help_stdout}"
    );
}

#[test]
fn version_flag_prints_package_version() {
    let expected = format!("thoughtbox {}\n", env!("CARGO_PKG_VERSION"));
    for flag in ["--version", "-V"] {
        let out = Command::new(CLI)
            .arg(flag)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("run thoughtbox --version");
        assert!(
            out.status.success(),
            "thoughtbox {flag} failed: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stdout), expected, "flag {flag}");
        assert!(out.stderr.is_empty(), "flag {flag} stderr should be empty");
    }
}

#[test]
fn read_review_batch_focus_resolve_delete_clear_and_errors() {
    let dir = scratch();
    let file = draft(&dir);
    let host = Host::start(
        &dir.join("control.sock"),
        &["--read", file.to_str().unwrap()],
    );

    let listed = host.json(&["windows", "--json"]);
    let windows = listed["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    let w = &windows[0];
    assert_eq!(w["id"], "w1");
    assert_eq!(w["front"], true);
    assert_eq!(w["reviewCount"], 0);
    assert!(w["words"].as_u64().unwrap() >= 20, "{w}");
    assert_eq!(w["title"], "draft.md");
    assert_eq!(
        w["path"],
        fs::canonicalize(&file).unwrap().to_str().unwrap()
    );
    let human = host.ok(&["windows"]);
    assert!(
        human.starts_with("* w1  draft.md  [29 words, 0 reviews]  ("),
        "{human}"
    );

    let doc = host.json(&["read", "--format", "json"]);
    assert_eq!(doc["window"], "w1");
    assert_eq!(doc["ui"]["read"], true);
    assert_eq!(doc["ui"]["review"], false);
    let blocks = doc["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 5, "the final newline is not a block");
    assert_eq!(blocks[0]["kind"], "h");
    assert_eq!(blocks[0]["level"], 1);
    assert!(
        blocks[0]["text"]
            .as_str()
            .unwrap()
            .contains("CLI Integration Draft")
    );
    assert_eq!(
        doc["selection"]["start"],
        json!({ "block": 0, "offset": 0 })
    );
    let raw_read = host.ok(&["read", "--json"]);
    let at = |key: &str| {
        raw_read
            .find(&format!("\n  \"{key}\""))
            .unwrap_or_else(|| panic!("no top-level {key}"))
    };
    let keys = [
        "blocks",
        "counts",
        "markdown",
        "path",
        "reviewCount",
        "selection",
        "text",
        "title",
        "ui",
        "window",
    ];
    assert!(
        keys.windows(2).all(|pair| at(pair[0]) < at(pair[1])),
        "keys are not sorted:\n{raw_read}"
    );
    assert!(raw_read.contains("\n    {\n      \"index\": 0,\n      \"kind\": \"h\",\n      \"length\": 21,\n      \"level\": 1,"), "{raw_read}");
    let md_before = host.ok(&["read", "--format", "markdown"]);
    let txt_before = host.ok(&["read", "--format", "text"]);
    assert!(md_before.starts_with("# CLI Integration Draft"));
    assert!(txt_before.starts_with("CLI Integration Draft"));
    assert_eq!(
        md_before, DRAFT,
        "markdown output is the document, blank lines trimmed, plus a newline"
    );

    let general = host.json(&[
        "review",
        "comment",
        "--general",
        "--body",
        "Tight structure overall.",
        "--author",
        "Claude",
        "--json",
    ]);
    assert_eq!(general["review"]["scope"], "document");
    assert_eq!(general["review"]["kind"], "general");
    assert_eq!(general["review"]["author"], "Claude");
    let id_pattern = |id: &str| {
        id.len() == 7
            && id.starts_with('r')
            && id[1..]
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
    };
    assert!(id_pattern(general["review"]["id"].as_str().unwrap()));
    assert_eq!(
        host.json(&["read", "--json"])["ui"],
        json!({
            "read": false, "alternates": false, "panel": false, "overflow": false,
            "review": true, "lab": false, "source": false, "vim": false,
        })
    );

    let block = host.json(&[
        "review",
        "comment",
        "--block",
        "4",
        "--body",
        "Strong close.",
        "--json",
    ]);
    assert_eq!(block["review"]["scope"], "paragraph");
    assert_eq!(block["review"]["anchor"]["block"], 4);
    let block_id = block["review"]["id"].as_str().unwrap().to_string();

    let quote = host.json(&[
        "review",
        "comment",
        "--quote",
        "clear opening",
        "--body",
        "Strong hook.",
        "--json",
    ]);
    assert_eq!(quote["review"]["scope"], "inline");
    assert_eq!(quote["review"]["anchor"]["block"], 2);
    assert_eq!(quote["review"]["anchor"]["start"], 5);
    assert_eq!(quote["review"]["anchor"]["end"], 18);
    let quote_id = quote["review"]["id"].as_str().unwrap().to_string();

    let suggestion = host.json(&[
        "review",
        "suggest",
        "--quote",
        "very good",
        "--replace",
        "crisp",
        "--body",
        "More vivid adjective.",
        "--author",
        "Claude",
        "--json",
    ]);
    assert_eq!(suggestion["review"]["kind"], "suggestion");
    assert_eq!(suggestion["review"]["suggestion"], "crisp");
    let sug_id = suggestion["review"]["id"].as_str().unwrap().to_string();

    let batch_payload = json!([
        { "general": true, "body": "Batch general note.", "author": "Reviewer" },
        { "block": 2, "quote": "steady rhythm", "body": "Nice cadence.", "author": "Reviewer" },
        { "block": 4, "quote": "steady rhythm", "replace": "measured pace", "body": "Avoid repeating rhythm.", "author": "Reviewer" },
    ])
    .to_string();
    let batch = thoughtbox_cli(
        &host.socket,
        &["review", "batch", "--json"],
        Some(&batch_payload),
    );
    assert!(batch.status.success(), "{}", text(&batch.stderr));
    let batch: Value = serde_json::from_slice(&batch.stdout).unwrap();
    assert_eq!(batch["count"], 3);
    assert_eq!(batch["reviews"].as_array().unwrap().len(), 3);
    assert_eq!(batch["reviews"][2]["kind"], "suggestion");

    let open = host.json(&["review", "list", "--status", "open", "--json"]);
    assert_eq!(open["counts"]["open"], 7);
    assert_eq!(open["reviews"].as_array().unwrap().len(), 7);
    let order: Vec<&str> = open["reviews"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["scope"].as_str().unwrap())
        .collect();
    assert_eq!(
        &order[..2],
        ["document", "document"],
        "document notes come first"
    );
    assert!(host.ok(&["review", "list"]).contains(&sug_id));
    assert_eq!(
        host.json(&["windows", "--json"])["windows"][0]["reviewCount"],
        7
    );

    let focus = host.json(&["review", "focus", &sug_id, "--json"]);
    assert_eq!(focus["ok"], true);
    assert_eq!(focus["review"]["id"], sug_id.as_str());
    assert_eq!(
        host.json(&["review", "list", "--json"])["activeId"],
        sug_id.as_str()
    );

    let resolved = host.json(&["review", "resolve", &quote_id, "--json"]);
    assert_eq!(resolved["status"], "resolved");
    assert_eq!(
        host.json(&["review", "list", "--status", "open", "--json"])["reviews"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        host.json(&["review", "list", "--status", "all", "--json"])["reviews"]
            .as_array()
            .unwrap()
            .len(),
        7
    );

    assert_eq!(
        host.json(&["review", "delete", &block_id, "--json"])["deleted"],
        true
    );
    assert_eq!(
        host.json(&["review", "list", "--status", "all", "--json"])["reviews"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        host.fails(&["review", "delete", &block_id, "--json"])["code"],
        "not_found"
    );

    assert_eq!(host.json(&["review", "close", "--json"])["open"], false);
    assert_eq!(
        host.json(&["read", "--format", "json"])["ui"]["review"],
        false
    );
    assert_eq!(host.json(&["review", "open", "--json"])["open"], true);
    assert_eq!(
        host.json(&["read", "--format", "json"])["ui"]["review"],
        true
    );
    assert_eq!(
        host.ok(&["review", "close"]).trim(),
        "Review sidebar closed."
    );

    let ambiguous = host.fails(&[
        "review",
        "comment",
        "--quote",
        "steady rhythm",
        "--body",
        "Ambiguous",
        "--json",
    ]);
    assert_eq!(ambiguous["code"], "ambiguous_quote");
    assert_eq!(ambiguous["matches"].as_array().unwrap().len(), 2);
    let human = host.cli(&[
        "review",
        "comment",
        "--quote",
        "steady rhythm",
        "--body",
        "Ambiguous",
    ]);
    assert_eq!(human.status.code(), Some(1));
    let human_err = text(&human.stderr);
    assert!(
        human_err.starts_with("error [ambiguous_quote]: Quote \"steady rhythm\" matched 2 places"),
        "{human_err}"
    );
    assert!(human_err.contains("  [2] block 4: "), "{human_err}");

    let second = host.json(&[
        "review",
        "comment",
        "--quote",
        "steady rhythm",
        "--occurrence",
        "2",
        "--body",
        "Second match",
        "--json",
    ]);
    assert_eq!(second["review"]["anchor"]["block"], 4);

    assert_eq!(
        host.fails(&[
            "review",
            "comment",
            "--quote",
            "nonexistent phrase",
            "--body",
            "Nope",
            "--json"
        ])["code"],
        "quote_not_found"
    );
    assert_eq!(
        host.fails(&[
            "review", "comment", "--block", "1", "--body", "Blank", "--json"
        ])["code"],
        "blank_block"
    );
    assert_eq!(
        host.fails(&[
            "review", "comment", "--block", "99", "--body", "Far", "--json"
        ])["code"],
        "invalid_block"
    );
    assert_eq!(
        host.fails(&[
            "review",
            "suggest",
            "--quote",
            "very good",
            "--replace",
            "very good",
            "--json"
        ])["code"],
        "no_change"
    );
    assert_eq!(
        host.fails(&["read", "--window", "w999", "--format", "json"])["code"],
        "unknown_window"
    );
    let bad_batch = thoughtbox_cli(
        &host.socket,
        &["review", "batch", "--json"],
        Some(r#"[{"general":true,"body":"ok"},{"block":1,"body":"blank"}]"#),
    );
    assert_eq!(bad_batch.status.code(), Some(1));
    let bad_batch: Value = serde_json::from_slice(&bad_batch.stderr).unwrap();
    assert_eq!(bad_batch["error"]["code"], "blank_block");
    assert_eq!(bad_batch["error"]["index"], 1);
    assert!(
        bad_batch["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Batch item 1: ")
    );
    assert_eq!(
        host.json(&["review", "list", "--json"])["counts"]["total"],
        7,
        "a failed batch adds nothing"
    );

    let raw = |line: &[u8]| -> Value {
        let mut stream = UnixStream::connect(&host.socket).unwrap();
        stream.write_all(line).unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        serde_json::from_str(reply.trim()).unwrap()
    };
    let edit = raw(b"{\"id\":\"raw1\",\"method\":\"doc.edit\",\"params\":{\"text\":\"hacked\"}}\n");
    assert_eq!(edit["ok"], false);
    assert_eq!(edit["id"], "raw1");
    assert_eq!(edit["error"]["code"], "unknown_method");
    assert_eq!(raw(b"not json\n")["error"]["code"], "invalid_json");
    assert_eq!(raw(b"[1,2]\n")["error"]["code"], "invalid_request");

    assert_eq!(
        host.json(&["review", "clear", "--resolved", "--json"])["removed"],
        1
    );
    assert_eq!(host.json(&["review", "clear", "--json"])["remaining"], 0);
    assert_eq!(
        host.json(&["review", "list", "--json"])["reviews"],
        json!([])
    );
    assert_eq!(host.ok(&["review", "list"]).trim(), "No review items.");

    assert_eq!(
        host.ok(&["read", "--format", "markdown"]),
        md_before,
        "the document changed"
    );
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        DRAFT,
        "the file on disk changed"
    );
}

#[test]
fn same_request_id_applies_a_review_change_once() {
    let dir = scratch();
    let file = draft(&dir);
    let host = Host::start(&dir.join("control.sock"), &[file.to_str().unwrap()]);
    let retry = [
        "--request-id",
        "cli-retry-1",
        "review",
        "comment",
        "--general",
        "--body",
        "Only once.",
        "--json",
    ];
    let once = host.json(&retry);
    let again = host.json(&retry);
    assert_eq!(once["review"]["id"], again["review"]["id"]);
    let bodies: Vec<Value> = host.json(&["review", "list", "--json"])["reviews"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["body"].clone())
        .collect();
    assert_eq!(bodies, [json!("Only once.")]);
    let fresh = host.json(&[
        "review",
        "comment",
        "--general",
        "--body",
        "Only once.",
        "--json",
    ]);
    assert_ne!(
        fresh["review"]["id"], once["review"]["id"],
        "a new request id is a new comment"
    );

    // A refused change is not remembered as an answer when the failure is transient.
    let missing = [
        "--request-id",
        "cli-retry-2",
        "review",
        "comment",
        "--window",
        "w9",
        "--general",
        "--body",
        "x",
        "--json",
    ];
    assert_eq!(host.fails(&missing)["code"], "unknown_window");
    assert_eq!(host.fails(&missing)["code"], "unknown_window");
}

#[test]
fn second_host_on_a_live_socket_is_refused_and_leaves_it_working() {
    let dir = scratch();
    let file = draft(&dir);
    let socket = dir.join("control.sock");
    let host = Host::start(&socket, &[file.to_str().unwrap()]);
    let second = Command::new(HOST)
        .arg("--socket")
        .arg(&socket)
        .arg("--timeout")
        .arg("5")
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(1));
    assert!(
        text(&second.stderr).contains("already"),
        "{}",
        text(&second.stderr)
    );
    assert!(
        socket.exists(),
        "the second host removed the first host's socket"
    );
    host.json(&["windows", "--json"]);
}

#[test]
fn stale_socket_from_a_killed_host_is_replaced() {
    let dir = scratch();
    let socket = dir.join("control.sock");
    let mut first = Host::start(&socket, &[]);
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    assert!(socket.exists(), "a killed host leaves its socket file");
    let out = thoughtbox_cli(&socket, &["windows", "--json"], None);
    assert_eq!(out.status.code(), Some(1));
    let second = Host::start(&socket, &[]);
    let windows = second.json(&["windows", "--json"]);
    assert_eq!(windows["windows"][0]["title"], "Untitled");
    assert_eq!(windows["windows"][0]["path"], Value::Null);
}

#[test]
fn in_flight_request_drains_before_quit_and_new_requests_are_refused() {
    let dir = scratch();
    let file = draft(&dir);
    let socket = dir.join("control.sock");
    let mut host = Host::start(
        &socket,
        &["--slow", "review.comment=1500", file.to_str().unwrap()],
    );

    let first_socket = socket.clone();
    let first = thread::spawn(move || {
        thoughtbox_cli(
            &first_socket,
            &[
                "review",
                "comment",
                "--general",
                "--body",
                "Drained before the flush.",
                "--json",
            ],
            None,
        )
    });
    #[expect(
        clippy::disallowed_methods,
        reason = "test waits for in-flight slow CLI request to reach host before sending quit"
    )]
    thread::sleep(Duration::from_millis(400));
    assert_eq!(host.send("quit"), "quitting");

    let probe = host.fails(&["windows", "--json"]);
    assert_eq!(probe["code"], "shutting_down");
    assert!(
        !first.is_finished(),
        "quitting finished while the first comment was still under way"
    );
    let late = host.fails(&[
        "review",
        "comment",
        "--general",
        "--body",
        "Too late.",
        "--json",
    ]);
    assert_eq!(late["code"], "shutting_down");

    let out = first.join().unwrap();
    assert!(
        out.status.success(),
        "the in-flight comment must finish: {}",
        text(&out.stderr)
    );
    let done: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(done["review"]["body"], "Drained before the flush.");

    assert_eq!(host.line(), "stopped");
    assert!(host.wait_exit(Duration::from_secs(5)).success());
    assert!(!socket.exists(), "the socket is removed on quit");
    assert_eq!(
        thoughtbox_cli(&socket, &["windows", "--json"], None)
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn front_follows_the_window_brought_forward_last() {
    let dir = scratch();
    let file = draft(&dir);
    let mut host = Host::start(&dir.join("control.sock"), &[file.to_str().unwrap()]);
    let front = |host: &Host| -> Vec<String> {
        host.json(&["windows", "--json"])["windows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["front"] == true)
            .map(|w| w["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(host.send("new"), "opened w2");
    assert_eq!(front(&host), ["w2"]);
    assert_eq!(host.json(&["read", "--json"])["window"], "w2");
    assert_eq!(host.send("front w1"), "front w1");
    assert_eq!(front(&host), ["w1"]);
    assert_eq!(host.send("front w2"), "front w2");
    assert_eq!(front(&host), ["w2"]);

    // Targeting a window that is not in front.
    let note = host.json(&[
        "review",
        "comment",
        "--window",
        "w1",
        "--block",
        "2",
        "--body",
        "Back window.",
        "--json",
    ]);
    assert_eq!(note["window"], "w1");
    assert_eq!(
        host.json(&["review", "list", "--json"])["counts"]["total"],
        0,
        "w2 has no notes"
    );
    assert_eq!(
        host.json(&["review", "list", "--window", "w1", "--json"])["counts"]["total"],
        1
    );

    assert_eq!(host.send("close w2"), "closed w2");
    assert_eq!(host.send("close w1"), "closed w1");
    assert_eq!(host.fails(&["read", "--json"])["code"], "no_window");
    assert_eq!(host.ok(&["windows"]).trim(), "No open Thoughtbox windows.");
}

#[test]
fn unicode_offsets_are_utf16_on_the_wire() {
    let dir = scratch();
    let path = dir.join("uni.md");
    fs::write(&path, "Olá 😀 mundo, olá de novo.").unwrap();
    let host = Host::start(&dir.join("control.sock"), &[path.to_str().unwrap()]);
    let note = host.json(&[
        "review", "comment", "--quote", "mundo", "--body", "Nice.", "--json",
    ]);
    assert_eq!(note["review"]["anchor"]["start"], 7);
    assert_eq!(note["review"]["anchor"]["end"], 12);
    assert_eq!(note["review"]["anchor"]["contextBefore"], "Olá 😀 ");
    let doc = host.json(&["read", "--json"]);
    assert_eq!(doc["blocks"][0]["length"], 26);
    assert_eq!(doc["counts"]["chars"], 26);
}

#[test]
fn socket_path_too_long_is_reported() {
    let long = format!("/tmp/{}/control.sock", "x".repeat(110));
    let out = thoughtbox_cli(Path::new(&long), &["windows", "--json"], None);
    assert_eq!(out.status.code(), Some(1));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["code"], "connection_failed");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Control socket path exceeds 103 bytes")
    );
}

#[test]
fn reviews_saved_in_the_file_are_listed_and_follow_outside_edits() {
    use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};

    let dir = scratch();
    let mut doc = editor::Editor::decode(DRAFT);
    doc.set_reviews(vec![ReviewItem {
        id: "rsaved".into(),
        kind: Kind::Suggestion,
        scope: Scope::Inline,
        body: "Sharper.".into(),
        status: Status::Open,
        created_at: 1,
        author: Some("agent".into()),
        suggestion: Some("strong".into()),
        anchor: Some(Anchor {
            context_before: "This clear opening feels ".into(),
            context_after: " and sets a steady rhythm".into(),
            ..Anchor::new(2, 25, 34, "very good")
        }),
    }]);
    let saved = doc.encode();
    assert!(saved.contains("\"reviews\":["));
    let same = dir.join("same.md");
    fs::write(&same, &saved).unwrap();
    let moved = dir.join("moved.md");
    fs::write(
        &moved,
        saved.replacen("This clear", "A new first line.\n\nThis clear", 1),
    )
    .unwrap();
    let host = Host::start(
        &dir.join("control.sock"),
        &[same.to_str().unwrap(), moved.to_str().unwrap()],
    );

    let listed = host.json(&["review", "list", "--window", "w1", "--json"]);
    assert_eq!(listed["reviews"][0]["id"], "rsaved");
    assert_eq!(listed["reviews"][0]["anchor"]["block"], 2);
    assert_eq!(listed["counts"]["open"], 1);

    let listed = host.json(&["review", "list", "--window", "w2", "--json"]);
    let anchor = &listed["reviews"][0]["anchor"];
    assert_eq!(anchor["block"], 4);
    assert_eq!(anchor["start"], 25);
    assert!(anchor.get("detached").is_none(), "{anchor}");
}

#[test]
fn raw_socket_rpc_dispatches_without_poll_tick_delay() {
    let dir = scratch();
    let file = draft(&dir);
    let socket = dir.join("control.sock");
    let _host = Host::start(&socket, &[file.to_str().unwrap()]);

    let raw_rpc = |id: &str, method: &str| -> (Value, Duration) {
        let req = format!("{}\n", json!({ "id": id, "method": method, "params": {} }));
        let started = Instant::now();
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(req.as_bytes()).unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let elapsed = started.elapsed();
        let parsed: Value = serde_json::from_str(&line).unwrap();
        (parsed, elapsed)
    };

    // Warm up once, then measure 20 sequential `windows` and `doc.read` calls.
    assert_eq!(raw_rpc("warm-w", "windows").0["ok"], true);
    assert_eq!(raw_rpc("warm-r", "doc.read").0["ok"], true);

    let mut win_samples = Vec::with_capacity(20);
    let mut read_samples = Vec::with_capacity(20);
    for i in 0..20 {
        let (w_resp, w_dt) = raw_rpc(&format!("w-{i}"), "windows");
        assert_eq!(w_resp["ok"], true);
        win_samples.push(w_dt);

        let (r_resp, r_dt) = raw_rpc(&format!("r-{i}"), "doc.read");
        assert_eq!(r_resp["ok"], true);
        read_samples.push(r_dt);
    }
    win_samples.sort();
    read_samples.sort();
    let win_median = win_samples[win_samples.len() / 2];
    let read_median = read_samples[read_samples.len() / 2];
    assert!(
        win_median < Duration::from_millis(3),
        "expected raw `windows` RPC median < 3ms, got {win_median:?}"
    );
    assert!(
        read_median < Duration::from_millis(4),
        "expected raw `doc.read` RPC median < 4ms, got {read_median:?}"
    );
}
