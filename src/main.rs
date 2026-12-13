use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use editor::{Editor, VimLayout, VimMode, VisualItem, VisualLine};
use gpui::{prelude::*, *};

#[allow(dead_code)]
mod ai_client;
mod chrome;
#[path = "control/mod.rs"]
mod control;
mod input;
#[allow(dead_code)]
mod menubar;
mod paint;
mod panels;
#[allow(dead_code)]
mod prefs;
#[allow(dead_code)]
mod share;
#[allow(dead_code)]
mod sound;
#[allow(dead_code)]
mod storage;
#[allow(dead_code)]
mod studio;
#[allow(dead_code)]
mod updates;

use chrome::{ChromeState, VimModeLabel};
use control::review::{ReviewItem, Status as ReviewStatus};
use control::server::{QuitHandle, Server};
use control::workspace::{SystemEntropy, Workspace};
use panels::{
    AlternativesPanelState, CommandPaletteState, ContextMenuState, LabState, LinkPopoverState,
    PanelAction, PanelCallback, SettingsState, SettingsTab, SourceOverlayState,
};

struct Row {
    start: usize,
    origin: Point<Pixels>,
    height: Pixels,
    line: WrappedLine,
}

#[derive(Clone)]
struct SharedApp {
    prefs: Arc<Mutex<prefs::Prefs>>,
    prefs_path: Option<PathBuf>,
    workspace: Arc<Mutex<Workspace>>,
    windows: Arc<Mutex<Vec<WeakEntity<Page>>>>,
    support_dir: PathBuf,
    is_smoke: bool,
}

impl SharedApp {
    fn save_prefs(&self, updated: &prefs::Prefs) {
        if let Ok(mut guard) = self.prefs.lock() {
            *guard = updated.clone();
        }
        if let Some(path) = &self.prefs_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, updated.to_json());
        }
    }

    fn sync_all_windows(&self, origin: EntityId, updated: &prefs::Prefs, cx: &mut App) {
        self.save_prefs(updated);
        let entities: Vec<Entity<Page>> = self
            .windows
            .lock()
            .map(|mut list| {
                list.retain(|w| w.upgrade().is_some());
                list.iter().filter_map(WeakEntity::upgrade).collect()
            })
            .unwrap_or_default();
        for entity in entities {
            if entity.entity_id() == origin {
                continue;
            }
            entity.update(cx, |page, cx| {
                page.apply_shared_prefs(updated);
                cx.notify();
            });
        }
    }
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
    sidebar_width: Option<f32>,
    translucent: bool,
    panel: Option<String>,
    settings_tab: Option<SettingsTab>,
    vim: Option<String>,
    lab_mode: Option<String>,
    lab_scan: bool,
    lab_walk: bool,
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
            sidebar_width: None,
            translucent: false,
            panel: None,
            settings_tab: None,
            vim: None,
            lab_mode: None,
            lab_scan: false,
            lab_walk: false,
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
            "--sidebar-width" => {
                opts.sidebar_width = Some(
                    args.next()
                        .expect("expected sidebar width")
                        .parse()
                        .expect("valid sidebar width"),
                );
            }
            "--translucent" => opts.translucent = true,
            "--panel" => opts.panel = Some(args.next().expect("expected panel name")),
            "--settings-tab" => {
                let raw = args.next().expect("expected settings tab");
                opts.settings_tab = Some(match raw.to_ascii_lowercase().as_str() {
                    "appearance" => SettingsTab::Appearance,
                    "ai" => SettingsTab::Ai,
                    "shortcuts" => SettingsTab::Shortcuts,
                    _ => SettingsTab::General,
                });
            }
            "--vim" => opts.vim = Some(args.next().expect("expected vim mode")),
            "--lab" => opts.lab_mode = Some(args.next().expect("expected lab mode")),
            "--scan" => opts.lab_scan = true,
            "--walk" => opts.lab_walk = true,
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

/// Bridges GPUI's laid-out `WrappedLine` rows into `editor::VimLayout` for wrapped-line
/// `j`/`k`, `gj`/`gk`, and `Ctrl+D`/`Ctrl+U` motions.
struct GpuiVimLayout<'a> {
    rows: &'a [Row],
    block_starts: Vec<(usize, String)>,
    half_page: usize,
    wrapped_jk: bool,
    char_width: f32,
}

impl VimLayout for GpuiVimLayout<'_> {
    fn block_lines(&mut self, block: usize) -> Vec<VisualLine> {
        let Some((block_start, text)) = self.block_starts.get(block) else {
            return Vec::new();
        };
        let Some(row) = self.rows.iter().find(|r| r.start == *block_start) else {
            return Vec::new();
        };
        let mut by_y: Vec<(f32, Vec<VisualItem>)> = Vec::new();
        for (byte_offset, ch) in text.char_indices() {
            let Some(pos) = row.line.position_for_index(byte_offset, row.height) else {
                continue;
            };
            let y = f32::from(pos.y);
            let left = f32::from(pos.x);
            let next_byte = byte_offset + ch.len_utf8();
            let width = row
                .line
                .position_for_index(next_byte, row.height)
                .filter(|np| (f32::from(np.y) - y).abs() < 2.0)
                .map(|np| (f32::from(np.x) - left).max(1.0))
                .unwrap_or(self.char_width);
            let item = VisualItem {
                offset: byte_offset,
                left,
                width,
            };
            if let Some((_, items)) = by_y.iter_mut().find(|(ly, _)| (*ly - y).abs() < 2.0) {
                items.push(item);
            } else {
                by_y.push((y, vec![item]));
            }
        }
        by_y.sort_by(|a, b| a.0.total_cmp(&b.0));
        by_y.into_iter()
            .map(|(_, items)| {
                let left = items.first().map_or(0.0, |it| it.left);
                VisualLine { left, items }
            })
            .collect()
    }

    fn half_page_lines(&self) -> usize {
        self.half_page.max(1)
    }

    fn wrapped_jk(&self) -> bool {
        self.wrapped_jk
    }
}

struct Page {
    app: SharedApp,
    doc: Editor,
    storage: storage::Storage,
    prefs: prefs::Prefs,
    window_id: String,
    focus: FocusHandle,
    rows: Vec<Row>,
    cached_reviews: Vec<ReviewItem>,
    cached_active_review: Option<String>,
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
    lab_scanning: bool,
    lab_suggestions: Vec<studio::Suggestion>,
    lab_state: LabState,
    alts_state: AlternativesPanelState,
    selected_overflow: Option<usize>,
    palette_open: bool,
    palette_state: CommandPaletteState,
    shortcuts_open: bool,
    settings_open: bool,
    settings_state: SettingsState,
    source_open: bool,
    source_state: SourceOverlayState,
    share_open: bool,
    link_open: bool,
    link_state: LinkPopoverState,
    context_menu: Option<ContextMenuState>,
    sound: sound::Sound,
    tone: sound::ToneSession<String>,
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

    fn apply_shared_prefs(&mut self, next: &prefs::Prefs) {
        let vim_changed = self.prefs.vim_mode != next.vim_mode;
        self.prefs = next.clone();
        self.sound.set_enabled(next.sound && !self.app.is_smoke);
        self.settings_state.sound_enabled = next.sound;
        self.settings_state.ai_provider = next.ai_provider.clone();
        self.settings_state.ai_model = next.ai_model.clone();
        self.settings_state.ai_endpoint = next.ai_endpoint.clone();
        self.settings_state.ai_key_configured = self.ai_client().is_live();
        if vim_changed {
            self.doc.set_vim(next.vim_mode);
        }
    }

    fn ai_client(&self) -> ai_client::AiClient {
        let provider = ai_client::Provider::parse(&self.prefs.ai_provider)
            .unwrap_or(ai_client::Provider::Offline);
        let mut cfg = ai_client::AiConfig::for_provider(provider);
        if !self.prefs.ai_model.trim().is_empty() {
            cfg.model = Some(self.prefs.ai_model.clone());
        }
        if !self.prefs.ai_endpoint.trim().is_empty() {
            cfg.endpoint = Some(self.prefs.ai_endpoint.clone());
        }
        if self.app.is_smoke {
            ai_client::AiClient::offline()
        } else {
            ai_client::AiClient::from_environment(&cfg)
        }
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }

    fn play_cycle_tick(&mut self, from: String, to: &str) {
        let tone = self.tone.change(from, &to.to_string(), Self::now_ms());
        self.sound.tick(tone);
    }

    fn commit_prefs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        w.set_background_appearance(if self.prefs.translucent {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        let updated = self.prefs.clone();
        self.apply_shared_prefs(&updated);
        self.app.sync_all_windows(cx.entity_id(), &updated, cx);
    }

    fn sync_workspace(&self) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.set_editor(self.doc.clone());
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

    fn pull_workspace_reviews(&mut self) -> (Vec<ReviewItem>, Option<String>) {
        if let Ok(ws) = self.app.workspace.lock()
            && let Some(win) = ws.window(&self.window_id)
        {
            if win.ui.review && !self.review_open {
                self.review_open = true;
                self.read = false;
                self.overflow_open = false;
            }
            if win.reviews != self.doc.reviews() {
                self.doc.set_reviews(win.reviews.clone());
            }
            self.cached_reviews = win.reviews.clone();
            self.cached_active_review = win.active_id.clone();
            return (
                self.cached_reviews.clone(),
                self.cached_active_review.clone(),
            );
        }
        (
            self.cached_reviews.clone(),
            self.cached_active_review.clone(),
        )
    }

    pub fn after_edit(&mut self) {
        let _ = self.pull_workspace_reviews();
        let encoded = self.doc.encode();
        if let Err(err) = self.storage.draft(&encoded) {
            self.message = format!("Draft failed: {err}");
        }
        if self.lab_open {
            self.refresh_lab();
        }
        self.sync_workspace();
    }

    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews();
        if self.storage.path().is_none() {
            self.save_as_dialog(w, cx);
            return;
        }
        let encoded = self.doc.encode();
        self.message = match self.storage.save(&encoded) {
            Ok(()) => "Saved".into(),
            Err(err) => err.to_string(),
        };
    }

    fn save_as_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dir = self
            .storage
            .path()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                PathBuf::from(home).join("Documents")
            });
        let suggested = self
            .storage
            .path()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_string());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                let _ = page.pull_workspace_reviews();
                let encoded = page.doc.encode();
                page.message = match page.storage.save_as(dest.clone(), &encoded) {
                    Ok(()) => {
                        if let Ok(mut ws) = page.app.workspace.lock()
                            && let Some(win) = ws.window_mut(&page.window_id)
                        {
                            win.path = Some(dest);
                        }
                        "Saved".into()
                    }
                    Err(err) => err.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn open_file_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
            extensions: Some(vec!["md".into(), "markdown".into(), "txt".into()]),
        });
        let app = self.app.clone();
        cx.spawn_in(w, async move |_this, cx| {
            let Some(paths) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = cx.update(|_w, cx| {
                open_document_window(app, Some(path), false, cx);
            });
        })
        .detach();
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
        let raw = if self.lab_state.mode == "trim" {
            studio::trim(&text, self.lab_state.trim_percent, sel_opt.clone())
        } else if let Some(range) = sel_opt.clone() {
            studio::scoped_suggestions(&text, &self.lab_state.mode, range)
        } else {
            studio::suggestions(&text, &self.lab_state.mode)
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
        self.lab_state.suggestions = self.lab_suggestions.clone();
        self.lab_state.total_words = self.doc.word_count();
        self.lab_state.scope_words = sel_opt
            .as_ref()
            .map(|r| studio::selection_words(&text, r.clone()))
            .filter(|&n| n >= studio::SCOPED_LAB_MIN_WORDS);
        self.lab_state.walk_index = None;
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
        self.lab_state.suggestions.clear();
        self.lab_state.walk_index = None;
        if applied > 0 {
            self.after_edit();
            self.message = format!("Applied {applied} Lab suggestions");
        }
    }

    fn walk_lab(&mut self) {
        if self.lab_suggestions.is_empty() {
            return;
        }
        let next = match self.lab_state.walk_index {
            Some(i) => (i + 1) % self.lab_suggestions.len(),
            None => 0,
        };
        self.lab_state.walk_index = Some(next);
        let r = self.lab_suggestions[next].range.clone();
        if r.end <= self.doc.text().len() {
            self.doc.select(r);
        }
    }

    fn accept_lab_walk(&mut self) {
        let Some(idx) = self.lab_state.walk_index else {
            return;
        };
        if let Some(sug) = self.lab_suggestions.get(idx).cloned()
            && sug.range.end <= self.doc.text().len()
            && self.doc.text()[sug.range.clone()] != sug.replacement
        {
            self.doc.select(sug.range);
            self.doc.insert(&sug.replacement);
            self.after_edit();
            if !self.lab_suggestions.is_empty() {
                self.lab_state.walk_index = Some(idx.min(self.lab_suggestions.len() - 1));
            }
        }
    }

    fn add_ai_alternatives(&mut self) {
        let sel = self.doc.selection();
        let text = self.doc.text().to_string();
        let client = self.ai_client();
        let alts = match client.alternatives(&text, sel.clone()) {
            Ok(res) => res.suggestions,
            Err(_) => studio::scoped_suggestions(&text, "alternatives", sel),
        };
        if alts.is_empty() {
            self.alts_state.status_message = Some("No AI alternatives for selection".into());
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
            self.alts_state.status_message = None;
            self.sound.tick(sound::Tone::High);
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

    fn use_overflow_chunk(&mut self, index: usize) {
        let chunks: Vec<&str> = self
            .doc
            .overflow()
            .split("\n\n")
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect();
        let Some(&chosen) = chunks.get(index) else {
            return;
        };
        let chosen = chosen.to_string();
        let remaining: Vec<&str> = chunks
            .into_iter()
            .enumerate()
            .filter_map(|(i, c)| (i != index).then_some(c))
            .collect();
        self.doc.set_overflow(remaining.join("\n\n"));
        self.doc.insert(&chosen);
        self.selected_overflow = None;
        self.after_edit();
    }

    fn apply_review_by_id(&mut self, id: &str) {
        let apply_info = if let Ok(ws) = self.app.workspace.lock()
            && let Some(win) = ws.window(&self.window_id)
        {
            win.reviews
                .iter()
                .find(|r| r.id == id && r.status == ReviewStatus::Open)
                .and_then(|r| {
                    let rep = r.suggestion.clone()?;
                    let quote = r.anchor.as_ref()?.quote.clone();
                    Some((r.id.clone(), quote, rep))
                })
        } else {
            None
        };
        if let Some((rid, quote, replacement)) = apply_info
            && let Some(pos) = self.doc.text().find(&quote)
        {
            self.doc.select(pos..pos + quote.len());
            self.doc.insert(&replacement);
            if let Ok(mut ws) = self.app.workspace.lock()
                && let Some(win) = ws.window_mut(&self.window_id)
            {
                for item in &mut win.reviews {
                    if item.id == rid {
                        item.status = ReviewStatus::Applied;
                    }
                }
            }
            self.after_edit();
        }
    }

    fn resolve_review_by_id(&mut self, id: &str) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            for item in &mut win.reviews {
                if item.id == id {
                    item.status = ReviewStatus::Resolved;
                }
            }
        }
        self.after_edit();
    }

    fn delete_review_by_id(&mut self, id: &str) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.reviews.retain(|item| item.id != id);
            if win.active_id.as_deref() == Some(id) {
                win.active_id = win.reviews.first().map(|r| r.id.clone());
            }
        }
        self.after_edit();
    }

    fn focus_review_by_id(&mut self, id: &str) {
        let quote = if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.active_id = Some(id.to_string());
            win.reviews
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.anchor.as_ref().map(|a| a.quote.clone()))
        } else {
            None
        };
        if let Some(quote) = quote
            && let Some(pos) = self.doc.text().find(&quote)
        {
            self.doc.select(pos..pos + quote.len());
        }
        self.review_open = true;
        self.read = false;
        self.sync_workspace();
    }

    fn close_overlays(&mut self) {
        self.palette_open = false;
        self.shortcuts_open = false;
        self.settings_open = false;
        self.source_open = false;
        self.share_open = false;
        self.link_open = false;
        self.context_menu = None;
        self.settings_state.recording_command = None;
    }

    fn handle_panel_action(&mut self, action: PanelAction, w: &mut Window, cx: &mut Context<Self>) {
        match action {
            PanelAction::CloseOverlays => self.close_overlays(),
            PanelAction::SelectTheme(id) => {
                self.prefs.set_theme(&id);
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectAppearance(appearance) => {
                let sys_dark = matches!(
                    w.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                );
                self.prefs.set_appearance(appearance, sys_dark);
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectFont(font) => {
                self.prefs.set_font(&font);
                self.commit_prefs(w, cx);
            }
            PanelAction::FontLarger => {
                self.prefs.larger_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::FontSmaller => {
                self.prefs.smaller_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::FontReset => {
                self.prefs.reset_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectWidth(width) => {
                self.prefs.width = width;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectUiScale(scale) => {
                self.prefs.ui_scale = scale;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectSidebarWidth(width) => {
                self.prefs.sidebar_width = width;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleVim => {
                self.prefs.vim_mode = !self.prefs.vim_mode;
                self.doc.set_vim(self.prefs.vim_mode);
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleVimWrapped => {
                self.prefs.vim_wrapped_lines = !self.prefs.vim_wrapped_lines;
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleTranslucent => {
                self.prefs.translucent = !self.prefs.translucent;
                self.commit_prefs(w, cx);
            }
            PanelAction::SetTranslucentStrength(val) => {
                self.prefs.translucent_strength = val.clamp(0.0, 100.0).round();
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleSound => {
                self.prefs.sound = !self.prefs.sound;
                self.sound
                    .set_enabled(self.prefs.sound && !self.app.is_smoke);
                self.settings_state.sound_enabled = self.prefs.sound;
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleCheckUpdates => {
                self.prefs.check_updates = !self.prefs.check_updates;
                self.commit_prefs(w, cx);
            }
            PanelAction::CheckUpdatesNow => {
                self.settings_state.update_status = Some("Checking GitHub releases…".into());
                let current = env!("CARGO_PKG_VERSION").to_string();
                let is_smoke = self.app.is_smoke;
                cx.spawn_in(w, async move |this, cx| {
                    let msg = if is_smoke {
                        format!("Thought Box RS {current} (offline smoke)")
                    } else {
                        let (tx, rx) = std::sync::mpsc::channel();
                        thread::spawn(move || {
                            let state = updates::check_updates(updates::DEFAULT_FEED, &current);
                            let _ = tx.send(state);
                        });
                        match rx.recv() {
                            Ok(updates::UpdateState::UpToDate) => {
                                format!(
                                    "Thought Box RS {} is up to date.",
                                    env!("CARGO_PKG_VERSION")
                                )
                            }
                            Ok(updates::UpdateState::Available { version, .. }) => {
                                format!("Update {version} available on GitHub Releases.")
                            }
                            Ok(updates::UpdateState::Failed(err)) => {
                                format!("Update check: {err}")
                            }
                            _ => "Update check complete.".into(),
                        }
                    };
                    let _ = this.update(cx, |page, cx| {
                        page.settings_state.update_status = Some(msg);
                        cx.notify();
                    });
                })
                .detach();
            }
            PanelAction::SelectSettingsTab(tab) => {
                self.settings_state.tab = tab;
                self.settings_state.recording_command = None;
            }
            PanelAction::SelectVariant(group_id, idx) => {
                let prev = self
                    .doc
                    .groups()
                    .get(&group_id)
                    .map(|g| g.shown().to_string())
                    .unwrap_or_default();
                if self.doc.activate(&group_id, idx) {
                    let next = self
                        .doc
                        .groups()
                        .get(&group_id)
                        .map(|g| g.shown().to_string())
                        .unwrap_or_default();
                    self.play_cycle_tick(prev, &next);
                    self.after_edit();
                }
            }
            PanelAction::TriggerAiAlternatives => self.add_ai_alternatives(),
            PanelAction::AddVariantText(text) => {
                let trimmed = text.trim();
                if trimmed == "??" {
                    self.alts_state.draft_input.clear();
                    self.add_ai_alternatives();
                } else if !trimmed.is_empty()
                    && let Some(id) = self.doc.create_group()
                {
                    self.doc.add_variant(&id, trimmed);
                    self.alts_state.draft_input.clear();
                    self.after_edit();
                }
            }
            PanelAction::RemoveVariant(group_id, idx) => {
                if self.doc.remove_variant(&group_id, idx).is_some() {
                    self.after_edit();
                }
            }
            PanelAction::UseOverflowChunk(idx) => self.use_overflow_chunk(idx),
            PanelAction::SelectLabMode(mode) => {
                self.lab_state.mode = mode;
                self.lab_scanning = false;
                self.refresh_lab();
            }
            PanelAction::SelectTrimPercent(pct) => {
                self.lab_state.mode = "trim".into();
                self.lab_state.trim_percent = pct;
                self.lab_scanning = false;
                self.refresh_lab();
            }
            PanelAction::ApplyLabAll => self.apply_lab_all(),
            PanelAction::WalkLabNext => self.walk_lab(),
            PanelAction::AcceptLabWalk => self.accept_lab_walk(),
            PanelAction::SkipLabWalk => self.walk_lab(),
            PanelAction::FocusReview(id) => self.focus_review_by_id(&id),
            PanelAction::ApplyReview(id) => self.apply_review_by_id(&id),
            PanelAction::ResolveReview(id) => self.resolve_review_by_id(&id),
            PanelAction::DeleteReview(id) => self.delete_review_by_id(&id),
            PanelAction::RunCommand(cmd) => {
                self.palette_open = false;
                self.context_menu = None;
                self.run_command(&cmd, w, cx);
            }
            PanelAction::ShareTo(target) => {
                self.share_open = false;
                if target.eq_ignore_ascii_case("obsidian") {
                    let md = self.doc.markdown();
                    let title = self
                        .storage
                        .path()
                        .and_then(Path::file_stem)
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Thought Box Note".to_string());
                    let note = share::format_obsidian_note::<&str>(
                        &md,
                        &title,
                        share::LocalDate::today(),
                        &[],
                    );
                    cx.write_to_clipboard(ClipboardItem::new_string(note));
                    self.message = "Copied Obsidian note with frontmatter".into();
                } else if let Some(platform) = share::SharePlatform::parse(&target) {
                    let text = self.doc.encode_readable();
                    match share::post_action(platform, &text) {
                        share::ShareAction::Open { url } => {
                            if !self.app.is_smoke {
                                cx.open_url(&url);
                            }
                            self.message = format!("Opened {} composer", platform.label());
                        }
                        share::ShareAction::CopyThenOpen { text, url, notice } => {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            if !self.app.is_smoke {
                                cx.open_url(&url);
                            }
                            self.message = notice.to_string();
                        }
                    }
                } else {
                    let text = self.doc.encode_readable();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.message = format!("Copied formatted piece for {target}");
                }
            }
            PanelAction::ExportCopy => {
                let text = self.doc.markdown();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.source_state.copied = true;
                self.message = "Copied Markdown to clipboard".into();
            }
            PanelAction::ExportSave => {
                self.source_open = false;
                self.save_as_dialog(w, cx);
            }
            PanelAction::SetLink(url) => {
                if self.doc.set_link(Some(&url)) {
                    self.link_open = false;
                    self.after_edit();
                } else {
                    self.link_state.error = Some("Enter a valid https:// or http:// URL".into());
                }
            }
            PanelAction::RemoveLink => {
                self.doc.set_link(None);
                self.link_open = false;
                self.after_edit();
            }
            PanelAction::StartRecordKey(cmd) => {
                self.settings_state.recording_command = Some(cmd);
            }
            PanelAction::ResetKey(cmd) => {
                self.prefs.keybindings.reset(&cmd);
                self.settings_state.recording_command = None;
                self.commit_prefs(w, cx);
            }
            PanelAction::ResetAllKeys => {
                self.prefs.keybindings.reset_all();
                self.settings_state.recording_command = None;
                self.commit_prefs(w, cx);
            }
            PanelAction::SetAiProvider(provider) => {
                self.prefs.ai_provider = provider.clone();
                self.settings_state.ai_provider = provider;
                self.commit_prefs(w, cx);
            }
            PanelAction::SetAiModel(model) => {
                self.prefs.ai_model = model.clone();
                self.settings_state.ai_model = model;
                self.commit_prefs(w, cx);
            }
        }
        cx.notify();
    }

    fn run_command(&mut self, command: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        match command {
            "read" => {
                self.read = !self.read;
                if self.read {
                    self.panel_open = false;
                    self.overflow_open = false;
                    self.review_open = false;
                    self.lab_open = false;
                    self.lab_scanning = false;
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
                    self.sound.tick(sound::Tone::High);
                    self.after_edit();
                }
            }
            "alternatives.previous" => {
                if !self.doc.cycle(-1) {
                    let i = self.doc.selection().start;
                    self.vertical(i, false, false);
                } else {
                    self.sound.tick(sound::Tone::Low);
                    self.after_edit();
                }
            }
            "alternates" => self.alternates_on = !self.alternates_on,
            "ghost" => {
                if self.doc.toggle_ghost() {
                    self.sound.thump();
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
            "link" => {
                self.link_open = !self.link_open;
                if self.link_open {
                    let sel = self.doc.selection();
                    let existing = self
                        .doc
                        .spans()
                        .into_iter()
                        .find(|s| s.range.start <= sel.start && sel.start < s.range.end)
                        .and_then(|s| s.href);
                    let pos = self
                        .position(sel.start)
                        .unwrap_or(point(px(320.0), px(200.0)));
                    self.link_state = LinkPopoverState {
                        url: existing.clone().unwrap_or_default(),
                        has_existing_link: existing.is_some(),
                        x: f32::from(pos.x),
                        y: f32::from(pos.y) + self.prefs.line_height(),
                        error: None,
                    };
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
            "use" => self.use_overflow_chunk(self.selected_overflow.unwrap_or(0)),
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
                let next_id = if let Ok(ws) = self.app.workspace.lock()
                    && let Some(win) = ws.window(&self.window_id)
                {
                    let open_ids: Vec<String> = win
                        .reviews
                        .iter()
                        .filter(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone())
                        .collect();
                    if open_ids.is_empty() {
                        None
                    } else {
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
                        Some(open_ids[next].clone())
                    }
                } else {
                    None
                };
                if let Some(id) = next_id {
                    self.focus_review_by_id(&id);
                }
            }
            "review.resolve" => {
                if let Some(id) = self.cached_active_review.clone() {
                    self.resolve_review_by_id(&id);
                }
            }
            "review.apply" => {
                if let Some(id) = self.cached_active_review.clone() {
                    self.apply_review_by_id(&id);
                }
            }
            "source" => {
                self.source_open = !self.source_open;
                self.source_state.copied = false;
            }
            "save" => self.save(w, cx),
            "save-as" => self.save_as_dialog(w, cx),
            "open" => self.open_file_dialog(w, cx),
            "new" => open_document_window(self.app.clone(), None, false, cx),
            "post" => self.handle_panel_action(PanelAction::ShareTo("Twitter".into()), w, cx),
            "post.threads" => {
                self.handle_panel_action(PanelAction::ShareTo("Threads".into()), w, cx)
            }
            "post.linkedin" => {
                self.handle_panel_action(PanelAction::ShareTo("LinkedIn".into()), w, cx)
            }
            "export.obsidian" => {
                self.handle_panel_action(PanelAction::ShareTo("Obsidian".into()), w, cx)
            }
            "share" => self.share_open = !self.share_open,
            "lab" => {
                self.lab_open = !self.lab_open;
                self.lab_scanning = false;
                if self.lab_open {
                    self.read = false;
                    self.refresh_lab();
                }
            }
            "lab.apply" => self.apply_lab_all(),
            "lab.walk" => self.walk_lab(),
            "palette" => {
                self.palette_open = !self.palette_open;
                self.palette_state = CommandPaletteState::default();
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
                self.commit_prefs(w, cx);
            }
            "view.fontSmaller" => {
                self.prefs.smaller_text();
                self.commit_prefs(w, cx);
            }
            "view.fontReset" => {
                self.prefs.reset_text();
                self.commit_prefs(w, cx);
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
                self.commit_prefs(w, cx);
            }
            "text.tab" => self.replace(None, "\t"),
            "text.tabBack" => {}
            "minimize" => w.minimize_window(),
            "close" => w.remove_window(),
            "quit" => cx.quit(),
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

        // Keybinding recorder in Settings > Shortcuts.
        if self.settings_open
            && let Some(target_cmd) = self.settings_state.recording_command.clone()
        {
            if k == "escape" {
                self.settings_state.recording_command = None;
            } else if let Some(chord) = keystroke_to_chord(&e.keystroke) {
                match self.prefs.keybindings.set_replacing(&target_cmd, &[&chord]) {
                    Ok(()) => {
                        self.settings_state.recording_command = None;
                        self.commit_prefs(w, cx);
                    }
                    Err(err) => {
                        self.message = err.to_string();
                    }
                }
            }
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Command Palette keyboard search & selection.
        if self.palette_open {
            match k {
                "escape" => self.palette_open = false,
                "down" => {
                    let count = panels::filtered_commands(&self.palette_state.query).len();
                    if count > 0 {
                        self.palette_state.selected_index =
                            (self.palette_state.selected_index + 1) % count;
                    }
                }
                "up" => {
                    let count = panels::filtered_commands(&self.palette_state.query).len();
                    if count > 0 {
                        self.palette_state.selected_index =
                            if self.palette_state.selected_index == 0 {
                                count - 1
                            } else {
                                self.palette_state.selected_index - 1
                            };
                    }
                }
                "enter" => {
                    let cmds = panels::filtered_commands(&self.palette_state.query);
                    if let Some(def) = cmds.get(self.palette_state.selected_index) {
                        let cmd = def.command.to_string();
                        self.palette_open = false;
                        self.run_command(&cmd, w, cx);
                    }
                }
                "backspace" => {
                    self.palette_state.query.pop();
                    self.palette_state.selected_index = 0;
                }
                _ if !m.platform && !m.control && !m.alt => {
                    if let Some(ch) = e.keystroke.key_char.as_deref() {
                        self.palette_state.query.push_str(ch);
                        self.palette_state.selected_index = 0;
                    }
                }
                _ => {}
            }
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Inline Link Popover keyboard input.
        if self.link_open {
            match k {
                "escape" => self.link_open = false,
                "enter" => {
                    let url = self.link_state.url.clone();
                    self.handle_panel_action(PanelAction::SetLink(url), w, cx);
                }
                "backspace" => {
                    self.link_state.url.pop();
                    self.link_state.error = None;
                }
                _ if !m.platform && !m.control && !m.alt => {
                    if let Some(ch) = e.keystroke.key_char.as_deref() {
                        self.link_state.url.push_str(ch);
                        self.link_state.error = None;
                    }
                }
                _ => {}
            }
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        if k == "escape"
            && (self.shortcuts_open
                || self.settings_open
                || self.source_open
                || self.share_open
                || self.context_menu.is_some())
        {
            self.close_overlays();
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
            && self.run_command(&command, w, cx)
        {
            self.hover = None;
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Vim mode keys routed through `key_with_layout` for wrapped-line j/k, gj/gk, Ctrl+D/U.
        if self.doc.vim_mode() != VimMode::Off {
            let vim_chord = keystroke_to_vim_chord(&e.keystroke);
            let is_escape_from_insert =
                self.doc.vim_mode() == VimMode::Insert && vim_chord == "Escape";
            if self.doc.vim_mode() != VimMode::Insert || is_escape_from_insert {
                let block_starts: Vec<(usize, String)> = self
                    .doc
                    .lines()
                    .into_iter()
                    .map(|l| (l.range.start, self.doc.text()[l.range].to_string()))
                    .collect();
                let half_page = (f32::from(w.viewport_size().height) * 0.5
                    / self.prefs.line_height().max(12.0))
                .round()
                .max(1.0) as usize;
                let mut layout = GpuiVimLayout {
                    rows: &self.rows,
                    block_starts,
                    half_page,
                    wrapped_jk: self.prefs.vim_wrapped_lines,
                    char_width: self.prefs.font_size * 0.6,
                };
                if self.doc.key_with_layout(&vim_chord, &mut layout) {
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

        let on_action: PanelCallback = {
            let page = page.clone();
            Arc::new(move |action: PanelAction, w: &mut Window, cx: &mut App| {
                page.update(cx, |this, cx| this.handle_panel_action(action, w, cx));
            })
        };

        let bg =
            palette.bg_hsla_translucent(self.prefs.translucent, self.prefs.translucent_strength);

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(bg)
            // Native macOS menu bar action dispatch.
            .on_action(cx.listener(|this, _: &menubar::AboutApp, _, cx| {
                this.message = "Thought Box RS 0.1.0 (Rust + GPUI)".into();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::CheckForUpdates, w, cx| {
                this.handle_panel_action(PanelAction::CheckUpdatesNow, w, cx);
                this.settings_open = true;
                this.settings_state.tab = SettingsTab::General;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::OpenSettings, w, cx| {
                this.run_command("settings", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::NewWindow, w, cx| {
                this.run_command("new", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::OpenFile, w, cx| {
                this.run_command("open", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::CloseWindow, w, cx| {
                this.run_command("close", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::SaveFile, w, cx| {
                this.run_command("save", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::SaveFileAs, w, cx| {
                this.run_command("save-as", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostTwitter, w, cx| {
                this.run_command("post", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostThreads, w, cx| {
                this.run_command("post.threads", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostLinkedIn, w, cx| {
                this.run_command("post.linkedin", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ExportObsidian, w, cx| {
                this.run_command("export.obsidian", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::UndoAction, w, cx| {
                this.run_command("undo", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::RedoAction, w, cx| {
                this.run_command("redo", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::CutAction, _, cx| {
                let s = this.doc.text();
                let r = this.doc.selection();
                cx.write_to_clipboard(ClipboardItem::new_string(s[r].into()));
                this.replace(None, "");
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::CopyAction, _, cx| {
                let s = this.doc.text();
                let r = this.doc.selection();
                cx.write_to_clipboard(ClipboardItem::new_string(s[r].into()));
            }))
            .on_action(cx.listener(|this, _: &menubar::PasteAction, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    this.doc.paste(&text);
                    this.after_edit();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &menubar::SelectAllAction, _, cx| {
                this.doc.select_all();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleBold, w, cx| {
                this.run_command("bold", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleItalic, w, cx| {
                this.run_command("italic", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleUnderline, w, cx| {
                this.run_command("underline", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleCode, w, cx| {
                this.run_command("code", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::EditLink, w, cx| {
                this.run_command("link", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading1, w, cx| {
                this.run_command("heading.1", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading2, w, cx| {
                this.run_command("heading.2", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading3, w, cx| {
                this.run_command("heading.3", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleCodeBlock, w, cx| {
                this.run_command("codeblock", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleQuote, w, cx| {
                this.run_command("quote", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleBulletList, w, cx| {
                this.run_command("list.bullet", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleNumberedList, w, cx| {
                this.run_command("list.number", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::TogglePalette, w, cx| {
                this.run_command("palette", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleReadMode, w, cx| {
                this.run_command("read", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleAlternates, w, cx| {
                this.run_command("alternates", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleOverflow, w, cx| {
                this.run_command("overflow", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleReview, w, cx| {
                this.run_command("review", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleSource, w, cx| {
                this.run_command("source", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontLarger, w, cx| {
                this.run_command("view.fontLarger", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontSmaller, w, cx| {
                this.run_command("view.fontSmaller", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontReset, w, cx| {
                this.run_command("view.fontReset", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleVim, w, cx| {
                this.run_command("vim.toggle", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleTranslucent, w, cx| {
                this.handle_panel_action(PanelAction::ToggleTranslucent, w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleAlternatives, w, cx| {
                this.run_command("alternatives", w, cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &menubar::TriggerAiAlternatives, w, cx| {
                    this.run_command("ai-alternatives", w, cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &menubar::ToggleGhost, w, cx| {
                this.run_command("ghost", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::StashOverflow, w, cx| {
                this.run_command("stash", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleLab, w, cx| {
                this.run_command("lab", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::MinimizeWindow, w, cx| {
                this.run_command("minimize", w, cx);
            }))
            .on_action(cx.listener(|_, _: &menubar::ZoomWindow, w, _| {
                w.zoom_window();
            }))
            .on_action(cx.listener(|_, _: &menubar::BringAllToFront, _, cx| {
                cx.activate(true);
            }))
            .on_action(cx.listener(|this, _: &menubar::ShowShortcuts, w, cx| {
                this.run_command("shortcuts", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ShowWelcome, _, cx| {
                open_document_window(this.app.clone(), None, true, cx);
            }))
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
                            this.context_menu = None;
                            let i = this.hit(e.position);
                            this.go(i, e.modifiers.shift);
                            this.anchor.get_or_insert(i);
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &MouseDownEvent, w, cx| {
                            this.focus.focus(w, cx);
                            let i = this.hit(e.position);
                            if this.doc.selection().is_empty() {
                                this.go(i, false);
                            }
                            let sel = this.doc.selection();
                            let has_sel = !sel.is_empty();
                            let is_ghosted = this
                                .doc
                                .spans()
                                .into_iter()
                                .any(|s| s.ghost && s.range.start <= i && i < s.range.end);
                            this.context_menu = Some(ContextMenuState {
                                x: f32::from(e.position.x),
                                y: f32::from(e.position.y),
                                target_label: this.doc.target().map(|_| "Selection".to_string()),
                                has_target: this.doc.target().is_some(),
                                is_ghosted,
                                can_ghost: has_sel || is_ghosted,
                                can_stash: has_sel,
                            });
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
                    .w(px(160.0))
                    .h(px(28.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            this.run_command("read", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("shortcuts", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("save", w, cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(chrome::OPEN_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                this.run_command("open", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("lab", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("alternates", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("review", w, cx);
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
                            cx.listener(|this, _, w, cx| {
                                this.run_command("overflow", w, cx);
                                cx.notify();
                            }),
                        ),
                );
        }

        // Interactive sidebars and overlays via `panels::*_view`.
        if self.panel_open {
            root = root.child(panels::alternatives_view(
                &palette,
                &self.prefs,
                &self.doc,
                &self.alts_state,
                on_action.clone(),
            ));
        } else if self.overflow_open {
            root = root.child(panels::overflow_view(
                &palette,
                &self.prefs,
                &self.doc,
                self.selected_overflow,
                on_action.clone(),
            ));
        } else if self.review_open {
            root = root.child(panels::review_view(
                &palette,
                &self.prefs,
                &reviews,
                active_review_id.as_deref(),
                on_action.clone(),
            ));
        }

        if self.lab_open {
            if self.lab_state.walk_index.is_some() {
                root = root.child(panels::lab_walk_card_view(
                    &palette,
                    &self.prefs,
                    &self.lab_state,
                    on_action.clone(),
                ));
            } else {
                root = root.child(panels::lab_bar_view(
                    &palette,
                    &self.prefs,
                    &self.lab_state,
                    on_action.clone(),
                ));
            }
        }
        if self.palette_open {
            root = root.child(panels::command_palette_view(
                &palette,
                &self.prefs,
                &self.palette_state,
                on_action.clone(),
            ));
        }
        if self.shortcuts_open {
            root = root.child(panels::shortcuts_card_view(
                &palette,
                &self.prefs,
                on_action.clone(),
            ));
        }
        if self.settings_open {
            root = root.child(panels::settings_view(
                &palette,
                &self.prefs,
                &self.settings_state,
                on_action.clone(),
            ));
        }
        if self.source_open {
            root = root.child(panels::source_overlay_view(
                &palette,
                &self.prefs,
                &self.doc,
                &self.source_state,
                on_action.clone(),
            ));
        }
        if self.share_open {
            root = root.child(panels::share_popover_view(
                &palette,
                &self.prefs,
                on_action.clone(),
            ));
        }
        if self.link_open {
            root = root.child(panels::link_popover_view(
                &palette,
                &self.prefs,
                &self.link_state,
                on_action.clone(),
            ));
        }
        if let Some(menu) = &self.context_menu {
            root = root.child(panels::context_menu_view(
                &palette,
                &self.prefs,
                menu,
                on_action,
            ));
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

fn open_document_window(app: SharedApp, path: Option<PathBuf>, force_welcome: bool, cx: &mut App) {
    let loaded_prefs = app.prefs.lock().map(|g| g.clone()).unwrap_or_default();
    let (store, recovered) = match storage::Storage::open(path.clone(), app.support_dir.clone()) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("storage open failed: {err}");
            return;
        }
    };
    let mut doc = if force_welcome {
        Editor::decode(include_str!("welcome.md"))
    } else {
        match recovered {
            Some(text) => Editor::decode(&text),
            None if path.is_some() => Editor::new(String::new()),
            None => Editor::new(String::new()),
        }
    };
    if loaded_prefs.vim_mode {
        doc.set_vim(true);
    }
    let window_id = {
        let mut ws = app.workspace.lock().expect("workspace lock");
        ws.open(path, doc.clone())
    };
    let bounds = Bounds::centered(
        None,
        size(px(chrome::REF_WINDOW_WIDTH), px(chrome::REF_WINDOW_HEIGHT)),
        cx,
    );
    let bg_appearance = if loaded_prefs.translucent {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };
    let _ = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: bg_appearance,
            show: true,
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        move |w, cx| {
            let entity = cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(w, cx);
                let page = Page {
                    app: app.clone(),
                    doc,
                    storage: store,
                    prefs: loaded_prefs.clone(),
                    window_id,
                    focus,
                    rows: Vec::new(),
                    cached_reviews: Vec::new(),
                    cached_active_review: None,
                    mark: None,
                    anchor: None,
                    hover: None,
                    offset: 0.0,
                    limit: 0.0,
                    read: false,
                    alternates_on: true,
                    panel_open: false,
                    overflow_open: false,
                    review_open: false,
                    lab_open: false,
                    lab_scanning: false,
                    lab_suggestions: Vec::new(),
                    lab_state: LabState::default(),
                    alts_state: AlternativesPanelState::default(),
                    selected_overflow: None,
                    palette_open: false,
                    palette_state: CommandPaletteState::default(),
                    shortcuts_open: false,
                    settings_open: false,
                    settings_state: SettingsState {
                        sound_enabled: loaded_prefs.sound,
                        ai_provider: loaded_prefs.ai_provider.clone(),
                        ai_model: loaded_prefs.ai_model.clone(),
                        ai_endpoint: loaded_prefs.ai_endpoint.clone(),
                        ..SettingsState::default()
                    },
                    source_open: false,
                    source_state: SourceOverlayState::default(),
                    share_open: false,
                    link_open: false,
                    link_state: LinkPopoverState::default(),
                    context_menu: None,
                    sound: if app.is_smoke {
                        sound::Sound::silent()
                    } else {
                        sound::Sound::new(loaded_prefs.sound)
                    },
                    tone: sound::ToneSession::new(),
                    caret: true,
                    message: String::new(),
                };
                page.sync_workspace();
                page
            });
            if let Ok(mut list) = app.windows.lock() {
                list.push(entity.downgrade());
            }
            entity
        },
    );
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
    if let Some(sw) = opts.sidebar_width {
        loaded_prefs.sidebar_width = sw;
        loaded_prefs.sanitize();
    }
    if opts.translucent {
        loaded_prefs.translucent = true;
    }
    if opts.vim.is_some() {
        loaded_prefs.vim_mode = true;
    }

    let (store, recovered) = storage::Storage::open(opts.file.clone(), support_dir.clone())
        .unwrap_or_else(|e| {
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

    let shared_app = SharedApp {
        prefs: Arc::new(Mutex::new(loaded_prefs.clone())),
        prefs_path,
        workspace: Arc::clone(&workspace),
        windows: Arc::new(Mutex::new(Vec::new())),
        support_dir,
        is_smoke,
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
    let initial_read =
        !opts.edit && opts.panel.is_none() && opts.lab_mode.is_none() && !opts.lab_scan;
    let initial_panel = opts.panel;
    let initial_settings_tab = opts.settings_tab.unwrap_or(SettingsTab::General);
    let initial_lab = opts.lab_mode;
    let initial_scan = opts.lab_scan;
    let initial_walk = opts.lab_walk;
    let initial_caret = !opts.no_caret;
    let bg_appearance = if loaded_prefs.translucent {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };

    gpui_platform::application().run(move |cx| {
        paint::fonts(cx);
        if smoke_out.is_none() {
            menubar::install(cx);
        }
        let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_background: bg_appearance,
                    show: smoke_out.is_none(),
                    titlebar: Some(TitlebarOptions {
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |w, cx| {
                    let entity = cx.new(|cx| {
                        let focus = cx.focus_handle();
                        focus.focus(w, cx);
                        let lab_open = initial_lab.is_some()
                            || initial_scan
                            || matches!(initial_panel.as_deref(), Some("lab"));
                        let lab_mode = initial_lab.unwrap_or_else(|| "trim".to_string());
                        let mut page = Page {
                            app: shared_app.clone(),
                            doc,
                            storage: store,
                            prefs: loaded_prefs.clone(),
                            window_id,
                            focus,
                            rows: Vec::new(),
                            cached_reviews: Vec::new(),
                            cached_active_review: None,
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
                            lab_open,
                            lab_scanning: initial_scan,
                            lab_suggestions: Vec::new(),
                            lab_state: LabState {
                                mode: lab_mode,
                                trim_percent: studio::DEFAULT_TRIM_PERCENT,
                                scanning: initial_scan,
                                ..LabState::default()
                            },
                            alts_state: AlternativesPanelState::default(),
                            selected_overflow: None,
                            palette_open: matches!(initial_panel.as_deref(), Some("palette")),
                            palette_state: CommandPaletteState::default(),
                            shortcuts_open: matches!(initial_panel.as_deref(), Some("shortcuts")),
                            settings_open: matches!(initial_panel.as_deref(), Some("settings")),
                            settings_state: SettingsState {
                                tab: initial_settings_tab,
                                sound_enabled: loaded_prefs.sound,
                                ai_provider: loaded_prefs.ai_provider.clone(),
                                ai_model: loaded_prefs.ai_model.clone(),
                                ai_endpoint: loaded_prefs.ai_endpoint.clone(),
                                ..SettingsState::default()
                            },
                            source_open: matches!(initial_panel.as_deref(), Some("source")),
                            source_state: SourceOverlayState::default(),
                            share_open: matches!(initial_panel.as_deref(), Some("share")),
                            link_open: matches!(initial_panel.as_deref(), Some("link")),
                            link_state: LinkPopoverState {
                                url: "https://thoughtbox.app".to_string(),
                                has_existing_link: true,
                                x: 360.0,
                                y: 260.0,
                                error: None,
                            },
                            context_menu: matches!(initial_panel.as_deref(), Some("context")).then(
                                || ContextMenuState {
                                    x: 420.0,
                                    y: 280.0,
                                    target_label: Some("workbench".to_string()),
                                    has_target: true,
                                    is_ghosted: false,
                                    can_ghost: true,
                                    can_stash: true,
                                },
                            ),
                            sound: if shared_app.is_smoke {
                                sound::Sound::silent()
                            } else {
                                sound::Sound::new(loaded_prefs.sound)
                            },
                            tone: sound::ToneSession::new(),
                            caret: initial_caret,
                            message: String::new(),
                        };
                        if page.lab_open && !page.lab_scanning {
                            page.refresh_lab();
                            if initial_walk && !page.lab_suggestions.is_empty() {
                                page.lab_state.walk_index = Some(0);
                            }
                        }
                        page.sync_workspace();
                        page
                    });
                    if let Ok(mut list) = shared_app.windows.lock() {
                        list.push(entity.downgrade());
                    }
                    entity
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
