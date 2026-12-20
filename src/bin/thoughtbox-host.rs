//! thoughtbox-host: serves the `thoughtbox` control socket for documents loaded from disk, with no
//! window. It stands in for the GUI app in CLI integration tests and for agents that want to
//! review a file headlessly. Document text is never written back.
//!
//! Control lines on stdin (one reply line each on stdout):
//!   open <path>   open a document window in front    -> `opened <id>`
//!   new           open an untitled window in front   -> `opened <id>`
//!   front <id>    bring a window to the front        -> `front <id>`
//!   close <id>    close a window                     -> `closed <id>`
//!   quit          refuse new requests, finish in-flight ones, exit

#[path = "../control/mod.rs"]
mod control;

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use control::server::{Handler, Server};
use control::workspace::{SystemEntropy, Workspace};
use editor::Editor;

const HELP: &str = "\
thoughtbox-host - serve the thoughtbox control socket for documents on disk (no window)

Usage:
  thoughtbox-host [--socket <path>] [--read] [--timeout <s>] [--slow <method>=<ms>] [<file>...]

Each <file> opens a read-only document window (w1, w2, ...); the last one is in front.
With no files, one empty untitled window opens. Text is never written back to disk.

Options:
  --socket <path>         Socket path (default: $THOUGHTBOX_SOCKET or the app default)
  --read                  Start windows in read mode
  --timeout <s>           Quit after <s> seconds
  --slow <method>=<ms>    Delay answers to <method> (test harness for drain checks)
  -h, --help              Show this help

Stdin: open <path> | new | front <id> | close <id> | quit
";

struct Options {
    socket: PathBuf,
    read: bool,
    timeout: Option<f64>,
    slow: Vec<(String, u64)>,
    files: Vec<PathBuf>,
}

/// `$THOUGHTBOX_SOCKET` (or legacy `$WRITEON_SOCKET`), else `~/Library/Application Support/Thoughtbox/control.sock`.
pub fn default_socket() -> PathBuf {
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

fn parse(args: Vec<String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        socket: default_socket(),
        read: false,
        timeout: None,
        slow: Vec::new(),
        files: Vec::new(),
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| format!("Option {name} requires a value."))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--socket" => options.socket = PathBuf::from(value("--socket")?),
            "--read" => options.read = true,
            "--timeout" => {
                let raw = value("--timeout")?;
                let secs = raw.parse::<f64>().ok().filter(|s| *s > 0.0);
                options.timeout =
                    Some(secs.ok_or_else(|| format!("Invalid --timeout \"{raw}\"."))?);
            }
            "--slow" => {
                let raw = value("--slow")?;
                let (method, ms) = raw
                    .split_once('=')
                    .and_then(|(m, ms)| Some((m.to_string(), ms.parse::<u64>().ok()?)))
                    .ok_or_else(|| format!("Invalid --slow \"{raw}\"; expected <method>=<ms>."))?;
                options.slow.push((method, ms));
            }
            flag if flag.starts_with('-') && flag.len() > 1 => {
                return Err(format!("Unknown option: {flag}"));
            }
            file => options.files.push(PathBuf::from(file)),
        }
    }
    Ok(Some(options))
}

fn load(path: &Path) -> Result<(PathBuf, Editor), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // The file is read in the app's own format (Markdown plus an optional metadata record).
    let mut editor = Editor::decode(&text);
    editor.select(0..0);
    Ok((absolute, editor))
}

fn open(workspace: &Mutex<Workspace>, path: Option<&Path>, read: bool) -> Result<String, String> {
    let (path, editor) = match path {
        Some(path) => {
            let (absolute, editor) = load(path)?;
            (Some(absolute), editor)
        }
        None => (None, Editor::new(String::new())),
    };
    let mut workspace = workspace
        .lock()
        .map_err(|_| "workspace lock poisoned".to_string())?;
    let id = workspace.open(path, editor);
    if let Some(window) = workspace.window_mut(&id) {
        window.ui.read = read;
    }
    Ok(id)
}

fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1).collect()) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };

    let workspace = Arc::new(Mutex::new(Workspace::new(Box::new(
        SystemEntropy::default(),
    ))));
    if options.files.is_empty() {
        let _ = open(&workspace, None, options.read);
    }
    for file in &options.files {
        if let Err(message) = open(&workspace, Some(file), options.read) {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    }

    let server = match Server::start(&options.socket) {
        Ok(server) => server,
        Err(err) => {
            eprintln!(
                "[control] failed to start at {}: {err}",
                options.socket.display()
            );
            return ExitCode::from(1);
        }
    };
    let quit = server.quit_handle();

    let inner = control::handler(Arc::clone(&workspace));
    let slow = options.slow.clone();
    let handler: Handler = Arc::new(move |method, params| {
        if let Some((_, ms)) = slow.iter().find(|(m, _)| m == method) {
            #[expect(
                clippy::disallowed_methods,
                reason = "thoughtbox-host CLI harness simulates --slow latency on client worker thread"
            )]
            thread::sleep(Duration::from_millis(*ms));
        }
        inner(method, params)
    });

    if let Some(secs) = options.timeout {
        let quit = quit.clone();
        thread::spawn(move || {
            #[expect(
                clippy::disallowed_methods,
                reason = "thoughtbox-host CLI harness --timeout watchdog thread waits before quitting"
            )]
            thread::sleep(Duration::from_secs_f64(secs));
            quit.quit();
        });
    }

    {
        let quit = quit.clone();
        let workspace = Arc::clone(&workspace);
        let read = options.read;
        thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                let (command, arg) = line
                    .split_once(' ')
                    .map_or((line, ""), |(c, a)| (c, a.trim()));
                match command {
                    "" => {}
                    "quit" => {
                        quit.quit();
                        say("quitting");
                    }
                    "new" => match open(&workspace, None, read) {
                        Ok(id) => say(&format!("opened {id}")),
                        Err(message) => say(&format!("error {message}")),
                    },
                    "open" => match open(&workspace, Some(Path::new(arg)), read) {
                        Ok(id) => say(&format!("opened {id}")),
                        Err(message) => say(&format!("error {message}")),
                    },
                    "front" | "close" => {
                        let done = workspace.lock().is_ok_and(|mut ws| {
                            if command == "front" {
                                ws.bring_to_front(arg)
                            } else {
                                ws.close(arg)
                            }
                        });
                        let verb = if command == "front" {
                            "front"
                        } else {
                            "closed"
                        };
                        say(&if done {
                            format!("{verb} {arg}")
                        } else {
                            format!("error unknown window {arg}")
                        });
                    }
                    other => say(&format!("error unknown command {other}")),
                }
            }
        });
    }

    say(&format!("ready {}", server.socket_path().display()));
    server.run(handler);
    say("stopped");
    ExitCode::SUCCESS
}
