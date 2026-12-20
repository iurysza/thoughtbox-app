//! Sharing a piece: compose links for X (Twitter), Threads and LinkedIn, and export
//! to an Obsidian vault.
//!
//! Pure string/file helpers only; opening links and the clipboard stay in the shell.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

// ---------------------------------------------------------------------------------------
// Compose links (`share.ts`)

/// What a link to a non-X compose window (Threads, LinkedIn) is trusted with. Servers
/// refuse a request much past 14,000 bytes, and browser headers and cookies count too.
pub const MOST_CHARACTERS: usize = 4000;
pub const MOST_LINK: usize = 8000;
pub const COPIED_TO_CLIPBOARD_NOTICE: &str = "Copied to clipboard. Press ⌘V to paste.";
/// Subtle right-aligned hint on the Twitter Share row when the piece uses the clipboard handoff.
pub const X_COPY_HANDOFF_HINT: &str = "Copy & open X \u{b7} \u{2318}V";

#[path = "share_x.rs"]
mod x;

pub use x::{X_POST_LIMIT, x_weighted_len};

/// Maximum safe encoded URL length for `https://x.com/intent/post?text=...`.
/// X's edge enforces an ~18 KB total request header limit across `:path`, cookies, Chrome
/// headers, and same-origin `Referer` headers sent on subsequent `x.com/i/api/graphql/...`
/// calls (whose own `:path` can be 3-4 KB), plus redirect chains double-encode `%` to `%25`.
/// Real Chromium verification with 4-10 KB logged-in cookies hits HTTP 431 / "Something went
/// wrong" / "This page is down" at 9,000 B on navigation and 3,500-5,500 B on GraphQL+Referer;
/// 2,000 bytes keeps short/medium posts (~1,400 English chars) prefilled reliably while
/// longer drafts (up to 25,000 chars) hand off cleanly via clipboard + `x.com/compose/post`.
pub const X_INTENT_MAX_URL_BYTES: usize = 2_000;

/// Formats a count with en-US thousands separators (`1420` -> `"1,420"`).
pub fn format_grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Where a piece can be posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharePlatform {
    Twitter,
    Threads,
    LinkedIn,
}

impl SharePlatform {
    pub const ALL: [SharePlatform; 3] = [
        SharePlatform::Twitter,
        SharePlatform::Threads,
        SharePlatform::LinkedIn,
    ];

    pub fn id(self) -> &'static str {
        match self {
            SharePlatform::Twitter => "twitter",
            SharePlatform::Threads => "threads",
            SharePlatform::LinkedIn => "linkedin",
        }
    }

    /// The command that posts there.
    pub fn command(self) -> &'static str {
        match self {
            SharePlatform::Twitter => "post",
            SharePlatform::Threads => "post.threads",
            SharePlatform::LinkedIn => "post.linkedin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SharePlatform::Twitter => "Twitter",
            SharePlatform::Threads => "Threads",
            SharePlatform::LinkedIn => "LinkedIn",
        }
    }

    pub fn compose(self) -> &'static str {
        match self {
            SharePlatform::Twitter => "https://x.com/intent/post",
            SharePlatform::Threads => "https://www.threads.net/intent/post",
            SharePlatform::LinkedIn => "https://www.linkedin.com/feed/?shareActive=true",
        }
    }

    /// The compose page opened after copying the post to the clipboard when the encoded
    /// text exceeds safe URL length limits.
    pub fn compose_fallback(self) -> &'static str {
        match self {
            SharePlatform::Twitter => "https://x.com/compose/post",
            SharePlatform::Threads | SharePlatform::LinkedIn => self.compose(),
        }
    }

    /// What joins the compose address and `text=`.
    pub fn separator(self) -> char {
        match self {
            SharePlatform::LinkedIn => '&',
            _ => '?',
        }
    }

    pub fn parse(id: &str) -> Option<SharePlatform> {
        SharePlatform::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(id) || p.command().eq_ignore_ascii_case(id))
    }
}

/// A compose link, and whether the text is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareUrl {
    pub url: String,
    pub fits: bool,
}

/// The compose link for `text`, or the bare compose page when the text is too long for a URL.
pub fn build_share_url(platform: SharePlatform, text: &str) -> ShareUrl {
    let filled = format!(
        "{}{}text={}",
        platform.compose(),
        platform.separator(),
        encode_uri_component(text)
    );
    let fits = match platform {
        SharePlatform::Twitter => {
            x_weighted_len(text) <= X_POST_LIMIT && filled.len() <= X_INTENT_MAX_URL_BYTES
        }
        SharePlatform::Threads | SharePlatform::LinkedIn => {
            text.chars().count() <= MOST_CHARACTERS && filled.len() <= MOST_LINK
        }
    };
    ShareUrl {
        url: if fits {
            filled
        } else {
            platform.compose_fallback().to_string()
        },
        fits,
    }
}

/// What posting asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareAction {
    /// Open the link; the text is in it.
    Open { url: String },
    /// Put the text on the clipboard, open the bare compose page and say so
    /// when the text exceeds safe URL length limits.
    CopyThenOpen {
        text: String,
        url: String,
        notice: &'static str,
    },
    /// Refuse to open or touch the clipboard when the post exceeds X's character limit.
    TooLong { notice: String },
}

/// Returns `true` when sharing `text` to X will use the clipboard handoff flow
/// (`CopyThenOpen`: encoded intent URL exceeds [`X_INTENT_MAX_URL_BYTES`], while staying
/// within [`X_POST_LIMIT`]).
pub fn x_uses_clipboard_handoff(text: &str) -> bool {
    if text.trim().is_empty() || x_weighted_len(text) > X_POST_LIMIT {
        return false;
    }
    let prefix_len = SharePlatform::Twitter.compose().len() + 1 + "text=".len();
    prefix_len + encoded_uri_component_len(text) > X_INTENT_MAX_URL_BYTES
}

/// Decides how to post `text` to `platform`.
///
/// Checked only when the user invokes Share. For X, posts up to [`X_POST_LIMIT`] (25,000)
/// weighted characters open a prefilled intent link when the encoded URL fits safely, or
/// copy the text to the clipboard and open X's compose page when the URL would be too long.
/// Posts exceeding [`X_POST_LIMIT`] return [`ShareAction::TooLong`] without opening a browser
/// or mutating the clipboard.
pub fn post_action(platform: SharePlatform, text: &str) -> ShareAction {
    if platform == SharePlatform::Twitter {
        let weighted = x_weighted_len(text);
        if weighted > X_POST_LIMIT {
            return ShareAction::TooLong {
                notice: format!(
                    "Too long to share on X ({} / {} chars)",
                    format_grouped(weighted),
                    format_grouped(X_POST_LIMIT),
                ),
            };
        }
    }
    let ShareUrl { url, fits } = build_share_url(platform, text);
    if fits {
        ShareAction::Open { url }
    } else {
        ShareAction::CopyThenOpen {
            text: text.to_string(),
            url,
            notice: COPIED_TO_CLIPBOARD_NOTICE,
        }
    }
}

/// A row of the share menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareMenuItem {
    Platform(SharePlatform),
    Obsidian,
    Export,
}

impl ShareMenuItem {
    pub fn id(self) -> &'static str {
        match self {
            ShareMenuItem::Platform(p) => p.id(),
            ShareMenuItem::Obsidian => "obsidian",
            ShareMenuItem::Export => "export",
        }
    }
}

/// The menu's rows: Twitter always, Threads, LinkedIn and Obsidian when turned on in
/// Settings, then Export.
pub fn menu_items(threads: bool, linkedin: bool, obsidian: bool) -> Vec<ShareMenuItem> {
    let mut items: Vec<ShareMenuItem> = SharePlatform::ALL
        .into_iter()
        .filter(|p| match p {
            SharePlatform::Threads => threads,
            SharePlatform::LinkedIn => linkedin,
            SharePlatform::Twitter => true,
        })
        .map(ShareMenuItem::Platform)
        .collect();
    if obsidian {
        items.push(ShareMenuItem::Obsidian);
    }
    items.push(ShareMenuItem::Export);
    items
}

/// JavaScript's `encodeURIComponent`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` is
/// percent-encoded as UTF-8.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn encoded_uri_component_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                1
            } else {
                3
            }
        })
        .sum()
}

// ---------------------------------------------------------------------------------------
// Obsidian notes (`obsidian.ts`)

pub const MAX_OBSIDIAN_TAGS: usize = 3;
pub const DEFAULT_SUBFOLDER: &str = "thoughtbox";

/// A calendar date in the person's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl LocalDate {
    pub fn new(year: i32, month: u32, day: u32) -> LocalDate {
        LocalDate { year, month, day }
    }

    /// `2026-12-13`.
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Today where this Mac is (UTC where the local zone cannot be read).
    pub fn today() -> LocalDate {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        LocalDate::from_unix(now + local_offset_seconds(now))
    }

    /// The civil date of a count of seconds since 1970 (Howard Hinnant's algorithm).
    pub fn from_unix(seconds: i64) -> LocalDate {
        let days = seconds.div_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        LocalDate { year, month, day }
    }
}

#[cfg(unix)]
fn local_offset_seconds(now: i64) -> i64 {
    use std::ffi::{c_char, c_int, c_long};

    #[repr(C)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *const c_char,
    }

    unsafe extern "C" {
        fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
    }

    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    // SAFETY: both pointers are valid for the call; `time_t` is 64-bit on 64-bit unix.
    let filled = unsafe { localtime_r(&now, &mut tm) };
    if filled.is_null() {
        0
    } else {
        // `c_long` is `i64` here, but not on every target.
        #[allow(clippy::useless_conversion)]
        i64::from(tm.tm_gmtoff)
    }
}

#[cfg(not(unix))]
fn local_offset_seconds(_now: i64) -> i64 {
    0
}

/// Whether the markdown opens with a `---` frontmatter block.
pub fn has_frontmatter(markdown: &str) -> bool {
    let Some(rest) = markdown
        .strip_prefix("---\n")
        .or_else(|| markdown.strip_prefix("---\r\n"))
    else {
        return false;
    };
    rest.match_indices("\n---").any(|(at, _)| {
        let after = &rest[at + 4..];
        after.is_empty() || after.starts_with('\n') || after.starts_with("\r\n")
    })
}

fn yaml_quoted(value: &str) -> String {
    let joined: String = value
        .split(['\r', '\n'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let clean = match joined.trim() {
        "" => "Untitled",
        clean => clean,
    };
    format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Tags as Obsidian takes them: lower case, no `#`, spaces and underscores as hyphens,
/// only letters, digits, `-` and `/`, no repeats, at most `max`.
pub fn sanitize_obsidian_tags<S: AsRef<str>>(raw: &[S], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        let lowered = item.as_ref().trim().trim_start_matches('#').to_lowercase();
        let mut cleaned = String::new();
        let mut in_space = false;
        for c in lowered.chars() {
            if c.is_whitespace() || c == '_' {
                if !in_space {
                    cleaned.push('-');
                }
                in_space = true;
                continue;
            }
            in_space = false;
            if c.is_alphabetic() || c.is_numeric() || c == '-' || c == '/' {
                cleaned.push(c);
            }
        }
        let mut collapsed = String::new();
        for c in cleaned.chars() {
            if !(c == '-' && collapsed.ends_with('-')) {
                collapsed.push(c);
            }
        }
        let tag = collapsed.trim_matches(['-', '/']).to_string();
        if tag.is_empty() || out.contains(&tag) {
            continue;
        }
        out.push(tag);
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Tags from a model's answer: a JSON object with `tags`, a JSON array, or one per line
/// or comma, with list markers and code fences taken off.
pub fn parse_obsidian_tags(raw_text: &str, max: usize) -> Vec<String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut unwrapped = trimmed;
    if let Some(fenced) = unwrapped.strip_prefix("```") {
        unwrapped = match fenced.get(..4) {
            Some(word) if word.eq_ignore_ascii_case("json") => &fenced[4..],
            _ => fenced,
        }
        .trim_start();
    }
    if let Some(inner) = unwrapped.strip_suffix("```") {
        unwrapped = inner.trim_end();
    }
    let unwrapped = unwrapped.trim();
    let strings = |items: &Vec<Value>| -> Vec<String> {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    match serde_json::from_str::<Value>(unwrapped) {
        Ok(Value::Object(object)) => {
            if let Some(Value::Array(tags)) = object.get("tags") {
                return sanitize_obsidian_tags(&strings(tags), max);
            }
        }
        Ok(Value::Array(items)) => return sanitize_obsidian_tags(&strings(&items), max),
        _ => {}
    }
    let lines: Vec<String> = unwrapped
        .split(['\r', '\n', ','])
        .map(strip_list_marker)
        .filter(|l| !l.is_empty())
        .collect();
    sanitize_obsidian_tags(&lines, max)
}

fn strip_list_marker(part: &str) -> String {
    let part = part.trim_start();
    let rest = if let Some(rest) = part.strip_prefix(['-', '*', '+']) {
        rest
    } else {
        let digits = part.chars().take_while(char::is_ascii_digit).count();
        match part[digits..].strip_prefix(['.', ')']) {
            Some(rest) if digits > 0 => rest,
            _ => part,
        }
    };
    rest.trim().to_string()
}

/// The note as it goes into the vault: frontmatter with the title, the date and the tags,
/// then the markdown. Markdown that has frontmatter already is left as it is.
pub fn format_obsidian_note<S: AsRef<str>>(
    markdown: &str,
    title: &str,
    date: LocalDate,
    tags: &[S],
) -> String {
    if has_frontmatter(markdown) {
        return markdown.to_string();
    }
    let tags = sanitize_obsidian_tags(tags, MAX_OBSIDIAN_TAGS);
    let mut lines = vec![
        "---".to_string(),
        format!("title: {}", yaml_quoted(title)),
        format!("created: {}", date.iso()),
    ];
    if tags.is_empty() {
        lines.push("tags: []".to_string());
    } else {
        lines.push("tags:".to_string());
        lines.extend(tags.iter().map(|t| format!("  - {t}")));
    }
    lines.push("---".to_string());
    let frontmatter = lines.join("\n");
    if markdown.is_empty() {
        format!("{frontmatter}\n")
    } else {
        format!("{frontmatter}\n\n{markdown}")
    }
}

/// Turns links to other notes (`[text](Other note.md)`, relative, no scheme) into
/// Obsidian wikilinks: `[[Other note|text]]`, or `[[Other note]]` when the text is the
/// name. Web links, images and anything inside code are left alone.
pub fn wikilinks(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut in_fence = false;
    for line in markdown.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
        } else {
            out.push_str(&wikilinks_in_line(line));
        }
    }
    out
}

fn wikilinks_in_line(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    let mut in_code = false;
    while let Some(at) = rest.find(['[', '`']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        if let Some(after) = from.strip_prefix('`') {
            in_code = !in_code;
            out.push('`');
            rest = after;
            continue;
        }
        let image = before.ends_with('!');
        if !in_code
            && !image
            && let Some((text, target, used)) = markdown_link(from)
            && let Some(name) = note_name(target)
        {
            if name == text || text.is_empty() {
                out.push_str(&format!("[[{name}]]"));
            } else {
                out.push_str(&format!("[[{name}|{text}]]"));
            }
            rest = &from[used..];
            continue;
        }
        out.push('[');
        rest = &from[1..];
    }
    out.push_str(rest);
    out
}

/// `[text](target)` at the start of `from`: the text, the target and the bytes used.
fn markdown_link(from: &str) -> Option<(&str, &str, usize)> {
    let close = from.find("](")?;
    let text = &from[1..close];
    if text.contains(['[', ']', '\n']) {
        return None;
    }
    let after = &from[close + 2..];
    let end = after.find(')')?;
    let target = &after[..end];
    if target.contains('\n') {
        return None;
    }
    Some((text, target, close + 2 + end + 1))
}

/// The note a link target names, if it is a relative link to a `.md` file.
fn note_name(target: &str) -> Option<String> {
    let target = target.trim().trim_start_matches('<').trim_end_matches('>');
    if target.is_empty()
        || target.contains("://")
        || target.starts_with('#')
        || target.starts_with('/')
    {
        return None;
    }
    if let Some((scheme, _)) = target.split_once(':')
        && !scheme.contains('/')
    {
        return None; // mailto:, obsidian:, …
    }
    let (path, heading) = match target.split_once('#') {
        Some((path, heading)) => (path, Some(heading)),
        None => (target, None),
    };
    let decoded = percent_decode(path);
    let stem = decoded.strip_suffix(".md")?;
    let name = stem.trim_start_matches("./");
    if name.is_empty() {
        return None;
    }
    Some(match heading {
        Some(h) => format!("{name}#{}", percent_decode(h)),
        None => name.to_string(),
    })
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------------------
// Vaults and export (`ObsidianCLI.swift`)

/// A vault the Obsidian CLI knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsidianVault {
    pub name: String,
    pub path: PathBuf,
}

/// Reads `obsidian vaults verbose`: one `name<TAB>/absolute/path` per line. Sorted by
/// name, without repeated paths.
pub fn parse_vaults_output(output: &str) -> Vec<ObsidianVault> {
    let mut vaults: Vec<ObsidianVault> = Vec::new();
    for line in output.lines().map(str::trim) {
        let Some((name, path)) = line.split_once('\t') else {
            continue;
        };
        let (name, path) = (name.trim(), path.trim());
        if name.is_empty() || !path.starts_with('/') {
            continue;
        }
        let path = standardize(Path::new(path));
        if !vaults.iter().any(|v| v.path == path) {
            vaults.push(ObsidianVault {
                name: name.to_string(),
                path,
            });
        }
    }
    vaults.sort_by_key(|v| v.name.to_lowercase());
    vaults
}

/// The vault holding `folder` (the deepest one, when vaults nest).
pub fn matching_vault<'a>(folder: &Path, vaults: &'a [ObsidianVault]) -> Option<&'a ObsidianVault> {
    let folder = standardize(folder);
    vaults
        .iter()
        .filter(|v| folder.starts_with(&v.path))
        .max_by_key(|v| v.path.as_os_str().len())
}

/// Where in its vault `folder` is, as a subfolder; empty for the vault itself or a
/// folder outside it.
pub fn relative_subfolder(folder: &Path, vault: &ObsidianVault) -> String {
    let folder = standardize(folder);
    folder
        .strip_prefix(&vault.path)
        .map(|rest| sanitize_subfolder(&rest.to_string_lossy()))
        .unwrap_or_default()
}

/// A subfolder as typed in Settings, made safe: `/` separated, no empty, `.` or `..`
/// parts, backslashes taken as slashes.
pub fn sanitize_subfolder(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// The folder notes go to in a vault.
pub fn export_path(vault: &Path, subfolder: &str) -> PathBuf {
    let mut path = standardize(vault);
    let clean = sanitize_subfolder(subfolder);
    for part in clean.split('/').filter(|p| !p.is_empty()) {
        path.push(part);
    }
    path
}

/// The note's file name without `.md`: the requested name, else the fallback, with
/// `/`, `:` and `\` as spaces, no leading dots and no `.md` of its own.
pub fn safe_export_base_name(requested: Option<&str>, fallback: &str) -> String {
    fn clean(value: &str) -> String {
        let stripped = value.replace(['/', ':', '\\'], " ");
        let mut trimmed = stripped.trim().trim_start_matches('.').trim().to_string();
        if trimmed.to_lowercase().ends_with(".md") {
            trimmed.truncate(trimmed.len() - 3);
            trimmed = trimmed.trim().to_string();
        }
        trimmed
    }
    if let Some(candidate) = requested.map(clean).filter(|c| !c.is_empty()) {
        return candidate;
    }
    match clean(fallback) {
        fb if fb.is_empty() => "Untitled".to_string(),
        fb => fb,
    }
}

/// Writes `text` as `<folder>/<name>.md`, creating the folder, replacing a note of that
/// name atomically. Returns the file written.
pub fn export_note(
    folder: &Path,
    requested: Option<&str>,
    fallback: &str,
    text: &str,
) -> io::Result<PathBuf> {
    let folder = standardize(folder);
    fs::create_dir_all(&folder)?;
    let file = folder.join(format!("{}.md", safe_export_base_name(requested, fallback)));
    let temp = folder.join(format!(
        ".{}.{}.tmp",
        file.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let written = (|| {
        let mut out = fs::File::create(&temp)?;
        out.write_all(text.as_bytes())?;
        out.sync_all()?;
        fs::rename(&temp, &file)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written.map(|()| file)
}

/// `obsidian://open?vault=<name>&file=<path in vault>`, opening a note by vault name.
/// The `.md` may be left off the file.
pub fn obsidian_open_uri(vault: &str, file: &str) -> String {
    format!(
        "obsidian://open?vault={}&file={}",
        encode_uri_component(vault),
        encode_uri_component(file)
    )
}

/// `obsidian://open?path=<absolute path>`, opening a note in whichever vault holds it.
pub fn obsidian_path_uri(path: &Path) -> String {
    format!(
        "obsidian://open?path={}",
        encode_uri_component(&path.to_string_lossy())
    )
}

/// The link that opens an exported note: by vault name when it is inside a known vault,
/// else by path.
pub fn obsidian_uri_for(file: &Path, vaults: &[ObsidianVault]) -> String {
    let file = standardize(file);
    match matching_vault(&file, vaults) {
        Some(vault) => {
            let inside = file.strip_prefix(&vault.path).unwrap_or(&file);
            obsidian_open_uri(&vault.name, &inside.to_string_lossy())
        }
        None => obsidian_path_uri(&file),
    }
}

/// `.` and `..` resolved without touching the disk.
fn standardize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod share_tests;
