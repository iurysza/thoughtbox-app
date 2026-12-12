use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use editor::{Editor, VimMode};
use gpui::{prelude::*, *};

mod chrome;
#[path = "control/mod.rs"]
mod control;
mod input;
mod paint;
mod panels;
#[allow(dead_code)]
mod prefs;
#[allow(dead_code)]
mod storage;
#[allow(dead_code)]
mod studio;

use chrome::{ChromeState, VimModeLabel};
use control::review::Status as ReviewStatus;
use control::server::{QuitHandle, Server};
use control::workspace::{SystemEntropy, Workspace};

struct Row {
    start: usize,
    origin: Point<Pixels>,
    height: Pixels,
    line: WrappedLine,
}

struct LaunchOptions {
    smoke: Option<PathBuf>,
    file: Option<PathBuf>,
    socket: Option<PathBuf>,
    size: (f32, f32),
    output_size: Option<(u32, u32)>,
    edit: bool,
    theme: Option<String>,
    font: Option<String>,
    font_size: Option<f32>,
    width: Option<f32>,
    ui_scale: Option<f32>,
    panel: Option<String>,
    vim: Option<String>,
    lab_mode: Option<String>,
    no_caret: bool,
    sample_reviews: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            smoke: None,
            file: None,
            socket: None,
            size: (chrome::REF_WINDOW_WIDTH, chrome::REF_WINDOW_HEIGHT),
            output_size: None,
            edit: false,
            theme: None,
            font: None,
            font_size: None,
            width: None,
            ui_scale: None,
            panel: None,
            vim: None,
            lab_mode: None,
            no_caret: false,
            sample_reviews: false,
        }
    }
}

fn parse_size(raw: &str) -> Option<(f32, f32)> {
    let (w, h) = raw.split_once('x').or_else(|| raw.split_once('X'))?;
    let w = w.parse::<f32>().ok()?;
    let h = h.parse::<f32>().ok()?;
    (w >= 200.0 && h >= 200.0).then_some((w, h))
}

fn parse_args() -> LaunchOptions {
    let mut opts = LaunchOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => {
                let out = args.next().expect("expected PNG path after --smoke");
                opts.smoke = Some(PathBuf::from(out));
            }
            "--socket" => {
                opts.socket = Some(PathBuf::from(
                    args.next().expect("expected path after --socket"),
                ));
            }
            "--size" => {
                let raw = args.next().expect("expected WxH after --size");
                opts.size = parse_size(&raw).expect("invalid --size WxH");
            }
            "--output-size" => {
                let raw = args.next().expect("expected WxH after --output-size");
                let (w, h) = parse_size(&raw).expect("invalid --output-size WxH");
                opts.output_size = Some((w as u32, h as u32));
            }
            "--edit" => opts.edit = true,
            "--theme" => opts.theme = Some(args.next().expect("expected theme id")),
            "--font" => opts.font = Some(args.next().expect("expected font name")),
            "--font-size" => {
                opts.font_size = Some(
                    args.next()
                        .expect("expected font size")
                        .parse()
                        .expect("valid font size"),
                );
            }
            "--width" => {
                opts.width = Some(
                    args.next()
                        .expect("expected width")
                        .parse()
                        .expect("valid width"),
                );
            }
            "--ui-scale" => {
                opts.ui_scale = Some(
                    args.next()
                        .expect("expected ui scale")
                        .parse()
                        .expect("valid ui scale"),
                );
            }
            "--panel" => opts.panel = Some(args.next().expect("expected panel name")),
            "--vim" => opts.vim = Some(args.next().expect("expected vim mode")),
            "--lab" => opts.lab_mode = Some(args.next().expect("expected lab mode")),
            "--no-caret" => opts.no_caret = true,
            "--sample-reviews" => opts.sample_reviews = true,
            other if !other.starts_with('-') => opts.file = Some(PathBuf::from(other)),
            other => {
                eprintln!("Unknown option: {other}");
                std::process::exit(2);
            }
        }
    }
    opts
}

fn app_support_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join("Library/Application Support/Thoughtbox RS")
}

fn default_socket_path() -> PathBuf {
    if let Ok(env) = std::env::var("WRITEON_SOCKET")
        && !env.is_empty()
    {
        return PathBuf::from(env);
    }
    app_support_dir().join("control.sock")
}

fn load_prefs(path: &Path) -> prefs::Prefs {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| prefs::Prefs::from_json(&raw).ok())
        .unwrap_or_default()
}

fn keystroke_to_chord(ks: &Keystroke) -> Option<String> {
    let key = match ks.key.as_str() {
        "enter" => "Return",
        "escape" => "Escape",
        "tab" => "Tab",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        other => other,
    };
    let mut parts: Vec<&str> = Vec::new();
    let m = ks.modifiers;
    if m.control {
        parts.push("Ctrl");
    }
    if m.platform {
        parts.push("Cmd");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        let heavy = m.control || m.platform || m.alt;
        let is_named = key.chars().count() > 1;
        if heavy || is_named {
            parts.push("Shift");
        }
    }
    if parts.is_empty() {
        if m.shift && key.chars().count() == 1 {
            let shifted = ks
                .key_char
                .as_deref()
                .filter(|c| c.chars().count() == 1)
                .map(str::to_string)
                .unwrap_or_else(|| key.to_uppercase());
            return prefs::parse_chord(&shifted).ok();
        }
        return prefs::parse_chord(key).ok();
    }
    let joined = format!("{}+{key}", parts.join("+"));
    prefs::parse_chord(&joined).ok()
}

fn keystroke_to_vim_chord(ks: &Keystroke) -> String {
    let m = ks.modifiers;
    let key = match ks.key.as_str() {
        "enter" => "Enter",
        "escape" => "Escape",
        "tab" => "Tab",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "home" => "Home",
        "end" => "End",
        other => other,
    };
    if !m.control && !m.platform && !m.alt {
        if let Some(ch) = ks.key_char.as_deref().filter(|s| s.chars().count() == 1) {
            return ch.to_string();
        }
        if m.shift && key.chars().count() == 1 {
            return key.to_uppercase();
        }
        if m.shift {
            return format!("Shift+{key}");
        }
        return key.to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    if m.control {
        parts.push("Ctrl");
    }
    if m.platform {
        parts.push("Cmd");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    parts.push(key);
    parts.join("+")
}

struct Page {
    doc: Editor,
    storage: storage::Storage,
    prefs: prefs::Prefs,
    prefs_path: Option<PathBuf>,
    workspace: Arc<Mutex<Workspace>>,
    window_id: String,
    focus: FocusHandle,
    rows: Vec<Row>,
    mark: Option<Range<usize>>,
    anchor: Option<usize>,
    hover: Option<usize>,
    offset: f32,
    limit: f32,
    read: bool,
    alternates_on: bool,
    panel_open: bool,
    overflow_open: bool,
    review_open: bool,
    lab_open: bool,
    lab_mode: String,
    lab_trim_percent: u32,
    lab_suggestions: Vec<studio::Suggestion>,
    lab_walk: Option<usize>,
    palette_open: bool,
    shortcuts_open: bool,
    settings_open: bool,
    source_open: bool,
    share_open: bool,
    caret: bool,
    message: String,
}

impl Page {
    fn hit(&self, p: Point<Pixels>) -> usize {
        let Some(row) = self.rows.iter().rev().find(|r| r.origin.y <= p.y) else {
            return 0;
        };
        let i = row
            .line
            .closest_index_for_position(p - row.origin, row.height)
            .unwrap_or_else(|i| i);
        self.doc.text().floor_char_boundary(row.start + i)
    }

    fn position(&self, i: usize) -> Option<Point<Pixels>> {
        let row = self.rows.iter().rev().find(|r| r.start <= i)?;
        Some(row.origin + row.line.position_for_index(i - row.start, row.height)?)
    }

    fn go(&mut self, i: usize, extend: bool) {
        let a = if extend {
            *self.anchor.get_or_insert(self.doc.selection().start)
        } else {
            self.anchor = None;
            i
        };
        self.doc.select(a.min(i)..a.max(i));
        self.sync_workspace();
    }

    fn persist_prefs(&self) {
        let Some(path) = &self.prefs_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, self.prefs.to_json());
    }

    fn sync_workspace(&self) {
        if let Ok(mut ws) = self.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.editor = self.doc.clone();
            win.ui.read = self.read;
            win.ui.alternates = self.alternates_on;
            win.ui.panel = self.panel_open;
            win.ui.overflow = self.overflow_open;
            win.ui.review = self.review_open;
            win.ui.lab = self.lab_open;
            win.ui.source = self.source_open;
            win.ui.vim = self.doc.vim_mode() != VimMode::Off;
        }
    }

    fn pull_workspace_reviews(&mut self) -> (Vec<control::review::ReviewItem>, Option<String>) {
        if let Ok(ws) = self.workspace.lock()
            && let Some(win) = ws.window(&self.window_id)
        {
            if win.ui.review && !self.review_open {
                self.review_open = true;
                self.read = false;
                self.overflow_open = false;
            }
            return (win.reviews.clone(), win.active_id.clone());
        }
        (Vec::new(), None)
    }

    pub fn after_edit(&mut self) {
        let encoded = self.doc.encode();
        if let Err(err) = self.storage.draft(&encoded) {
            self.message = format!("Draft failed: {err}");
        }
        if self.lab_open {
            self.refresh_lab();
        }
        self.sync_workspace();
    }

    fn save(&mut self) {
        let encoded = self.doc.encode();
        self.message = match self.storage.save(&encoded) {
            Ok(()) => "Saved".into(),
            Err(err) => err.to_string(),
        };
    }

    fn refresh_lab(&mut self) {
        let sel = self.doc.selection();
        let text = self.doc.text().to_string();
        let sel_opt = (!sel.is_empty()).then_some(sel);
        let ghost_ranges: Vec<Range<usize>> = self
            .doc
            .spans()
            .into_iter()
            .filter(|s| s.ghost)
            .map(|s| s.range)
            .collect();
        let raw = if self.lab_mode == "trim" {
            studio::trim(&text, self.lab_trim_percent, sel_opt)
        } else if let Some(range) = sel_opt {
            studio::scoped_suggestions(&text, &self.lab_mode, range)
        } else {
            studio::suggestions(&text, &self.lab_mode)
        };
        // Lab never scans or marks ghosted text.
        self.lab_suggestions = raw
            .into_iter()
            .filter(|sug| {
                !ghost_ranges
                    .iter()
                    .any(|g| sug.range.start < g.end && g.start < sug.range.end)
            })
            .collect();
        self.lab_walk = None;
    }

    fn apply_lab_all(&mut self) {
        if self.lab_suggestions.is_empty() {
            return;
        }
        let mut sorted = self.lab_suggestions.clone();
        sorted.sort_by_key(|b| std::cmp::Reverse(b.range.start));
        let mut applied = 0usize;
        for sug in sorted {
            if sug.range.end <= self.doc.text().len()
                && self.doc.text()[sug.range.clone()] != sug.replacement
            {
                self.doc.select(sug.range);
                self.doc.insert(&sug.replacement);
                applied += 1;
            }
        }
        self.lab_suggestions.clear();
        self.lab_walk = None;
        if applied > 0 {
            self.after_edit();
            self.message = format!("Applied {applied} Lab suggestions");
        }
    }

    fn walk_lab(&mut self) {
        if self.lab_suggestions.is_empty() {
            return;
        }
        let next = match self.lab_walk {
            Some(i) => (i + 1) % self.lab_suggestions.len(),
            None => 0,
        };
        self.lab_walk = Some(next);
        let r = self.lab_suggestions[next].range.clone();
        if r.end <= self.doc.text().len() {
            self.doc.select(r);
        }
    }

    fn add_ai_alternatives(&mut self) {
        let sel = self.doc.selection();
        let text = self.doc.text().to_string();
        let alts = studio::scoped_suggestions(&text, "alternatives", sel);
        if alts.is_empty() {
            self.message = "No AI alternatives for selection".into();
            return;
        }
        if let Some(id) = self.doc.create_group() {
            for sug in alts {
                self.doc
                    .add_variant_with(&id, &sug.replacement, true, false);
            }
            self.panel_open = true;
            self.overflow_open = false;
            self.review_open = false;
            self.read = false;
            self.after_edit();
        }
    }

    fn stash_selection(&mut self) {
        if let Some(cut) = self.doc.cut() {
            let trimmed = cut.trim();
            if !trimmed.is_empty() {
                let existing = self.doc.overflow().trim();
                let next = if existing.is_empty() {
                    trimmed.to_string()
                } else {
                    format!("{trimmed}\n\n{existing}")
                };
                self.doc.set_overflow(next);
                self.overflow_open = true;
                self.panel_open = false;
                self.review_open = false;
                self.read = false;
                self.after_edit();
            }
        }
    }

    fn run_command(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        match command {
            "read" => {
                self.read = !self.read;
                if self.read {
                    self.panel_open = false;
                    self.overflow_open = false;
                    self.review_open = false;
                    self.lab_open = false;
                    self.share_open = false;
                }
            }
            "alternatives" => {
                if !self.panel_open {
                    let _ = self.doc.create_group();
                }
                self.panel_open = !self.panel_open;
                if self.panel_open {
                    self.read = false;
                    self.overflow_open = false;
                    self.review_open = false;
                }
            }
            "ai-alternatives" => self.add_ai_alternatives(),
            "alternatives.next" => {
                if !self.doc.cycle(1) {
                    let i = self.doc.selection().end;
                    self.vertical(i, true, false);
                } else {
                    self.after_edit();
                }
            }
            "alternatives.previous" => {
                if !self.doc.cycle(-1) {
                    let i = self.doc.selection().start;
                    self.vertical(i, false, false);
                } else {
                    self.after_edit();
                }
            }
            "alternates" => self.alternates_on = !self.alternates_on,
            "ghost" => {
                if self.doc.toggle_ghost() {
                    self.after_edit();
                }
            }
            "bold" => {
                if self.doc.toggle_bold() {
                    self.after_edit();
                }
            }
            "italic" => {
                if self.doc.toggle_italic() {
                    self.after_edit();
                }
            }
            "underline" => {
                if self.doc.toggle_underline() {
                    self.after_edit();
                }
            }
            "code" => {
                if self.doc.toggle_code() {
                    self.after_edit();
                }
            }
            "heading.1" => {
                if self.doc.toggle_heading(1) {
                    self.after_edit();
                }
            }
            "heading.2" => {
                if self.doc.toggle_heading(2) {
                    self.after_edit();
                }
            }
            "heading.3" => {
                if self.doc.toggle_heading(3) {
                    self.after_edit();
                }
            }
            "codeblock" => {
                if self.doc.toggle_code_block() {
                    self.after_edit();
                }
            }
            "quote" => {
                if self.doc.toggle_quote() {
                    self.after_edit();
                }
            }
            "list.bullet" => {
                if self.doc.toggle_bullet_list() {
                    self.after_edit();
                }
            }
            "list.number" => {
                if self.doc.toggle_numbered_list() {
                    self.after_edit();
                }
            }
            "stash" => self.stash_selection(),
            "overflow" => {
                self.overflow_open = !self.overflow_open;
                if self.overflow_open {
                    self.read = false;
                    self.panel_open = false;
                    self.review_open = false;
                }
            }
            "review" => {
                self.review_open = !self.review_open;
                if self.review_open {
                    self.read = false;
                    self.panel_open = false;
                    self.overflow_open = false;
                }
            }
            "review.next" | "review.previous" => {
                let forward = command == "review.next";
                if let Ok(mut ws) = self.workspace.lock()
                    && let Some(win) = ws.window_mut(&self.window_id)
                {
                    let open_ids: Vec<String> = win
                        .reviews
                        .iter()
                        .filter(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone())
                        .collect();
                    if !open_ids.is_empty() {
                        let cur = win
                            .active_id
                            .as_deref()
                            .and_then(|id| open_ids.iter().position(|x| x == id));
                        let next = match cur {
                            Some(i) if forward => (i + 1) % open_ids.len(),
                            Some(0) => open_ids.len() - 1,
                            Some(i) => i - 1,
                            None => 0,
                        };
                        win.active_id = Some(open_ids[next].clone());
                        self.review_open = true;
                        self.read = false;
                    }
                }
            }
            "review.resolve" => {
                if let Ok(mut ws) = self.workspace.lock()
                    && let Some(win) = ws.window_mut(&self.window_id)
                    && let Some(active) = win.active_id.clone()
                {
                    for item in &mut win.reviews {
                        if item.id == active {
                            item.status = ReviewStatus::Resolved;
                        }
                    }
                }
            }
            "review.apply" => {
                let apply_info = if let Ok(ws) = self.workspace.lock()
                    && let Some(win) = ws.window(&self.window_id)
                    && let Some(active) = win.active_id.as_deref()
                {
                    win.reviews
                        .iter()
                        .find(|r| r.id == active && r.status == ReviewStatus::Open)
                        .and_then(|r| {
                            let rep = r.suggestion.clone()?;
                            let quote = r.anchor.as_ref()?.quote.clone();
                            Some((r.id.clone(), quote, rep))
                        })
                } else {
                    None
                };
                if let Some((id, quote, replacement)) = apply_info
                    && let Some(pos) = self.doc.text().find(&quote)
                {
                    self.doc.select(pos..pos + quote.len());
                    self.doc.insert(&replacement);
                    if let Ok(mut ws) = self.workspace.lock()
                        && let Some(win) = ws.window_mut(&self.window_id)
                    {
                        for item in &mut win.reviews {
                            if item.id == id {
                                item.status = ReviewStatus::Applied;
                            }
                        }
                    }
                    self.after_edit();
                }
            }
            "source" => self.source_open = !self.source_open,
            "save" => self.save(),
            "lab" => {
                self.lab_open = !self.lab_open;
                if self.lab_open {
                    self.read = false;
                    self.refresh_lab();
                }
            }
            "lab.apply" => self.apply_lab_all(),
            "lab.walk" => self.walk_lab(),
            "palette" => {
                self.palette_open = !self.palette_open;
                self.shortcuts_open = false;
                self.settings_open = false;
            }
            "shortcuts" => {
                self.shortcuts_open = !self.shortcuts_open;
                self.palette_open = false;
                self.settings_open = false;
            }
            "settings" => {
                self.settings_open = !self.settings_open;
                self.palette_open = false;
                self.shortcuts_open = false;
            }
            "view.fontLarger" => {
                self.prefs.larger_text();
                self.persist_prefs();
            }
            "view.fontSmaller" => {
                self.prefs.smaller_text();
                self.persist_prefs();
            }
            "view.fontReset" => {
                self.prefs.reset_text();
                self.persist_prefs();
            }
            "undo" => {
                if self.doc.undo() {
                    self.after_edit();
                }
            }
            "redo" => {
                if self.doc.redo() {
                    self.after_edit();
                }
            }
            "vim.toggle" => {
                self.prefs.vim_mode = !self.prefs.vim_mode;
                self.doc.set_vim(self.prefs.vim_mode);
                self.persist_prefs();
            }
            "text.tab" => self.replace(None, "\t"),
            "text.tabBack" => {}
            "quit" | "close" => cx.quit(),
            _ => return false,
        }
        self.sync_workspace();
        true
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.mark.is_some() {
            return;
        }
        let m = e.keystroke.modifiers;
        let k = e.keystroke.key.as_str();
        self.message.clear();

        if k == "escape"
            && (self.palette_open
                || self.shortcuts_open
                || self.settings_open
                || self.source_open
                || self.share_open)
        {
            self.palette_open = false;
            self.shortcuts_open = false;
            self.settings_open = false;
            self.source_open = false;
            self.share_open = false;
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Clipboard and select-all shortcuts reserved by macOS.
        if m.platform && !m.control && !m.alt {
            match k {
                "a" => {
                    self.doc.select_all();
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "c" | "x" => {
                    let s = self.doc.text();
                    let r = self.doc.selection();
                    cx.write_to_clipboard(ClipboardItem::new_string(s[r].into()));
                    if k == "x" {
                        self.replace(None, "");
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        self.doc.paste(&text);
                        self.after_edit();
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        // Configurable keybindings lookup.
        if let Some(chord) = keystroke_to_chord(&e.keystroke)
            && let Some(command) = self
                .prefs
                .keybindings
                .command_for(&chord)
                .map(str::to_string)
            && !(command == "text.tab"
                && matches!(
                    self.doc.vim_mode(),
                    VimMode::Normal | VimMode::Visual | VimMode::VisualLine
                ))
            && self.run_command(&command, cx)
        {
            self.hover = None;
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Vim mode keys (Normal / Visual / VisualLine / Escape from Insert).
        if self.doc.vim_mode() != VimMode::Off {
            let vim_chord = keystroke_to_vim_chord(&e.keystroke);
            let is_escape_from_insert =
                self.doc.vim_mode() == VimMode::Insert && vim_chord == "Escape";
            if self.doc.vim_mode() != VimMode::Insert || is_escape_from_insert {
                if self.doc.key(&vim_chord) {
                    self.after_edit();
                }
                self.hover = None;
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }

        // Pointer-hovered alternative cycling and standard navigation / editing.
        let r = self.doc.selection();
        let i = if self.anchor == Some(r.end) {
            r.start
        } else {
            r.end
        };
        let s = self.doc.text();
        let left = s[..i].char_indices().next_back().map_or(0, |(x, _)| x);
        let right = s[i..].chars().next().map_or(i, |c| i + c.len_utf8());

        match (m.platform, m.control, k) {
            (false, false, "left" | "right" | "up" | "down") => {
                let forward = matches!(k, "right" | "down");
                if let Some(h) = self.hover {
                    self.doc.select(h..h);
                    if self.doc.cycle(if forward { 1 } else { -1 }) {
                        self.hover = Some(self.doc.selection().start);
                        self.after_edit();
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    self.doc.select(r.clone());
                }
                if k == "up" || k == "down" {
                    self.vertical(i, forward, m.shift);
                } else if !m.shift && !r.is_empty() {
                    self.go(if forward { r.end } else { r.start }, false);
                } else {
                    self.go(if forward { right } else { left }, m.shift);
                }
            }
            (false, false, "backspace") => {
                self.doc.backspace();
                self.after_edit();
            }
            (false, false, "delete") => {
                self.doc.delete_forward();
                self.after_edit();
            }
            (false, false, "enter") => {
                self.doc.enter();
                self.after_edit();
            }
            _ => return,
        }
        self.hover = None;
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn vertical(&mut self, i: usize, down: bool, extend: bool) {
        if let Some(mut p) = self.position(i) {
            let lh = self.prefs.line_height();
            p.y += px(if down { lh } else { -lh * 0.6 });
            self.go(self.hit(p), extend);
        }
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = cx.entity();
        let (reviews, active_review_id) = self.pull_workspace_reviews();
        let review_open_count = reviews
            .iter()
            .filter(|r| r.status == ReviewStatus::Open)
            .count();

        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        let words: usize = self
            .doc
            .blocks()
            .iter()
            .map(|b| b.text().split_whitespace().count())
            .sum();
        let chars: usize = self
            .doc
            .blocks()
            .iter()
            .map(|b| b.text().chars().count())
            .sum();
        let vim_mode = match self.doc.vim_mode() {
            VimMode::Off => None,
            VimMode::Insert => Some(VimModeLabel::Insert),
            VimMode::Normal => Some(VimModeLabel::Normal),
            VimMode::Visual => Some(VimModeLabel::Visual),
            VimMode::VisualLine => Some(VimModeLabel::VisualLine),
        };
        let state = ChromeState {
            dark: palette.dark,
            read: self.read,
            words,
            chars: Some(chars),
            alternates_on: self.alternates_on,
            lab_open: self.lab_open,
            review_open: self.review_open,
            review_open_count,
            overflow_open: self.overflow_open,
            vim_mode,
            ui_scale: self.prefs.ui_scale,
        };

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(palette.bg_hsla())
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                this.offset = (this.offset - f32::from(e.delta.pixel_delta(px(36.0)).y))
                    .clamp(0.0, this.limit);
                cx.notify();
            }))
            .child(
                div()
                    .size_full()
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, w, cx| {
                            this.focus.focus(w, cx);
                            let i = this.hit(e.position);
                            this.go(i, e.modifiers.shift);
                            this.anchor.get_or_insert(i);
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let i = this.hit(e.position);
                        if e.dragging() {
                            this.go(i, true);
                            cx.notify();
                        } else {
                            this.hover = Some(i);
                        }
                    }))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, cx| {
                                let focus = page.read(cx).focus.clone();
                                w.handle_input(
                                    &focus,
                                    ElementInputHandler::new(b, page.clone()),
                                    cx,
                                );
                                page.update(cx, |this, cx| this.paint(b, w, cx));
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(chrome::chrome_with_palette(&state, &palette))
            // Hit targets over chrome controls.
            .child(
                div()
                    .absolute()
                    .left(px(chrome::WORDCOUNT_LEFT))
                    .top(px(chrome::WORDCOUNT_TOP))
                    .w(px(140.0))
                    .h(px(28.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.run_command("read", cx);
                            cx.notify();
                        }),
                    ),
            );

        if !self.read {
            root = root
                .child(
                    div()
                        .absolute()
                        .right(px(chrome::SHORTCUTS_RIGHT))
                        .top(px(chrome::SHORTCUTS_TOP))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("shortcuts", cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(chrome::SAVE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("save", cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(chrome::SHARE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.share_open = !this.share_open;
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::LAB_CENTER_OFFSET_X))
                        .bottom(px(chrome::LAB_BOTTOM))
                        .w(px(chrome::LAB_WIDTH))
                        .h(px(chrome::LAB_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("lab", cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::ALTERNATES_CENTER_OFFSET_X))
                        .bottom(px(chrome::ALTERNATES_BOTTOM))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("alternates", cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(chrome::REVIEW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("review", cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(chrome::OVERFLOW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.run_command("overflow", cx);
                                cx.notify();
                            }),
                        ),
                );
        }

        if self.panel_open {
            root = root.child(panels::alternatives_panel(&palette, &self.prefs, &self.doc));
        } else if self.overflow_open {
            root = root.child(panels::overflow_panel(&palette, &self.prefs, &self.doc));
        } else if self.review_open {
            root = root.child(panels::review_panel(
                &palette,
                &self.prefs,
                &reviews,
                active_review_id.as_deref(),
            ));
        }

        if self.lab_open {
            root = root.child(panels::lab_bar(
                &palette,
                &self.lab_mode,
                self.lab_trim_percent,
                &self.lab_suggestions,
                self.lab_walk,
            ));
        }
        if self.palette_open {
            root = root.child(panels::command_palette(&palette, &self.prefs));
        }
        if self.shortcuts_open {
            root = root.child(panels::shortcuts_card(&palette, &self.prefs));
        }
        if self.settings_open {
            root = root.child(panels::settings_panel(&palette, &self.prefs));
        }
        if self.source_open {
            root = root.child(panels::source_overlay(&palette, &self.doc));
        }
        if self.share_open {
            root = root.child(panels::share_popover(&palette));
        }

        if !self.message.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(52.0))
                    .left(px(21.0))
                    .font_family(chrome::MONO_FONT)
                    .text_size(px(11.0))
                    .text_color(palette.accent_hsla())
                    .child(self.message.clone()),
            );
        }

        root
    }
}

fn main() {
    let opts = parse_args();
    let is_smoke = opts.smoke.is_some();
    let support_dir = if is_smoke {
        std::env::temp_dir().join(format!("thoughtbox-rs-smoke-{}", std::process::id()))
    } else {
        app_support_dir()
    };
    let prefs_path = (!is_smoke).then(|| support_dir.join("prefs.json"));
    let mut loaded_prefs = prefs_path.as_deref().map(load_prefs).unwrap_or_default();

    if let Some(theme) = &opts.theme {
        loaded_prefs.set_theme(theme);
    }
    if let Some(font) = &opts.font {
        loaded_prefs.set_font(font);
    }
    if let Some(fs) = opts.font_size {
        loaded_prefs.font_size = prefs::font_size_from(fs);
    }
    if let Some(w) = opts.width {
        loaded_prefs.width = w;
        loaded_prefs.sanitize();
    }
    if let Some(scale) = opts.ui_scale {
        loaded_prefs.ui_scale = scale;
        loaded_prefs.sanitize();
    }
    if opts.vim.is_some() {
        loaded_prefs.vim_mode = true;
    }

    let (store, recovered) =
        storage::Storage::open(opts.file.clone(), support_dir).unwrap_or_else(|e| {
            eprintln!("storage open failed: {e}");
            std::process::exit(1);
        });
    let mut doc = match recovered {
        Some(text) => Editor::decode(&text),
        None if opts.file.is_some() => Editor::new(String::new()),
        None => Editor::decode(include_str!("welcome.md")),
    };
    if loaded_prefs.vim_mode {
        doc.set_vim(true);
        if let Some(mode) = opts.vim.as_deref() {
            match mode {
                "insert" => {
                    let _ = doc.key("i");
                }
                "visual" => {
                    let _ = doc.key("v");
                    let _ = doc.key("w");
                }
                _ => {}
            }
        }
    }

    let workspace = Arc::new(Mutex::new(Workspace::new(Box::new(
        SystemEntropy::default(),
    ))));
    let window_id = {
        let mut ws = workspace.lock().expect("workspace lock");
        let id = ws.open(opts.file.clone(), doc.clone());
        if opts.sample_reviews {
            let mut params = serde_json::Map::new();
            params.insert("quote".into(), serde_json::json!("workbench"));
            params.insert(
                "body".into(),
                serde_json::json!("Strong metaphor; keep this concrete."),
            );
            let _ = ws.handle("review.comment", &params);
            let mut sug = serde_json::Map::new();
            sug.insert("quote".into(), serde_json::json!("keeps"));
            sug.insert("replace".into(), serde_json::json!("holds onto"));
            sug.insert("body".into(), serde_json::json!("Tighter verb choice."));
            let _ = ws.handle("review.suggest", &sug);
        }
        id
    };

    let quit_handle: Option<QuitHandle> = if !is_smoke || opts.socket.is_some() {
        let sock = opts.socket.clone().unwrap_or_else(default_socket_path);
        match Server::start(&sock) {
            Ok(server) => {
                let handle = server.quit_handle();
                let handler = control::handler(Arc::clone(&workspace));
                thread::spawn(move || server.run(handler));
                Some(handle)
            }
            Err(err) => {
                eprintln!("[control] socket unavailable at {}: {err}", sock.display());
                None
            }
        }
    } else {
        None
    };

    let (win_w, win_h) = opts.size;
    let output_size = opts.output_size;
    let smoke_out = opts.smoke;
    let initial_read = !opts.edit && opts.panel.is_none() && opts.lab_mode.is_none();
    let initial_panel = opts.panel;
    let initial_lab = opts.lab_mode;
    let initial_caret = !opts.no_caret;

    gpui_platform::application().run(move |cx| {
        paint::fonts(cx);
        let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    show: smoke_out.is_none(),
                    titlebar: Some(TitlebarOptions {
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |w, cx| {
                    cx.new(|cx| {
                        let focus = cx.focus_handle();
                        focus.focus(w, cx);
                        let mut page = Page {
                            doc,
                            storage: store,
                            prefs: loaded_prefs,
                            prefs_path,
                            workspace,
                            window_id,
                            focus,
                            rows: Vec::new(),
                            mark: None,
                            anchor: None,
                            hover: None,
                            offset: 0.0,
                            limit: 0.0,
                            read: initial_read,
                            alternates_on: true,
                            panel_open: matches!(initial_panel.as_deref(), Some("alternatives")),
                            overflow_open: matches!(initial_panel.as_deref(), Some("overflow")),
                            review_open: matches!(initial_panel.as_deref(), Some("review")),
                            lab_open: initial_lab.is_some()
                                || matches!(initial_panel.as_deref(), Some("lab")),
                            lab_mode: initial_lab.unwrap_or_else(|| "trim".to_string()),
                            lab_trim_percent: studio::DEFAULT_TRIM_PERCENT,
                            lab_suggestions: Vec::new(),
                            lab_walk: None,
                            palette_open: matches!(initial_panel.as_deref(), Some("palette")),
                            shortcuts_open: matches!(initial_panel.as_deref(), Some("shortcuts")),
                            settings_open: matches!(initial_panel.as_deref(), Some("settings")),
                            source_open: matches!(initial_panel.as_deref(), Some("source")),
                            share_open: matches!(initial_panel.as_deref(), Some("share")),
                            caret: initial_caret,
                            message: String::new(),
                        };
                        if page.lab_open {
                            page.refresh_lab();
                        }
                        page.sync_workspace();
                        page
                    })
                },
            )
            .expect("open Thought Box");

        if let Some(out) = smoke_out {
            let any: AnyWindowHandle = handle.into();
            any.update(cx, |_, w, cx| {
                let img = w.render_offscreen(cx).expect("render");
                if let Some((ow, oh)) = output_size
                    && (img.width() != ow || img.height() != oh)
                {
                    let resized = image::imageops::resize(
                        &img,
                        ow,
                        oh,
                        image::imageops::FilterType::Lanczos3,
                    );
                    resized.save(out).expect("save resized PNG");
                } else {
                    img.save(out).expect("save PNG");
                }
            })
            .expect("capture window");
            if let Some(q) = quit_handle {
                q.quit();
            }
            cx.quit();
        } else {
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    if let Some(q) = &quit_handle {
                        q.quit();
                    }
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        }
    });
}
