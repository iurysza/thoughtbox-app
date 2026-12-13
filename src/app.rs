//! Application entrypoints: hermetic GPUI test harness (`init`, `open_window`) and
//! the desktop CLI launcher (`run_cli`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use editor::Editor;
use gpui::*;

use crate::chrome;
use crate::control;
use crate::control::server::{QuitHandle, Server};
use crate::control::workspace::{SystemEntropy, Workspace as ControlWorkspace};
use crate::editor_view;
use crate::menubar;
use crate::prefs::{self, Prefs};
use crate::storage;
use crate::text_field;
use crate::ui::settings::{self, Section};
use crate::window_init::{self, WindowInit};
use crate::workspace::{AppWindow, Workspace};

/// Configuration for opening a hermetic in-memory Thought Box window (no disk, network, or sound).
pub struct Launch {
    pub markdown: String,
    pub prefs: Prefs,
    pub size: Size<Pixels>,
}

/// Registers bundled writing fonts and focus-scoped keymaps. Idempotent.
/// Performs no disk, network, or audio side effects.
pub fn init(cx: &mut App) {
    editor_view::load_fonts(cx);
    editor_view::keymap::bind_keys(cx);
    text_field::bind_keys(cx);
    settings::bind_keys(cx);
    crate::ui::link::bind_keys(cx);
}

/// Opens a hermetic in-memory document window for headless GPUI E2E tests.
pub fn open_window(cx: &mut App, launch: Launch) -> gpui::Result<WindowHandle<Workspace>> {
    let workspace = Arc::new(Mutex::new(ControlWorkspace::new(Box::new(
        SystemEntropy::default(),
    ))));
    let shared = SharedApp {
        prefs: Arc::new(Mutex::new(launch.prefs.clone())),
        workspace,
        windows: Arc::new(Mutex::new(Vec::new())),
        support_dir: std::env::temp_dir(),
        is_smoke: false,
        effects: EffectsPort::hermetic(),
    };
    open_hermetic(cx, shared, launch.markdown, launch.size)
}

fn open_hermetic(
    cx: &mut App,
    shared: SharedApp,
    markdown: String,
    extent: Size<Pixels>,
) -> gpui::Result<WindowHandle<Workspace>> {
    let loaded_prefs = shared
        .prefs
        .lock()
        .map(|prefs| prefs.clone())
        .unwrap_or_default();
    let mut doc = Editor::decode(&markdown);
    doc.set_vim(loaded_prefs.vim_mode);
    let window_id = shared
        .workspace
        .lock()
        .map(|mut ws| ws.open(None, doc.clone()))
        .unwrap_or_else(|_| "test-window".to_owned());
    let window_background = if loaded_prefs.translucent {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };
    let bounds = Bounds::new(point(px(0.0), px(0.0)), extent);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background,
            show: false,
            ..Default::default()
        },
        move |w, cx| {
            let entity = window_init::build_app_window(
                WindowInit {
                    app: shared.clone(),
                    doc,
                    store: None,
                    loaded_prefs,
                    window_id,
                    initial_read: false,
                    initial_panel: None,
                    initial_palette_query: None,
                    initial_lab: None,
                    initial_scan: false,
                    initial_scan_progress: None,
                    initial_walk: false,
                    initial_caret: true,
                },
                w,
                cx,
            );
            if let Ok(mut list) = shared.windows.lock() {
                list.push(entity.downgrade());
            }
            entity
        },
    )
}

#[cfg(feature = "test-support")]
pub mod test_support {
    use crate::prefs::Prefs;
    pub use crate::ui::settings::SettingsSnapshot;
    use gpui::{AnyWindowHandle, App, EntityInputHandler, Pixels, Size, Window, WindowHandle};

    pub fn settings_window(cx: &App) -> Option<AnyWindowHandle> {
        cx.windows().into_iter().find(|handle| {
            handle
                .downcast::<crate::ui::settings::SettingsWindow>()
                .is_some()
        })
    }

    pub fn settings_snapshot(handle: AnyWindowHandle, cx: &mut App) -> Option<SettingsSnapshot> {
        handle
            .downcast::<crate::ui::settings::SettingsWindow>()?
            .update(cx, |view, w, cx| view.snapshot(w, cx))
            .ok()
    }

    /// Opens another in-memory document in the same preference-sharing session.
    pub fn open_sibling(
        origin: WindowHandle<Workspace>,
        markdown: String,
        size: Size<Pixels>,
        cx: &mut App,
    ) -> gpui::Result<WindowHandle<Workspace>> {
        let shared = origin.update(cx, |view, _, _| view.app.clone())?;
        super::open_hermetic(cx, shared, markdown, size)
    }

    /// Reads the prefs the editor actually received, not the shared copy.
    pub fn workspace_prefs(ws: &Workspace) -> Prefs {
        ws.prefs.clone()
    }

    use crate::workspace::Workspace;

    /// OS-boundary side effect intercepted and recorded when running a hermetic test window.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum OutsideEffect {
        OpenUrl(String),
        WriteClipboard(String),
        ExportFile { ext: String, name: Option<String> },
        PlaySound(String),
        WritePrefs,
        CheckUpdates,
        PromptSave,
        PromptOpen,
        AiRequest(String),
    }

    /// Plain-data review item seed for headless GPUI E2E tests.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct SeedReview {
        pub quote: Option<String>,
        pub replace: Option<String>,
        pub body: String,
        pub author: Option<String>,
    }

    /// Returns all outside effects recorded by a hermetic window without touching the host OS.
    pub fn recorded_effects(ws: &Workspace, _cx: &App) -> Vec<OutsideEffect> {
        ws.app.effects.recorded_effects()
    }

    /// Seeds only the test window's clipboard, without recording an outbound write.
    pub fn set_clipboard_text(ws: &mut Workspace, text: &str, _cx: &mut App) {
        if let super::EffectsPort::Hermetic { clipboard, .. } = &ws.app.effects {
            *clipboard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = text.to_owned();
        }
    }

    /// Delivers a synthetic AI alternative suggestion into the active Alternatives group,
    /// finishing `AltPanelPhase::AskingAi` and starting the 160 ms AI row-arrive tween.
    pub fn deliver_ai_suggestion(
        ws: &mut Workspace,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        ws.deliver_ai_suggestion_text(text, cx);
        window.refresh();
    }

    /// Seeds review items into the workspace control store and syncs the Review sidebar
    /// (triggering the 160 ms review-card-arrive tween when Review is already open).
    pub fn seed_reviews(
        ws: &mut Workspace,
        items: Vec<SeedReview>,
        window: &mut Window,
        cx: &mut App,
    ) {
        ws.seed_review_items(items, cx);
        window.refresh();
    }

    /// Overflow scratchpad scroll offset (positive = scrolled down) and its max.
    pub fn overflow_scroll(ws: &Workspace, cx: &App) -> (f32, f32) {
        let p = ws.overflow_panel.read(cx);
        (
            -f32::from(p.scroll.offset().y),
            f32::from(p.scroll.max_offset().y),
        )
    }

    /// Painted caret top (window y) and the editor list viewport `(top, height)`.
    pub fn editor_caret_geometry(ws: &Workspace, cx: &App) -> Option<(f32, f32, f32)> {
        let ed = ws.editor.read(cx);
        let caret = ed.caret_window_position()?;
        let (top, h) = ed.viewport_top_and_height();
        Some((f32::from(caret.y), top, h))
    }

    /// Returns the editor's active hover cursor style (`PointingHand` over links, else `IBeam`).
    pub fn editor_cursor_style(ws: &Workspace, cx: &App) -> gpui::CursorStyle {
        ws.editor.read(cx).cursor_style()
    }

    /// Returns window-space bounds covering document byte `range` in the editor layout cache.
    pub fn editor_text_bounds(
        ws: &Workspace,
        range: std::ops::Range<usize>,
        cx: &App,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        ws.editor.read(cx).text_bounds(range)
    }

    /// Sets sidebar width (`Default` 280 px vs `Wide` 364 px), triggering the 180 ms width tween.
    pub fn set_sidebar_width(ws: &mut Workspace, wide: bool, window: &mut Window, cx: &mut App) {
        let next_w = if wide {
            crate::prefs::SIDEBAR_WIDTHS[1]
        } else {
            crate::prefs::SIDEBAR_WIDTHS[0]
        };
        ws.prefs.sidebar_width = next_w;
        ws.sync_sidebar_props(cx);
        window.refresh();
    }

    /// Drives real IME preedit (`replace_and_mark_text_in_range`) on the focused input handler.
    pub fn ime_mark(ws: &Workspace, preedit: &str, window: &mut Window, cx: &mut App) {
        let alt_field = ws.alternatives_panel.read(cx).field();
        let overflow_field = ws.overflow_panel.read(cx).field();
        if ws.palette_field.read(cx).focus_handle().is_focused(window) {
            ws.palette_field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else if ws.link_field.read(cx).focus_handle().is_focused(window) {
            ws.link_field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else if alt_field.read(cx).focus_handle().is_focused(window) {
            alt_field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else if overflow_field.read(cx).focus_handle().is_focused(window) {
            overflow_field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else {
            ws.editor
                .update(cx, |ed, cx| ed.simulate_ime_mark(preedit, window, cx));
        }
    }

    /// Drives real IME commit (`replace_text_in_range`) on the focused input handler.
    pub fn ime_commit(ws: &Workspace, text: &str, window: &mut Window, cx: &mut App) {
        let alt_field = ws.alternatives_panel.read(cx).field();
        let overflow_field = ws.overflow_panel.read(cx).field();
        if ws.palette_field.read(cx).focus_handle().is_focused(window) {
            ws.palette_field
                .update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        } else if ws.link_field.read(cx).focus_handle().is_focused(window) {
            ws.link_field
                .update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        } else if alt_field.read(cx).focus_handle().is_focused(window) {
            alt_field.update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        } else if overflow_field.read(cx).focus_handle().is_focused(window) {
            overflow_field.update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        } else {
            ws.editor
                .update(cx, |ed, cx| ed.simulate_ime_commit(text, window, cx));
        }
    }

    /// Starts a Lab pass as the menu would (hermetic: it waits in `Reading`).
    pub fn start_lab(
        ws: &mut Workspace,
        kind: crate::lab::LabKind,
        window: &mut Window,
        cx: &mut gpui::Context<Workspace>,
    ) {
        ws.start_lab(kind, None, window, cx);
    }

    /// Delivers the offline model's suggestions for the pass in `Reading`.
    pub fn deliver_offline_lab(ws: &mut Workspace, cx: &mut gpui::Context<Workspace>) {
        let Some(kind) = ws.ui.lab.kind() else {
            return;
        };
        let text = ws.editor.read(cx).doc().text().to_string();
        let found = crate::lab::offline_suggestions(&text, kind, None);
        ws.deliver_lab(found, cx);
    }

    /// Runs a Lab card button (Walk, Ghost all, Done…) as a click would.
    pub fn lab_card_action(
        ws: &mut Workspace,
        kind: crate::lab::CardActionKind,
        window: &mut Window,
        cx: &mut gpui::Context<Workspace>,
    ) {
        ws.lab_card_action(kind, window, cx);
    }

    /// Shows a status message as any command would.
    pub fn set_status_message(ws: &mut Workspace, text: &str, cx: &mut gpui::Context<Workspace>) {
        ws.message = text.to_string();
        cx.notify();
    }

    /// Window bounds of the current walkthrough mark, from the painted text layout.
    pub fn lab_current_mark_bounds(ws: &Workspace, cx: &App) -> Option<gpui::Bounds<Pixels>> {
        let crate::state::LabPhase::Walking { proposal, step } = &ws.ui.lab else {
            return None;
        };
        let range = proposal.items.get(*step)?.suggestion.range.clone();
        ws.editor.read(cx).text_bounds(range)
    }

    /// Current Lab scan choreography state (for interactive animation lifecycle tests).
    pub fn lab_scan_state(ws: &Workspace, cx: &App) -> crate::lab::ScanState {
        ws.editor.read(cx).lab_scan_state()
    }

    /// Most recently measured laid-out text vertical bounds inside the editor viewport.
    pub fn lab_text_bounds(ws: &Workspace, cx: &App) -> Option<crate::lab::ScanTextBounds> {
        ws.editor.read(cx).last_text_bounds()
    }

    /// First painted window-space rectangle of Lab item `idx` (Proposal or Walking).
    pub fn lab_mark_bounds(ws: &Workspace, idx: usize, cx: &App) -> Option<gpui::Bounds<Pixels>> {
        let proposal = ws.ui.lab.proposal()?;
        let range = proposal.items.get(idx)?.suggestion.range.clone();
        ws.editor.read(cx).range_rects(range).into_iter().next()
    }
}

mod effects;
pub(crate) use effects::EffectsPort;

#[derive(Clone)]
pub(crate) struct SharedApp {
    pub(crate) prefs: Arc<Mutex<prefs::Prefs>>,
    pub(crate) workspace: Arc<Mutex<ControlWorkspace>>,
    pub(crate) windows: Arc<Mutex<Vec<WeakEntity<AppWindow>>>>,
    pub(crate) support_dir: PathBuf,
    pub(crate) is_smoke: bool,
    pub(crate) effects: EffectsPort,
}

impl SharedApp {
    pub(crate) fn is_live(&self) -> bool {
        matches!(self.effects, EffectsPort::Live { .. })
    }

    pub(crate) fn follow_system_look(&self, appearance: WindowAppearance, cx: &mut App) {
        let Ok(mut next) = self.prefs.lock().map(|prefs| prefs.clone()) else {
            return;
        };
        if next.appearance != prefs::Appearance::System {
            return;
        }
        let previous = next.theme.clone();
        next.apply_system_look(matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        if next.theme != previous {
            self.apply_prefs(None, &next, cx);
        }
    }

    pub(crate) fn save_prefs(&self, updated: &prefs::Prefs) {
        if let Ok(mut guard) = self.prefs.lock() {
            *guard = updated.clone();
        }
        self.effects.write_prefs(&updated.to_json());
    }

    pub(crate) fn sync_all_windows(&self, origin: EntityId, updated: &prefs::Prefs, cx: &mut App) {
        let keys_changed = self
            .prefs
            .lock()
            .is_ok_and(|prefs| prefs.keybindings != updated.keybindings);
        if self.is_live()
            && keys_changed
            && let Err(err) = settings::key_file::save(&self.support_dir, &updated.keybindings)
        {
            eprintln!("thoughtbox: failed to write keybindings: {err}");
        }
        self.apply_prefs(Some(origin), updated, cx);
    }

    pub(crate) fn apply_prefs(
        &self,
        origin: Option<EntityId>,
        updated: &prefs::Prefs,
        cx: &mut App,
    ) {
        self.save_prefs(updated);
        let live: Vec<Entity<AppWindow>> = self
            .windows
            .lock()
            .map(|mut list| {
                list.retain(|w| w.upgrade().is_some());
                list.iter().filter_map(WeakEntity::upgrade).collect()
            })
            .unwrap_or_default();
        for entity in live {
            if Some(entity.entity_id()) == origin {
                continue;
            }
            entity.update(cx, |win, cx| {
                win.apply_shared_prefs(updated, cx);
                win.sync_workspace(cx);
                cx.notify();
            });
        }
        settings::refresh(cx);
    }
}

pub(crate) fn keystroke_to_chord(ks: &Keystroke) -> Option<String> {
    let key = match ks.key.as_str() {
        "enter" | "return" => "Return",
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

pub(crate) fn open_document_window(
    app: SharedApp,
    path: Option<PathBuf>,
    force_welcome: bool,
    cx: &mut App,
) {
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
            None => Editor::new(String::new()),
        }
    };
    if loaded_prefs.vim_mode {
        doc.set_vim(true);
    }
    let Ok(mut ws) = app.workspace.lock() else {
        return;
    };
    let window_id = ws.open(path, doc.clone());
    drop(ws);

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
            let entity = window_init::build_app_window(
                WindowInit {
                    app: app.clone(),
                    doc,
                    store: Some(store),
                    loaded_prefs: loaded_prefs.clone(),
                    window_id,
                    initial_read: loaded_prefs.read_mode,
                    initial_panel: None,
                    initial_palette_query: None,
                    initial_lab: None,
                    initial_scan: false,
                    initial_scan_progress: None,
                    initial_walk: false,
                    initial_caret: true,
                },
                w,
                cx,
            );
            if let Ok(mut list) = app.windows.lock() {
                list.push(entity.downgrade());
            }
            entity
        },
    );
}

/// Typed CLI selection target for deterministic `--smoke` captures (`--select`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum SmokeSelection {
    /// `--select <block>:<start>..<end_block>:<end>` (character offsets in 0-based non-blank blocks).
    Range {
        start_block: usize,
        start_char: usize,
        end_block: usize,
        end_char: usize,
    },
    /// `--select block:<index>` (whole-paragraph selection with block frame + rail).
    WholeBlock(usize),
}

fn parse_smoke_selection(raw: &str) -> Option<SmokeSelection> {
    if let Some(rest) = raw.strip_prefix("block:") {
        return rest.parse::<usize>().ok().map(SmokeSelection::WholeBlock);
    }
    let (lhs, rhs) = raw.split_once("..")?;
    let (sb, sc) = lhs.split_once(':')?;
    let (eb, ec) = rhs.split_once(':')?;
    Some(SmokeSelection::Range {
        start_block: sb.parse().ok()?,
        start_char: sc.parse().ok()?,
        end_block: eb.parse().ok()?,
        end_char: ec.parse().ok()?,
    })
}

fn apply_smoke_selection(doc: &mut Editor, sel: &SmokeSelection) {
    let content_lines: Vec<_> = doc
        .lines()
        .into_iter()
        .filter(|l| l.kind != editor::LineKind::Blank)
        .collect();
    let text = doc.text().to_string();
    let char_to_byte = |block_range: &std::ops::Range<usize>, ch: usize| -> usize {
        let slice = &text[block_range.clone()];
        slice
            .char_indices()
            .nth(ch)
            .map_or(block_range.end, |(rel, _)| block_range.start + rel)
    };
    match sel {
        SmokeSelection::WholeBlock(idx) => {
            if let Some(line) = content_lines.get(*idx) {
                doc.select(line.range.clone());
            }
        }
        SmokeSelection::Range {
            start_block,
            start_char,
            end_block,
            end_char,
        } => {
            if let (Some(s_line), Some(e_line)) = (
                content_lines.get(*start_block),
                content_lines.get(*end_block),
            ) {
                let start = char_to_byte(&s_line.range, *start_char);
                let end = char_to_byte(&e_line.range, *end_char);
                doc.select(start..end);
            }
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
    palette_query: Option<String>,
    select: Option<SmokeSelection>,
    settings_tab: Option<Section>,
    vim: Option<String>,
    lab_mode: Option<String>,
    lab_scan: bool,
    scan_progress: Option<f32>,
    scan_reveal: Option<f32>,
    scan_style: Option<prefs::ScanStyle>,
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
            palette_query: None,
            select: None,
            settings_tab: None,
            vim: None,
            lab_mode: None,
            lab_scan: false,
            scan_progress: None,
            scan_reveal: None,
            scan_style: None,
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

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> String {
    match args.next() {
        Some(v) => v,
        None => {
            eprintln!("Missing value after {flag}");
            std::process::exit(2);
        }
    }
}

fn parse_f32_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> f32 {
    let raw = next_arg(args, flag);
    match raw.parse::<f32>() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("Invalid {flag} value {raw:?}: {err}");
            std::process::exit(2);
        }
    }
}

fn parse_args() -> LaunchOptions {
    let mut opts = LaunchOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => opts.smoke = Some(PathBuf::from(next_arg(&mut args, "--smoke"))),
            "--socket" => opts.socket = Some(PathBuf::from(next_arg(&mut args, "--socket"))),
            "--size" => {
                let raw = next_arg(&mut args, "--size");
                let Some(parsed) = parse_size(&raw) else {
                    eprintln!("Invalid --size WxH: {raw:?}");
                    std::process::exit(2);
                };
                opts.size = parsed;
            }
            "--output-size" => {
                let raw = next_arg(&mut args, "--output-size");
                let Some((w, h)) = parse_size(&raw) else {
                    eprintln!("Invalid --output-size WxH: {raw:?}");
                    std::process::exit(2);
                };
                opts.output_size = Some((w as u32, h as u32));
            }
            "--edit" => opts.edit = true,
            "--theme" => opts.theme = Some(next_arg(&mut args, "--theme")),
            "--font" => opts.font = Some(next_arg(&mut args, "--font")),
            "--font-size" => opts.font_size = Some(parse_f32_arg(&mut args, "--font-size")),
            "--width" => opts.width = Some(parse_f32_arg(&mut args, "--width")),
            "--ui-scale" => opts.ui_scale = Some(parse_f32_arg(&mut args, "--ui-scale")),
            "--sidebar-width" => {
                opts.sidebar_width = Some(parse_f32_arg(&mut args, "--sidebar-width"));
            }
            "--translucent" => opts.translucent = true,
            "--panel" => opts.panel = Some(next_arg(&mut args, "--panel")),
            "--palette-query" => {
                opts.palette_query = Some(next_arg(&mut args, "--palette-query"));
            }
            "--select" => {
                let raw = next_arg(&mut args, "--select");
                let Some(parsed) = parse_smoke_selection(&raw) else {
                    eprintln!("Invalid --select spec (expected block:N or B:S..B:E): {raw:?}");
                    std::process::exit(2);
                };
                opts.select = Some(parsed);
            }
            "--settings-tab" => {
                let raw = next_arg(&mut args, "--settings-tab");
                opts.settings_tab = Some(Section::from_cli(&raw));
            }
            "--vim" => opts.vim = Some(next_arg(&mut args, "--vim")),
            "--lab" => opts.lab_mode = Some(next_arg(&mut args, "--lab")),
            "--scan" => opts.lab_scan = true,
            "--scan-progress" => {
                opts.scan_progress = Some(parse_f32_arg(&mut args, "--scan-progress"));
            }
            "--scan-reveal" => {
                opts.scan_reveal = Some(parse_f32_arg(&mut args, "--scan-reveal"));
            }
            "--scan-style" => {
                let raw = next_arg(&mut args, "--scan-style");
                let Some(style) = prefs::ScanStyle::parse(&raw) else {
                    eprintln!("Invalid --scan-style (expected beam, liquid, or prism): {raw:?}");
                    std::process::exit(2);
                };
                opts.scan_style = Some(style);
            }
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

pub(crate) fn app_support_dir() -> PathBuf {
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

pub(crate) fn load_prefs(path: &Path) -> prefs::Prefs {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| prefs::Prefs::from_json(&raw).ok())
        .unwrap_or_default()
}

/// Runs the desktop Thought Box RS application (or headless `--smoke` PNG render).
pub fn run_cli() {
    let opts = parse_args();
    let is_smoke = opts.smoke.is_some();
    let support_dir = if is_smoke {
        std::env::temp_dir().join(format!("thoughtbox-rs-smoke-{}", std::process::id()))
    } else {
        app_support_dir()
    };
    let prefs_path = (!is_smoke).then(|| support_dir.join("prefs.json"));
    let mut loaded_prefs = prefs_path.as_deref().map(load_prefs).unwrap_or_default();
    if !is_smoke {
        match settings::key_file::load(&support_dir, &loaded_prefs.keybindings) {
            Ok(keys) => loaded_prefs.keybindings = keys,
            Err(err) => eprintln!("thoughtbox: could not read keybindings: {err}"),
        }
    }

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
    if let Some(style) = opts.scan_style {
        loaded_prefs.scan_style = style;
    }
    if opts.vim.is_some() {
        loaded_prefs.vim_mode = true;
    }

    if is_smoke && matches!(opts.panel.as_deref(), Some("settings-window" | "settings")) {
        // The original exact-capture fixture forces Sound off.
        loaded_prefs.sound = false;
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
                "normal" if is_smoke => {
                    // `scripts/orig_baselines.js:140`: click midpoint of `"Most"` in Vim Normal.
                    if let Some(pos) = doc.text().find("Most") {
                        doc.select((pos + 2)..(pos + 2));
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(sel) = &opts.select {
        apply_smoke_selection(&mut doc, sel);
    }

    let workspace = Arc::new(Mutex::new(ControlWorkspace::new(Box::new(
        SystemEntropy::default(),
    ))));
    let window_id = match workspace.lock() {
        Ok(mut ws) => {
            let id = ws.open(opts.file.clone(), doc.clone());
            if opts.sample_reviews {
                let mut params = serde_json::Map::new();
                params.insert("quote".into(), serde_json::json!("workbench"));
                params.insert(
                    "body".into(),
                    serde_json::json!("Strong metaphor; keep this concrete."),
                );
                params.insert("author".into(), serde_json::json!("Reviewer"));
                let _ = ws.handle("review.comment", &params);
                let mut sug = serde_json::Map::new();
                sug.insert("quote".into(), serde_json::json!("keeps"));
                sug.insert("replace".into(), serde_json::json!("holds onto"));
                sug.insert("body".into(), serde_json::json!("Tighter verb choice."));
                sug.insert("author".into(), serde_json::json!("Reviewer"));
                let _ = ws.handle("review.suggest", &sug);
            }
            id
        }
        Err(err) => {
            eprintln!("workspace lock failed: {err}");
            std::process::exit(1);
        }
    };

    let shared_app = SharedApp {
        prefs: Arc::new(Mutex::new(loaded_prefs.clone())),
        workspace: Arc::clone(&workspace),
        windows: Arc::new(Mutex::new(Vec::new())),
        support_dir,
        is_smoke,
        effects: if is_smoke {
            EffectsPort::hermetic()
        } else {
            EffectsPort::live(prefs_path)
        },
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
        if opts.edit || opts.panel.is_some() || opts.lab_mode.is_some() || opts.lab_scan {
            false
        } else {
            loaded_prefs.read_mode
        };
    let initial_panel = opts.panel;
    let initial_palette_query = opts.palette_query;
    let section = opts.settings_tab.unwrap_or_default();
    let settings_smoke = is_smoke
        && matches!(
            initial_panel.as_deref(),
            Some("settings-window" | "settings")
        );
    let initial_lab = opts.lab_mode;
    let initial_scan = opts.lab_scan;
    let initial_scan_progress = opts.scan_progress;
    let initial_scan_reveal = opts.scan_reveal;
    let initial_walk = opts.lab_walk;
    let initial_caret = !opts.no_caret;
    let bg_appearance = if loaded_prefs.translucent {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };

    gpui_platform::application().run(move |cx| {
        init(cx);
        let mut loaded_prefs = loaded_prefs;
        if smoke_out.is_none() {
            if loaded_prefs.appearance == prefs::Appearance::System {
                shared_app.follow_system_look(cx.window_appearance(), cx);
                if let Ok(shared) = shared_app.prefs.lock() {
                    loaded_prefs.theme.clone_from(&shared.theme);
                }
            }
            menubar::install(cx);
            settings::key_file::watch(shared_app.clone(), cx);
        }
        let bounds = if smoke_out.is_some() {
            // Place offscreen capture windows far outside the desktop so the host mouse pointer
            // can never trigger accidental `.hover()` highlights during deterministic snapshots.
            Bounds::new(
                point(px(-20000.0), px(-20000.0)),
                size(px(win_w), px(win_h)),
            )
        } else {
            Bounds::centered(None, size(px(win_w), px(win_h)), cx)
        };
        let result = if settings_smoke {
            settings::smoke(shared_app, section, cx)
        } else {
            cx.open_window(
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
                    let entity = window_init::build_app_window(
                        WindowInit {
                            app: shared_app.clone(),
                            doc,
                            store: Some(store),
                            loaded_prefs,
                            window_id,
                            initial_read,
                            initial_panel,
                            initial_palette_query,
                            initial_lab,
                            initial_scan,
                            initial_scan_progress,
                            initial_walk,
                            initial_caret,
                        },
                        w,
                        cx,
                    );
                    if let Ok(mut list) = shared_app.windows.lock() {
                        list.push(entity.downgrade());
                    }
                    entity
                },
            )
            .map(Into::into)
        };
        let handle = match result {
            Ok(h) => h,
            Err(err) => {
                eprintln!("open Thought Box failed: {err}");
                cx.quit();
                return;
            }
        };

        if let Some(out) = smoke_out {
            if let Some(reveal_progress) = initial_scan_reveal
                && let Err(err) = handle.update(cx, |root_view, w, cx| {
                    // Warm up one offscreen layout pass so EditorView measures real text bounds.
                    if let Err(err) = w.render_offscreen(cx) {
                        eprintln!("warmup offscreen render failed: {err}");
                    }
                    let now = cx.background_executor().now();
                    match root_view.downcast::<AppWindow>() {
                        Ok(app_win) => {
                            app_win.update(cx, |win, cx| {
                                let look = win.scan_look_config();
                                win.editor.update(cx, |ed, cx| {
                                    ed.set_smoke_scan_reveal(look, reveal_progress, now);
                                    cx.notify();
                                });
                            });
                        }
                        Err(_) => {
                            eprintln!("scan-reveal skipped: window root is not AppWindow");
                        }
                    }
                    w.refresh();
                })
            {
                eprintln!("seed scan reveal failed: {err}");
            }
            if let Err(err) = handle.update(cx, |_, w, cx| match w.render_offscreen(cx) {
                Ok(img) => {
                    let res = if let Some((ow, oh)) = output_size
                        && (img.width() != ow || img.height() != oh)
                    {
                        let resized = image::imageops::resize(
                            &img,
                            ow,
                            oh,
                            image::imageops::FilterType::Lanczos3,
                        );
                        resized.save(&out)
                    } else {
                        img.save(&out)
                    };
                    if let Err(err) = res {
                        eprintln!("save PNG failed: {err}");
                        std::process::exit(1);
                    }
                }
                Err(err) => {
                    eprintln!("offscreen render failed: {err}");
                    std::process::exit(1);
                }
            }) {
                eprintln!("capture window failed: {err}");
                std::process::exit(1);
            }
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
            if let Some(editor_window) = handle.downcast::<Workspace>()
                && let Err(err) = editor_window.update(cx, |ws, w, cx| {
                    ws.editor.update(cx, |ed, cx| ed.focus(w, cx));
                })
            {
                eprintln!("thoughtbox: failed to focus initial editor: {err}");
            }
        }
    });
}
