//! Sharing a piece: compose links for X (Twitter), Threads and LinkedIn, a thread
//! splitter for posts that are too long for one, and export to an Obsidian vault.
//!
//! Ported from the original Write On (`web/src/features/share.ts`, `web/src/doc/obsidian.ts`,
//! `Sources/WriteOn/ObsidianCLI.swift`, and the export parts of `AppSettings.swift` and
//! `DocumentWindowController.swift`).
//!
//! - A compose link carries the text when it fits (4,000 characters, 8,000 bytes of link).
//!   Otherwise the bare compose page opens and the text goes to the clipboard.
//! - An exported note gets YAML frontmatter (title, created date, up to three tags) unless
//!   it already has some. [`wikilinks`] can turn links to other notes into `[[wikilinks]]`.
//! - [`obsidian_open_uri`] and [`obsidian_path_uri`] build `obsidian://` links that open
//!   the exported note in Obsidian.
//!
//! The module only builds strings and writes the exported file; opening links and the
//! clipboard are the caller's.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

// ---------------------------------------------------------------------------------------
// Compose links (`share.ts`)

/// What a link to a compose window is trusted with. Servers refuse a request much past
/// 14,000 bytes, and the browser's own headers and cookies count toward that.
pub const MOST_CHARACTERS: usize = 4000;
pub const MOST_LINK: usize = 8000;
pub const TOO_LONG: &str = "Too long to fill in: it is on the clipboard, ready to paste.";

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

    /// What joins the compose address and `text=`.
    pub fn separator(self) -> char {
        match self {
            SharePlatform::LinkedIn => '&',
            _ => '?',
        }
    }

    /// The most characters one post may hold there, for [`split_thread`].
    pub fn post_limit(self) -> usize {
        match self {
            SharePlatform::Twitter => 280,
            SharePlatform::Threads => 500,
            SharePlatform::LinkedIn => 3000,
        }
    }

    pub fn parse(id: &str) -> Option<SharePlatform> {
        SharePlatform::ALL
            .into_iter()
            .find(|p| p.id() == id || p.command() == id)
    }
}

/// A compose link, and whether the text is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareUrl {
    pub url: String,
    pub fits: bool,
}

/// The compose link for `text`, or the bare compose page when the text is too long.
pub fn build_share_url(platform: SharePlatform, text: &str) -> ShareUrl {
    let filled = format!(
        "{}{}text={}",
        platform.compose(),
        platform.separator(),
        encode_uri_component(text)
    );
    let fits = text.chars().count() <= MOST_CHARACTERS && filled.len() <= MOST_LINK;
    ShareUrl {
        url: if fits {
            filled
        } else {
            platform.compose().to_string()
        },
        fits,
    }
}

/// What posting asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareAction {
    /// Open the link; the text is in it.
    Open { url: String },
    /// Put the text on the clipboard, open the bare compose page and say so.
    CopyThenOpen {
        text: String,
        url: String,
        notice: &'static str,
    },
}

/// The original's `postTo`.
pub fn post_action(platform: SharePlatform, text: &str) -> ShareAction {
    let ShareUrl { url, fits } = build_share_url(platform, text);
    if fits {
        ShareAction::Open { url }
    } else {
        ShareAction::CopyThenOpen {
            text: text.to_string(),
            url,
            notice: TOO_LONG,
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

// ---------------------------------------------------------------------------------------
// Threads

/// Splits `text` into posts of at most `limit` characters, breaking at paragraphs, then
/// lines, sentences, words, and only as a last resort inside a word. With `numbered`,
/// each post of a thread ends in ` 1/3` and the mark counts toward the limit. Text that
/// fits in one post comes back whole and unnumbered.
pub fn split_thread(text: &str, limit: usize, numbered: bool) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() || limit == 0 {
        return Vec::new();
    }
    if chars(text) <= limit {
        return vec![text.to_string()];
    }
    if !numbered {
        return pack(text, limit);
    }
    let mut digits = 1;
    loop {
        let room = limit.saturating_sub(2 * digits + 2).max(1);
        let posts = pack(text, room);
        let width = posts.len().to_string().len();
        if width <= digits {
            let n = posts.len();
            return posts
                .into_iter()
                .enumerate()
                .map(|(i, post)| format!("{post} {}/{n}", i + 1))
                .collect();
        }
        digits = width;
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Separators between the pieces of each level: paragraphs, lines, sentences, words,
/// characters.
const LEVELS: [&str; 5] = ["\n\n", "\n", " ", " ", ""];

fn pack(text: &str, max: usize) -> Vec<String> {
    let mut posts = Vec::new();
    let mut current = String::new();
    add(text, 0, "", max, &mut posts, &mut current);
    if !current.is_empty() {
        posts.push(current);
    }
    posts
}

fn add(
    piece: &str,
    level: usize,
    lead: &str,
    max: usize,
    posts: &mut Vec<String>,
    current: &mut String,
) {
    for (i, part) in pieces(piece, level, max).into_iter().enumerate() {
        let sep = if i == 0 { lead } else { LEVELS[level] };
        let joined = if current.is_empty() {
            chars(&part)
        } else {
            chars(current) + chars(sep) + chars(&part)
        };
        if joined <= max {
            if !current.is_empty() {
                current.push_str(sep);
            }
            current.push_str(&part);
        } else if chars(&part) <= max {
            posts.push(std::mem::take(current));
            *current = part;
        } else {
            add(&part, level + 1, sep, max, posts, current);
        }
    }
}

fn pieces(text: &str, level: usize, max: usize) -> Vec<String> {
    match level {
        0 => paragraphs(text),
        1 => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        2 => sentences(text),
        3 => text.split_whitespace().map(str::to_string).collect(),
        _ => {
            let all: Vec<char> = text.chars().collect();
            all.chunks(max.max(1)).map(|c| c.iter().collect()).collect()
        }
    }
}

fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                out.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line.trim_end());
        }
    }
    if !current.is_empty() {
        out.push(current.join("\n"));
    }
    out
}

/// Sentences end at `.`, `!`, `?` or `…` (and any closing quotes or brackets) before a
/// space.
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if !matches!(c, '.' | '!' | '?' | '\u{2026}') {
            continue;
        }
        let mut end = i + c.len_utf8();
        while let Some(&(j, close)) = iter.peek() {
            if matches!(
                close,
                '"' | '\'' | ')' | ']' | '\u{201D}' | '\u{2019}' | '.' | '!' | '?'
            ) {
                end = j + close.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        if iter.peek().is_some_and(|(_, next)| next.is_whitespace()) {
            let sentence = text[start..end].trim();
            if !sentence.is_empty() {
                out.push(sentence.to_string());
            }
            start = end;
        }
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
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
mod tests {
    use super::*;

    /// Decodes a query value as a browser's `URLSearchParams` would (no `+` here).
    fn query_value(url: &str, name: &str) -> Option<String> {
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == name).then(|| percent_decode(v))
        })
    }

    #[test]
    fn builds_encoded_compose_urls() {
        let sample = "Hello & welcome: 100% \u{201C}real\u{201D} #rust\nline two \u{1F600}";
        let tw = build_share_url(SharePlatform::Twitter, sample);
        assert!(tw.fits);
        assert!(tw.url.starts_with("https://x.com/intent/post?text="));
        assert_eq!(query_value(&tw.url, "text").as_deref(), Some(sample));
        let th = build_share_url(SharePlatform::Threads, sample);
        assert!(
            th.url
                .starts_with("https://www.threads.net/intent/post?text=")
        );
        assert_eq!(query_value(&th.url, "text").as_deref(), Some(sample));
        let li = build_share_url(SharePlatform::LinkedIn, sample);
        assert!(
            li.url
                .starts_with("https://www.linkedin.com/feed/?shareActive=true&text=")
        );
        assert_eq!(query_value(&li.url, "shareActive").as_deref(), Some("true"));
        assert_eq!(query_value(&li.url, "text").as_deref(), Some(sample));
    }

    #[test]
    fn falls_back_to_the_bare_compose_page_when_too_long() {
        for platform in SharePlatform::ALL {
            let over_chars = "a".repeat(MOST_CHARACTERS + 1);
            assert_eq!(
                build_share_url(platform, &over_chars),
                ShareUrl {
                    url: platform.compose().into(),
                    fits: false
                }
            );
            // 2,000 characters that each take nine bytes of link.
            let over_link = "\u{00E9}\u{00E9}".repeat(700);
            assert!(over_link.chars().count() <= MOST_CHARACTERS);
            assert!(!build_share_url(platform, &over_link).fits);
            let exactly = "a".repeat(MOST_CHARACTERS);
            assert!(build_share_url(platform, &exactly).fits);
        }
        assert_eq!(
            post_action(SharePlatform::Twitter, &"b".repeat(5000)),
            ShareAction::CopyThenOpen {
                text: "b".repeat(5000),
                url: "https://x.com/intent/post".into(),
                notice: TOO_LONG,
            }
        );
        assert_eq!(
            post_action(SharePlatform::Threads, "hi"),
            ShareAction::Open {
                url: "https://www.threads.net/intent/post?text=hi".into()
            }
        );
    }

    #[test]
    fn encodes_like_javascript() {
        assert_eq!(encode_uri_component("A-z_0.9!~*'()"), "A-z_0.9!~*'()");
        assert_eq!(
            encode_uri_component("a b&c=d/e?f#g+h"),
            "a%20b%26c%3Dd%2Fe%3Ff%23g%2Bh"
        );
        assert_eq!(
            encode_uri_component("\u{E9}\u{1F600}"),
            "%C3%A9%F0%9F%98%80"
        );
        assert_eq!(encode_uri_component("\n"), "%0A");
    }

    #[test]
    fn platforms_and_menu_rows() {
        for p in SharePlatform::ALL {
            assert_eq!(SharePlatform::parse(p.id()), Some(p));
            assert_eq!(SharePlatform::parse(p.command()), Some(p));
        }
        assert_eq!(SharePlatform::Twitter.label(), "Twitter");
        assert_eq!(SharePlatform::LinkedIn.separator(), '&');
        assert_eq!(SharePlatform::parse("mastodon"), None);
        let ids = |items: Vec<ShareMenuItem>| {
            items.into_iter().map(ShareMenuItem::id).collect::<Vec<_>>()
        };
        assert_eq!(ids(menu_items(false, false, false)), ["twitter", "export"]);
        assert_eq!(
            ids(menu_items(true, true, true)),
            ["twitter", "threads", "linkedin", "obsidian", "export"]
        );
        assert_eq!(
            ids(menu_items(false, true, false)),
            ["twitter", "linkedin", "export"]
        );
    }

    #[test]
    fn short_text_is_one_post() {
        assert_eq!(split_thread("  Just this.  ", 280, true), ["Just this."]);
        assert!(split_thread("   ", 280, true).is_empty());
        assert!(split_thread("x", 0, false).is_empty());
    }

    #[test]
    fn threads_break_at_paragraphs_then_sentences_then_words() {
        let text = "First paragraph is short.\n\nSecond one has two sentences. Here is the other one!\n\nThird.";
        let posts = split_thread(text, 40, false);
        assert_eq!(
            posts,
            [
                "First paragraph is short.",
                "Second one has two sentences.",
                "Here is the other one!\n\nThird."
            ]
        );
        let words = split_thread(
            "one two three four five six seven eight nine ten",
            15,
            false,
        );
        assert_eq!(
            words,
            ["one two three", "four five six", "seven eight", "nine ten"]
        );
        assert!(words.iter().all(|p| p.chars().count() <= 15));
        let long_word = split_thread("aaaaaaaaaaaaaaaaaaaaaaaaa b", 10, false);
        assert_eq!(long_word, ["aaaaaaaaaa", "aaaaaaaaaa", "aaaaa b"]);
    }

    #[test]
    fn numbered_threads_fit_with_their_marks() {
        let text = "word ".repeat(200);
        for limit in [30, 60, 280] {
            let posts = split_thread(&text, limit, true);
            let n = posts.len();
            assert!(n > 1);
            for (i, post) in posts.iter().enumerate() {
                assert!(post.chars().count() <= limit, "{post:?} over {limit}");
                assert!(post.ends_with(&format!(" {}/{n}", i + 1)), "{post:?}");
            }
            let joined: Vec<&str> = posts
                .iter()
                .flat_map(|p| p.rsplit_once(' ').unwrap().0.split_whitespace())
                .collect();
            assert_eq!(joined.len(), 200, "no words lost or added at {limit}");
        }
        // Ten or more posts widen the mark.
        let posts = split_thread(&"ab ".repeat(40), 12, true);
        assert!(posts.len() >= 10);
        assert!(posts.iter().all(|p| p.chars().count() <= 12), "{posts:?}");
        assert!(posts[0].ends_with(&format!(" 1/{}", posts.len())));
    }

    #[test]
    fn sentences_keep_their_closing_marks() {
        assert_eq!(
            sentences("He said \u{201C}stop.\u{201D} Then (quietly.) it ended... Done"),
            [
                "He said \u{201C}stop.\u{201D}",
                "Then (quietly.)",
                "it ended...",
                "Done"
            ]
        );
        assert_eq!(sentences("v1.2 is out"), ["v1.2 is out"]);
        assert_eq!(paragraphs("a\nb\n\n \n\nc  \n"), ["a\nb", "c"]);
    }

    #[test]
    fn frontmatter_is_detected_as_the_original() {
        assert!(has_frontmatter("---\ntitle: x\n---\nbody"));
        assert!(has_frontmatter("---\r\ntitle: x\r\n---\r\n"));
        assert!(has_frontmatter("---\na: 1\n---"));
        assert!(has_frontmatter("---\n\n---\n"));
        assert!(!has_frontmatter("---\n---\n"));
        assert!(!has_frontmatter("# Title\n---\na\n---\n"));
        assert!(!has_frontmatter("---\na: 1\n----\n"));
        assert!(!has_frontmatter("---\nno end"));
    }

    #[test]
    fn tags_are_sanitized() {
        assert_eq!(
            sanitize_obsidian_tags(
                &[
                    "#Rust Lang",
                    "rust_lang",
                    "  ##Café  Ünïcode ",
                    "a--b",
                    "/x/y/",
                    "!!!",
                    "four"
                ],
                3
            ),
            ["rust-lang", "café-ünïcode", "a-b"]
        );
        assert_eq!(sanitize_obsidian_tags(&["/x/y/", "-z-"], 5), ["x/y", "z"]);
        assert!(sanitize_obsidian_tags::<&str>(&[], 3).is_empty());
    }

    #[test]
    fn tags_are_parsed_from_model_answers() {
        assert_eq!(
            parse_obsidian_tags(r#"{"tags":["Writing","AI Tools"]}"#, 3),
            ["writing", "ai-tools"]
        );
        assert_eq!(
            parse_obsidian_tags("```json\n[\"one\", \"two\", 3]\n```", 3),
            ["one", "two"]
        );
        assert_eq!(
            parse_obsidian_tags("```\n- alpha\n* beta\n1. gamma\n2) delta\n```", 3),
            ["alpha", "beta", "gamma"]
        );
        assert_eq!(parse_obsidian_tags("x, y,z", 3), ["x", "y", "z"]);
        assert_eq!(parse_obsidian_tags(r#"{"other":1}"#, 3), ["other1"]);
        assert!(parse_obsidian_tags("   ", 3).is_empty());
    }

    #[test]
    fn notes_get_frontmatter() {
        let date = LocalDate::new(2026, 3, 7);
        assert_eq!(
            format_obsidian_note(
                "Body text.",
                "My \"Big\"\r\nIdea\\",
                date,
                &["Rust", "rust", "Writing", "AI", "Extra"]
            ),
            "---\ntitle: \"My \\\"Big\\\" Idea\\\\\"\ncreated: 2026-03-07\ntags:\n  - rust\n  - writing\n  - ai\n---\n\nBody text."
        );
        assert_eq!(
            format_obsidian_note::<&str>("", "  ", date, &[]),
            "---\ntitle: \"Untitled\"\ncreated: 2026-03-07\ntags: []\n---\n"
        );
        let already = "---\ntitle: kept\n---\nBody";
        assert_eq!(format_obsidian_note(already, "New", date, &["x"]), already);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(LocalDate::from_unix(0).iso(), "1970-01-01");
        assert_eq!(LocalDate::from_unix(951_782_400).iso(), "2000-02-29");
        assert_eq!(LocalDate::from_unix(1_797_033_600).iso(), "2026-12-12");
        assert_eq!(LocalDate::from_unix(-86_400).iso(), "1969-12-31");
        let today = LocalDate::today();
        assert!(
            today.year >= 2024 && (1..=12).contains(&today.month) && (1..=31).contains(&today.day)
        );
    }

    #[test]
    fn links_to_notes_become_wikilinks() {
        let md = "See [Other note](Other%20note.md) and [the plan](plans/Plan.md#Next%20steps).\n\
                  Keep [web](https://example.com/a.md), ![img](pic.md), [mail](mailto:a@b.md) and `[code](x.md)`.\n\
                  [Same](Same.md) [anchor](#top) [abs](/x.md) [dot](./Dot.md)\n\
                  ```\n[fenced](F.md)\n```\n";
        assert_eq!(
            wikilinks(md),
            "See [[Other note]] and [[plans/Plan#Next steps|the plan]].\n\
             Keep [web](https://example.com/a.md), ![img](pic.md), [mail](mailto:a@b.md) and `[code](x.md)`.\n\
             [[Same]] [anchor](#top) [abs](/x.md) [[Dot|dot]]\n\
             ```\n[fenced](F.md)\n```\n"
        );
        assert_eq!(
            wikilinks("no links [here] at all ["),
            "no links [here] at all ["
        );
    }

    #[test]
    fn vaults_are_read_from_the_cli() {
        let out = "Work\t/Users/me/Work\n  \nbroken line\nPersonal\t/Users/me/Notes/../Personal\nDup\t/Users/me/Work/\nrel\tnot/absolute\n";
        let vaults = parse_vaults_output(out);
        assert_eq!(
            vaults,
            [
                ObsidianVault {
                    name: "Personal".into(),
                    path: "/Users/me/Personal".into()
                },
                ObsidianVault {
                    name: "Work".into(),
                    path: "/Users/me/Work".into()
                },
            ]
        );
        let nested = vec![
            ObsidianVault {
                name: "Outer".into(),
                path: "/v".into(),
            },
            ObsidianVault {
                name: "Inner".into(),
                path: "/v/inner".into(),
            },
        ];
        assert_eq!(
            matching_vault(Path::new("/v/inner/notes"), &nested)
                .unwrap()
                .name,
            "Inner"
        );
        assert_eq!(
            matching_vault(Path::new("/v/other"), &nested).unwrap().name,
            "Outer"
        );
        assert!(matching_vault(Path::new("/vault2"), &nested).is_none());
        assert_eq!(relative_subfolder(Path::new("/v/a/./b"), &nested[0]), "a/b");
        assert_eq!(relative_subfolder(Path::new("/v"), &nested[0]), "");
        assert_eq!(relative_subfolder(Path::new("/elsewhere"), &nested[0]), "");
    }

    #[test]
    fn export_paths_and_names_are_safe() {
        assert_eq!(sanitize_subfolder(" a\\ b /./../c// "), "a/b/c");
        assert_eq!(sanitize_subfolder(""), "");
        assert_eq!(
            export_path(Path::new("/v/"), DEFAULT_SUBFOLDER),
            PathBuf::from("/v/thoughtbox")
        );
        assert_eq!(
            export_path(Path::new("/v"), "../../etc"),
            PathBuf::from("/v/etc")
        );
        assert_eq!(export_path(Path::new("/v"), ""), PathBuf::from("/v"));
        assert_eq!(safe_export_base_name(Some("a/b:c\\d"), "x"), "a b c d");
        assert_eq!(safe_export_base_name(Some("..hidden.MD"), "x"), "hidden");
        assert_eq!(
            safe_export_base_name(Some("  "), " Fallback.md "),
            "Fallback"
        );
        assert_eq!(safe_export_base_name(None, "..."), "Untitled");
    }

    #[test]
    fn notes_export_into_the_vault() {
        let root = std::env::temp_dir().join(format!("thoughtbox-share-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let vault = root.join("Vault");
        let folder = export_path(&vault, "thoughtbox/drafts");
        let note = format_obsidian_note("Body", "Idea: one", LocalDate::new(2026, 1, 2), &["x"]);
        let file = export_note(&folder, Some("Idea: one"), "Untitled", &note).unwrap();
        assert_eq!(file, vault.join("thoughtbox/drafts/Idea  one.md"));
        assert_eq!(fs::read_to_string(&file).unwrap(), note);
        let again = export_note(&folder, Some("Idea: one"), "Untitled", "new").unwrap();
        assert_eq!(fs::read_to_string(again).unwrap(), "new");
        assert_eq!(
            fs::read_dir(&folder).unwrap().count(),
            1,
            "no stray temp files"
        );

        let vaults = vec![ObsidianVault {
            name: "My Vault".into(),
            path: vault.clone(),
        }];
        assert_eq!(
            obsidian_uri_for(&file, &vaults),
            "obsidian://open?vault=My%20Vault&file=thoughtbox%2Fdrafts%2FIdea%20%20one.md"
        );
        assert_eq!(
            obsidian_uri_for(Path::new("/elsewhere/n.md"), &vaults),
            "obsidian://open?path=%2Felsewhere%2Fn.md"
        );
        assert_eq!(
            obsidian_open_uri("V", "a b"),
            "obsidian://open?vault=V&file=a%20b"
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
