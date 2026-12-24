//! thoughtbox: read-and-review CLI for Thoughtbox. It talks newline-delimited JSON-RPC
//! to the app's control socket and never edits document text.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// `sizeof(sockaddr_un.sun_path)` on macOS.
const SUN_PATH_LEN: usize = 104;

enum CliError {
    Usage(String),
    Connection(String),
    Rpc {
        code: String,
        message: String,
        details: Map<String, Value>,
    },
}

type Result<T> = std::result::Result<T, CliError>;

fn usage<T>(message: impl Into<String>) -> Result<T> {
    Err(CliError::Usage(message.into()))
}

struct SocketClient {
    path: PathBuf,
    /// Every request carries this id. The app answers a repeated mutating request with the
    /// same id as it answered the first, without applying it again.
    request_id: String,
}

/// `--socket`, else `$THOUGHTBOX_SOCKET` (or legacy `$WRITEON_SOCKET`), else Thoughtbox's default.
fn resolve_socket(explicit: Option<String>) -> PathBuf {
    if let Some(path) = explicit.filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    for key in ["THOUGHTBOX_SOCKET", "WRITEON_SOCKET"] {
        if let Ok(env) = std::env::var(key)
            && !env.is_empty()
        {
            return PathBuf::from(env);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join("Library/Application Support/Thoughtbox/control.sock")
}

fn new_uuid() -> String {
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if filled.is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seed = nanos ^ (u128::from(std::process::id()) << 64);
        bytes = seed.to_le_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

impl SocketClient {
    fn call(&self, method: &str, params: Map<String, Value>) -> Result<Map<String, Value>> {
        let path = self.path.display().to_string();
        if self.path.as_os_str().len() >= SUN_PATH_LEN {
            return Err(CliError::Connection(format!(
                "Control socket path exceeds {} bytes: {path}",
                SUN_PATH_LEN - 1
            )));
        }
        let mut stream = UnixStream::connect(&self.path).map_err(|err| match err.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => CliError::Connection(format!(
                "Thoughtbox is not running or its control socket is unavailable at {path}. Launch Thoughtbox and try again."
            )),
            _ => CliError::Connection(format!("Failed to connect to Thoughtbox at {path}: {err}")),
        })?;
        let timeout = Some(Duration::from_secs(15));
        let _ = stream.set_read_timeout(timeout);
        let _ = stream.set_write_timeout(timeout);

        let request = json!({ "id": self.request_id, "method": method, "params": params });
        let mut payload =
            serde_json::to_vec(&request).map_err(|e| CliError::Connection(e.to_string()))?;
        payload.push(b'\n');
        stream
            .write_all(&payload)
            .map_err(|e| CliError::Connection(format!("Write failed: {e}")))?;

        let mut response = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Some(nl) = chunk[..n].iter().position(|b| *b == b'\n') {
                        response.extend_from_slice(&chunk[..nl]);
                        break;
                    }
                    response.extend_from_slice(&chunk[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return Err(CliError::Connection(format!(
                        "Timed out or failed reading reply from Thoughtbox: {e}"
                    )));
                }
            }
        }

        let invalid =
            || CliError::Connection("Received an invalid response from Thoughtbox.".into());
        let parsed: Map<String, Value> = match serde_json::from_slice::<Value>(&response) {
            Ok(Value::Object(map)) if !response.is_empty() => map,
            _ => return Err(invalid()),
        };
        if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(parsed
                .get("result")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default());
        }
        let mut details = parsed
            .get("error")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let code = details
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("error")
            .to_string();
        let message = details
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Request failed.")
            .to_string();
        details.remove("code");
        details.remove("message");
        Err(CliError::Rpc {
            code,
            message,
            details,
        })
    }
}

/// A copy of `value` with object keys in sorted order at every level, as the original's
/// `.sortedKeys` output. Needed because a dependency may turn on `preserve_order`.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k.clone(), sorted(v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

fn print_json(value: &Value, to_stderr: bool) {
    let Ok(text) = serde_json::to_string_pretty(&sorted(value)) else {
        return;
    };
    if to_stderr {
        let _ = writeln!(io::stderr(), "{text}");
    } else {
        let _ = writeln!(io::stdout(), "{text}");
    }
}

fn out(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.replace('\n', " ");
    let flat = flat.trim();
    if flat.chars().count() <= max {
        return flat.to_string();
    }
    let mut cut: String = flat.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

const MAIN_HELP: &str = r#"thoughtbox — read-and-review CLI for Thoughtbox

Thoughtbox exposes strictly read-only document inspection and review annotations
over its local Unix socket. Direct text editing is intentionally disallowed.

Usage:
  thoughtbox [--socket <path>] [--request-id <id>] <command> [options]

Commands:
  windows [--json]
      List open Thoughtbox document windows.

  read [--window <id>] [--format json|markdown|text] [--json]
      Read the frontmost (or specified) document and its indexed blocks.

  review list [--window <id>] [--status open|all] [--json]
      List review comments and suggestions.

  review comment [--window <id>] (--general | --block <n> | --quote <text> [--block <n>] [--occurrence <n>])
                 --body <text> [--author <name>] [--json]
      Add a document-level, paragraph, or inline review comment.

  review suggest [--window <id>] (--block <n> | --quote <text> [--block <n>] [--occurrence <n>])
                 --replace <text> [--body <text>] [--author <name>] [--json]
      Add an in-place replacement suggestion (applied by the writer in Thoughtbox).

  review batch [--window <id>] [--json]
      Read a JSON array of comment/suggestion objects from stdin and add them atomically.

  review focus <id> [--window <id>] [--json]
      Open the Review sidebar, scroll to a note, and pulse its highlight.

  review resolve <id> [--window <id>] [--json]
      Mark a comment or suggestion as resolved.

  review delete <id> [--window <id>] [--json]
      Delete a review item by ID.

  review clear [--resolved] [--window <id>] [--json]
      Clear all review items (or only resolved/applied ones with --resolved).

  review open [--window <id>] [--json]
  review close [--window <id>] [--json]
      Open or close the Review sidebar.

Global options:
  --socket <path>   Override control socket path (default: $THOUGHTBOX_SOCKET or
                    ~/Library/Application Support/Thoughtbox/control.sock)
  --request-id <id> Idempotency key for the request (default: a new UUID). Retrying a
                    review change with the same id returns the first answer and does
                    not apply it again.
  --window <id>     Target window ID from `thoughtbox windows` (default: frontmost)
  --json            Emit JSON output
  -V, --version     Show version
  -h, --help        Show this help

Examples:
  thoughtbox windows --json
  thoughtbox read --format json
  thoughtbox review comment --general --body "Strong opening; tighten section 2." --author "Claude"
  thoughtbox review comment --block 2 --body "Consider splitting this paragraph."
  thoughtbox review suggest --quote "very good" --replace "sharp" --body "Stronger adjective"
  echo '[{"general":true,"body":"Ready for a final pass."}]' | thoughtbox review batch --json"#;

#[derive(Default)]
struct Flags {
    values: HashMap<String, String>,
    bools: HashSet<String>,
    positionals: Vec<String>,
}

impl Flags {
    fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn on(&self, name: &str) -> bool {
        self.bools.contains(name)
    }

    fn int(&self, name: &str) -> Result<Option<i64>> {
        match self.value(name) {
            None => Ok(None),
            Some(raw) => raw.parse::<i64>().map(Some).or_else(|_| {
                usage(format!(
                    "Option --{name} expects an integer, got \"{raw}\"."
                ))
            }),
        }
    }

    fn no_positionals(&self, what: &str) -> Result<()> {
        match self.positionals.first() {
            Some(extra) => usage(format!("Unexpected argument for `{what}`: {extra}")),
            None => Ok(()),
        }
    }

    fn window_params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        if let Some(window) = self.value("window") {
            params.insert("window".into(), json!(window));
        }
        params
    }
}

fn parse_flags(args: &[String], value_flags: &[&str], bool_flags: &[&str]) -> Result<Flags> {
    let mut flags = Flags::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            flags.positionals.extend(args[i + 1..].iter().cloned());
            break;
        }
        if arg == "-h" || arg == "--help" {
            flags.bools.insert("help".into());
            i += 1;
            continue;
        }
        if let Some(stripped) = arg.strip_prefix("--") {
            if let Some((name, value)) = stripped.split_once('=') {
                if !value_flags.contains(&name) {
                    return usage(format!("Unknown option: --{name}"));
                }
                flags.values.insert(name.into(), value.into());
                i += 1;
                continue;
            }
            if bool_flags.contains(&stripped) {
                flags.bools.insert(stripped.into());
                i += 1;
                continue;
            }
            if value_flags.contains(&stripped) {
                let Some(value) = args.get(i + 1) else {
                    return usage(format!("Option --{stripped} requires a value."));
                };
                flags.values.insert(stripped.into(), value.clone());
                i += 2;
                continue;
            }
            return usage(format!("Unknown option: {arg}"));
        }
        if arg.starts_with('-') && arg.chars().count() > 1 {
            return usage(format!("Unknown option: {arg}"));
        }
        flags.positionals.push(arg.clone());
        i += 1;
    }
    Ok(flags)
}

struct Leading {
    socket: Option<String>,
    request_id: Option<String>,
    rest: Vec<String>,
}

fn extract_global_flags(raw: &[String]) -> Result<Leading> {
    let mut leading = Leading {
        socket: None,
        request_id: None,
        rest: Vec::new(),
    };
    let mut i = 0;
    while i < raw.len() {
        let arg = &raw[i];
        if arg == "--socket" {
            let Some(path) = raw.get(i + 1) else {
                return usage("Option --socket requires a path.");
            };
            leading.socket = Some(path.clone());
            i += 2;
        } else if let Some(path) = arg.strip_prefix("--socket=") {
            leading.socket = Some(path.into());
            i += 1;
        } else if arg == "--request-id" {
            let Some(id) = raw.get(i + 1).filter(|id| !id.is_empty()) else {
                return usage("Option --request-id requires an id.");
            };
            leading.request_id = Some(id.clone());
            i += 2;
        } else if let Some(id) = arg.strip_prefix("--request-id=") {
            if id.is_empty() {
                return usage("Option --request-id requires an id.");
            }
            leading.request_id = Some(id.into());
            i += 1;
        } else {
            leading.rest.push(arg.clone());
            i += 1;
        }
    }
    Ok(leading)
}

fn str_of<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}

fn int_of(map: &Map<String, Value>, key: &str) -> Option<i64> {
    map.get(key).and_then(Value::as_i64)
}

fn run(raw: &[String]) -> Result<()> {
    if raw.is_empty() || raw.iter().any(|a| a == "-h" || a == "--help") {
        out(MAIN_HELP);
        return Ok(());
    }
    let leading = extract_global_flags(raw)?;
    let Some((command, tail)) = leading.rest.split_first() else {
        out(MAIN_HELP);
        return Ok(());
    };
    if command == "-V" || command == "--version" {
        if let Some(extra) = tail.first() {
            return usage(format!("Unexpected argument for `{command}`: {extra}"));
        }
        out(concat!("thoughtbox ", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    let client = SocketClient {
        path: resolve_socket(leading.socket),
        request_id: leading.request_id.unwrap_or_else(new_uuid),
    };

    match command.as_str() {
        "windows" => {
            let flags = parse_flags(tail, &[], &["json"])?;
            if let Some(extra) = flags.positionals.first() {
                return usage(format!("Unexpected argument for `windows`: {extra}"));
            }
            let result = client.call("windows", Map::new())?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let windows = result
                .get("windows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if windows.is_empty() {
                out("No open Thoughtbox windows.");
            }
            for win in windows.iter().filter_map(Value::as_object) {
                let id = str_of(win, "id").unwrap_or("?");
                let title = str_of(win, "title").unwrap_or("Untitled");
                let front = if win.get("front").and_then(Value::as_bool) == Some(true) {
                    "*"
                } else {
                    " "
                };
                let words = int_of(win, "words").unwrap_or(0);
                let reviews = int_of(win, "reviewCount").unwrap_or(0);
                let label = if reviews == 1 {
                    "1 review".to_string()
                } else {
                    format!("{reviews} reviews")
                };
                let path = str_of(win, "path")
                    .map(|p| format!("  ({p})"))
                    .unwrap_or_default();
                out(&format!(
                    "{front} {id}  {title}  [{words} words, {label}]{path}"
                ));
            }
            Ok(())
        }
        "read" => {
            let flags = parse_flags(tail, &["window", "format"], &["json"])?;
            if let Some(extra) = flags.positionals.first() {
                return usage(format!("Unexpected argument for `read`: {extra}"));
            }
            let format = if flags.on("json") {
                "json"
            } else {
                flags.value("format").unwrap_or("markdown")
            };
            if !["json", "markdown", "text"].contains(&format) {
                return usage(format!(
                    "Invalid --format \"{format}\". Expected json, markdown, or text."
                ));
            }
            let result = client.call("doc.read", flags.window_params())?;
            match format {
                "json" => print_json(&Value::Object(result), false),
                "text" => out(str_of(&result, "text").unwrap_or("")),
                _ => out(str_of(&result, "markdown").unwrap_or("")),
            }
            Ok(())
        }
        "review" => {
            let Some((sub, rest)) = tail.split_first() else {
                return usage(
                    "Missing review subcommand. Try: list, comment, suggest, batch, focus, resolve, delete, clear, open, close.",
                );
            };
            run_review(sub, rest, &client)
        }
        other => usage(format!(
            "Unknown command \"{other}\". Thoughtbox's CLI only supports `windows`, `read`, and `review` (direct editing is not allowed). Run `thoughtbox --help`."
        )),
    }
}

fn run_review(sub: &str, args: &[String], client: &SocketClient) -> Result<()> {
    match sub {
        "list" => {
            let flags = parse_flags(args, &["window", "status"], &["json"])?;
            flags.no_positionals("review list")?;
            let status = flags.value("status").unwrap_or("all");
            if status != "open" && status != "all" {
                return usage(format!(
                    "Invalid --status \"{status}\". Expected open or all."
                ));
            }
            let mut params = flags.window_params();
            params.insert("status".into(), json!(status));
            let result = client.call("review.list", params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let reviews = result
                .get("reviews")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if reviews.is_empty() {
                out("No review items.");
            }
            for item in reviews.iter().filter_map(Value::as_object) {
                let id = str_of(item, "id").unwrap_or("?");
                let kind = str_of(item, "kind").unwrap_or("comment");
                let status = str_of(item, "status").unwrap_or("open");
                let body = str_of(item, "body").unwrap_or("");
                let author = str_of(item, "author")
                    .map(|a| format!(" ({a})"))
                    .unwrap_or_default();
                let mut location = "doc".to_string();
                if let Some(anchor) = item.get("anchor").and_then(Value::as_object)
                    && let Some(block) = int_of(anchor, "block")
                {
                    let detached = if anchor.get("detached").and_then(Value::as_bool) == Some(true)
                    {
                        " [detached]"
                    } else {
                        ""
                    };
                    let quote = str_of(anchor, "quote")
                        .map(|q| format!(" \"{}\"", clip(q, 28)))
                        .unwrap_or_default();
                    location = format!("block {block}{quote}{detached}");
                }
                let extra = match (kind, str_of(item, "suggestion")) {
                    ("suggestion", Some(s)) => format!(" -> \"{}\"", clip(s, 28)),
                    _ => String::new(),
                };
                let body = if body.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", clip(body, 60))
                };
                out(&format!(
                    "{id}  [{status}/{kind}]  {location}{extra}{author}{body}"
                ));
            }
            Ok(())
        }
        "comment" => {
            let flags = parse_flags(
                args,
                &["window", "block", "quote", "occurrence", "body", "author"],
                &["general", "json"],
            )?;
            if let Some(extra) = flags.positionals.first() {
                return usage(format!(
                    "Unexpected positional argument for `review comment`: {extra}"
                ));
            }
            let Some(body) = flags.value("body").filter(|b| !b.trim().is_empty()) else {
                return usage("`review comment` requires --body <text>.");
            };
            let general = flags.on("general");
            let block = flags.int("block")?;
            let occurrence = flags.int("occurrence")?;
            let quote = flags.value("quote");
            if general && (block.is_some() || quote.is_some() || occurrence.is_some()) {
                return usage("Cannot combine --general with --block, --quote, or --occurrence.");
            }
            if !general && block.is_none() && quote.is_none() {
                return usage(
                    "`review comment` requires --general, --block <n>, or --quote <text>.",
                );
            }
            let mut params = flags.window_params();
            params.insert("body".into(), json!(body));
            params.insert("general".into(), json!(general));
            anchor_params(&mut params, block, quote, occurrence);
            if let Some(author) = flags.value("author") {
                params.insert("author".into(), json!(author));
            }
            let result = client.call("review.comment", params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let review = result
                .get("review")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let id = str_of(&review, "id").unwrap_or("?");
            let scope = str_of(&review, "scope").unwrap_or("comment");
            out(&format!("Added {scope} comment {id}"));
            Ok(())
        }
        "suggest" => {
            let flags = parse_flags(
                args,
                &[
                    "window",
                    "block",
                    "quote",
                    "occurrence",
                    "replace",
                    "body",
                    "author",
                ],
                &["json"],
            )?;
            if let Some(extra) = flags.positionals.first() {
                return usage(format!(
                    "Unexpected positional argument for `review suggest`: {extra}"
                ));
            }
            let Some(replace) = flags.value("replace") else {
                return usage("`review suggest` requires --replace <text>.");
            };
            let block = flags.int("block")?;
            let occurrence = flags.int("occurrence")?;
            let quote = flags.value("quote");
            if block.is_none() && quote.is_none() {
                return usage("`review suggest` requires --block <n> or --quote <text>.");
            }
            let mut params = flags.window_params();
            params.insert("replace".into(), json!(replace));
            anchor_params(&mut params, block, quote, occurrence);
            if let Some(body) = flags.value("body") {
                params.insert("body".into(), json!(body));
            }
            if let Some(author) = flags.value("author") {
                params.insert("author".into(), json!(author));
            }
            let result = client.call("review.suggest", params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let review = result
                .get("review")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            out(&format!(
                "Added suggestion {}",
                str_of(&review, "id").unwrap_or("?")
            ));
            Ok(())
        }
        "batch" => {
            let flags = parse_flags(args, &["window"], &["json"])?;
            if let Some(extra) = flags.positionals.first() {
                return usage(format!(
                    "Unexpected positional argument for `review batch`: {extra}"
                ));
            }
            let mut input = Vec::new();
            let _ = io::stdin().read_to_end(&mut input);
            if input.is_empty() {
                return usage("`review batch` expects a JSON array of review items on stdin.");
            }
            let parsed: Value = match serde_json::from_slice(&input) {
                Ok(value) => value,
                Err(err) => {
                    return usage(format!("Invalid JSON on stdin for `review batch`: {err}"));
                }
            };
            let Value::Array(items) = parsed else {
                return usage("`review batch` expects a JSON array on stdin.");
            };
            let mut params = flags.window_params();
            params.insert("items".into(), Value::Array(items));
            let result = client.call("review.batch", params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let count = int_of(&result, "count").unwrap_or(0);
            out(&format!(
                "Added {count} review item{}",
                if count == 1 { "" } else { "s" }
            ));
            Ok(())
        }
        "focus" | "resolve" | "delete" => {
            let flags = parse_flags(args, &["window"], &["json"])?;
            let [id] = flags.positionals.as_slice() else {
                return usage(format!("`review {sub}` requires exactly one review ID."));
            };
            let mut params = flags.window_params();
            params.insert("id".into(), json!(id));
            let result = client.call(&format!("review.{sub}"), params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let verb = match sub {
                "focus" => "Focused",
                "resolve" => "Resolved",
                _ => "Deleted",
            };
            out(&format!("{verb} {id}"));
            Ok(())
        }
        "clear" => {
            let flags = parse_flags(args, &["window"], &["resolved", "json"])?;
            flags.no_positionals("review clear")?;
            let mut params = flags.window_params();
            params.insert("resolvedOnly".into(), json!(flags.on("resolved")));
            let result = client.call("review.clear", params)?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            let removed = int_of(&result, "removed").unwrap_or(0);
            out(&format!(
                "Cleared {removed} review item{}",
                if removed == 1 { "" } else { "s" }
            ));
            Ok(())
        }
        "open" | "close" => {
            let flags = parse_flags(args, &["window"], &["json"])?;
            flags.no_positionals(&format!("review {sub}"))?;
            let result = client.call(&format!("review.{sub}"), flags.window_params())?;
            if flags.on("json") {
                print_json(&Value::Object(result), false);
                return Ok(());
            }
            out(if sub == "open" {
                "Review sidebar opened."
            } else {
                "Review sidebar closed."
            });
            Ok(())
        }
        other => usage(format!(
            "Unknown review subcommand \"{other}\". Expected list, comment, suggest, batch, focus, resolve, delete, clear, open, or close."
        )),
    }
}

fn anchor_params(
    params: &mut Map<String, Value>,
    block: Option<i64>,
    quote: Option<&str>,
    occurrence: Option<i64>,
) {
    if let Some(block) = block {
        params.insert("block".into(), json!(block));
    }
    if let Some(quote) = quote {
        params.insert("quote".into(), json!(quote));
    }
    if let Some(occurrence) = occurrence {
        params.insert("occurrence".into(), json!(occurrence));
    }
}

fn wants_json(args: &[String]) -> bool {
    if args.iter().any(|a| a == "--json" || a == "--format=json") {
        return true;
    }
    args.iter()
        .position(|a| a == "--format")
        .and_then(|i| args.get(i + 1))
        .is_some_and(|f| f == "json")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_errors = wants_json(&args);
    let fail = |code: &str, message: &str, details: Map<String, Value>| {
        if json_errors {
            let mut error = details;
            error.insert("code".into(), json!(code));
            error.insert("message".into(), json!(message));
            print_json(&json!({ "ok": false, "error": error }), true);
        }
    };
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            fail("usage", &message, Map::new());
            if !json_errors {
                eprintln!("error: {message}");
            }
            ExitCode::from(2)
        }
        Err(CliError::Connection(message)) => {
            fail("connection_failed", &message, Map::new());
            if !json_errors {
                eprintln!("error: {message}");
            }
            ExitCode::from(1)
        }
        Err(CliError::Rpc {
            code,
            message,
            details,
        }) => {
            if json_errors {
                fail(&code, &message, details);
            } else {
                eprintln!("error [{code}]: {message}");
                if let Some(matches) = details.get("matches").and_then(Value::as_array) {
                    for m in matches.iter().filter_map(Value::as_object) {
                        let occurrence = int_of(m, "occurrence").unwrap_or(0);
                        let block = int_of(m, "block").unwrap_or(0);
                        let preview = str_of(m, "preview").unwrap_or("");
                        eprintln!("  [{occurrence}] block {block}: {preview}");
                    }
                }
            }
            ExitCode::from(1)
        }
    }
}
