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
use crate::startup_trace;
use crate::storage;
use crate::ui::settings;
use crate::window_init::{self, WindowInit};
use crate::workspace::{AppWindow, Workspace};

/// Configuration for opening a hermetic in-memory Thoughtbox window (no disk, network, or sound).
pub struct Launch {
    pub markdown: String,
    pub prefs: Prefs,
    pub size: Size<Pixels>,
}

/// Registers bundled writing fonts and focus-scoped keymaps. Idempotent.
/// Performs no disk, network, or audio side effects.
pub fn init(cx: &mut App) {
    editor_view::load_fonts(cx);
    startup_trace::mark("fonts_loaded");
    menubar::register_global_actions(cx);
    menubar::sync_gpui_keymap(&prefs::Keybindings::default(), cx);
    startup_trace::mark("keymaps_bound");
}

/// Opens a hermetic in-memory document window for headless GPUI E2E tests.
pub fn open_window(cx: &mut App, launch: Launch) -> gpui::Result<WindowHandle<Workspace>> {
    menubar::sync_gpui_keymap(&launch.prefs.keybindings, cx);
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
        .map(|mut ws| ws.open(None, doc.clone_without_history()))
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
                    initial_lab_elapsed: None,
                    initial_selection_morph: None,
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
    pub use crate::ui::settings::{
        SettingsSnapshot, apply_fetched_settings_ai_models, seed_settings_ai_local_ollama,
        seed_settings_ai_models,
    };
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
    /// finishing `AltPanelPhase::AskingAi` and starting the staggered AI row-arrive entrance.
    pub fn deliver_ai_suggestion(
        ws: &mut Workspace,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        ws.deliver_ai_suggestion_text(text, cx);
        ws.alternatives_panel
            .update(cx, |p, cx| p.focus_field(window, cx));
        window.refresh();
    }

    /// Delivers a batch of synthetic AI alternative suggestions into the active Alternatives
    /// group, finishing `AltPanelPhase::AskingAi` and starting the staggered cascade entrance.
    pub fn deliver_ai_suggestions(
        ws: &mut Workspace,
        texts: &[&str],
        window: &mut Window,
        cx: &mut App,
    ) {
        ws.deliver_ai_suggestions_texts(texts, cx);
        ws.alternatives_panel
            .update(cx, |p, cx| p.focus_field(window, cx));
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

    /// Seeds a paragraph-scoped review item into the workspace control store and returns its id.
    pub fn seed_paragraph_review(
        ws: &mut Workspace,
        block: usize,
        replace: Option<String>,
        body: String,
        author: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        let mut created_id = None;
        match ws.app.workspace.lock() {
            Ok(mut control) => {
                let mut params = serde_json::Map::new();
                params.insert("block".into(), serde_json::json!(block));
                params.insert("body".into(), serde_json::json!(body));
                if let Some(author) = author {
                    params.insert("author".into(), serde_json::json!(author));
                }
                let method = if let Some(rep) = replace {
                    params.insert("replace".into(), serde_json::json!(rep));
                    "review.suggest"
                } else {
                    "review.comment"
                };
                if let Err(err) = control.handle(method, &params) {
                    eprintln!("thoughtbox: seed_paragraph_review {method} failed: {err:?}");
                }
                if let Some(win) = control.window(&ws.window_id) {
                    ws.cached_reviews = win.reviews.clone();
                    ws.cached_active_review = win.active_id.clone();
                    created_id = win.reviews.last().map(|r| r.id.clone());
                }
            }
            Err(err) => eprintln!("thoughtbox: workspace lock poisoned: {err}"),
        }
        let reviews = ws.cached_reviews.clone();
        ws.editor.update(cx, |ed, cx| {
            ed.doc_mut().set_reviews(reviews);
            cx.notify();
        });
        ws.sync_sidebar_props(cx);
        window.refresh();
        created_id
    }

    /// Returns painted window bounds of a paragraph `.review-bar` by review id.
    pub fn editor_review_bar_bounds(
        ws: &Workspace,
        id: &str,
        cx: &App,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        ws.editor.read(cx).review_bar_bounds(id)
    }

    /// Returns `(window_hovered_review_id, review_panel_hovered_id)`.
    pub fn hovered_review_id(ws: &Workspace, cx: &App) -> (Option<String>, Option<String>) {
        (
            ws.hovered_review_id.clone(),
            ws.review_panel.read(cx).hovered_id().map(str::to_string),
        )
    }

    /// Returns whether a one-shot `review-pulse` or `review-applied-flash` animation is active.
    pub fn editor_review_flash_active(ws: &Workspace, cx: &App) -> bool {
        let now = cx.background_executor().now();
        ws.editor.read(cx).is_review_flash_animating(now)
    }

    /// Returns the editor's active hover/caret tint target and current opacity in `0.0..=1.0`.
    pub fn editor_hover_tint(
        ws: &Workspace,
        cx: &App,
    ) -> (Option<(std::ops::Range<usize>, editor::Scope)>, f32) {
        let now = cx.background_executor().now();
        ws.editor.read(cx).hover_tint_state(now)
    }

    /// Returns the inline alternative marks painted in the last frame.
    pub fn editor_painted_inline_alts(
        ws: &Workspace,
        cx: &App,
    ) -> Vec<crate::editor_view::PaintedInlineAlt> {
        ws.editor.read(cx).painted_inline_alts()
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

    /// Returns whether the editor currently has an active caret-blink timer scheduled.
    pub fn editor_has_blink_timer(ws: &Workspace, cx: &App) -> bool {
        ws.editor.read(cx).has_blink_timer()
    }

    /// Returns window-space bounds of the active-line highlight band painted in the last frame.
    pub fn editor_current_line_highlight(
        ws: &Workspace,
        cx: &App,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        ws.editor.read(cx).current_line_highlight()
    }

    /// Returns the current inline <-> blockwise selection morph progress (`0.0..=1.0`).
    pub fn editor_selection_mode_t(ws: &Workspace, cx: &App) -> f32 {
        ws.editor.read(cx).selection_mode_t(cx)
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

    fn focused_text_field(
        ws: &Workspace,
        window: &Window,
        cx: &App,
    ) -> Option<gpui::Entity<crate::text_field::TextField>> {
        [
            ws.palette_field.clone(),
            ws.picker_field.clone(),
            ws.link_field.clone(),
            ws.alternatives_panel.read(cx).field(),
        ]
        .into_iter()
        .find(|f| f.read(cx).focus_handle().is_focused(window))
    }

    /// Drives real IME preedit (`replace_and_mark_text_in_range`) on the focused input handler.
    pub fn ime_mark(ws: &Workspace, preedit: &str, window: &mut Window, cx: &mut App) {
        if let Some(f) = focused_text_field(ws, window, cx) {
            f.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else if ws.overflow_panel.read(cx).is_focused(window, cx) {
            let ovf = ws.overflow_panel.read(cx).editor();
            ovf.update(cx, |ed, cx| {
                ed.replace_and_mark_text_in_range(None, preedit, None, window, cx)
            });
        } else {
            ws.editor
                .update(cx, |ed, cx| ed.simulate_ime_mark(preedit, window, cx));
        }
    }

    /// Drives real IME commit (`replace_text_in_range`) on the focused input handler.
    pub fn ime_commit(ws: &Workspace, text: &str, window: &mut Window, cx: &mut App) {
        if let Some(f) = focused_text_field(ws, window, cx) {
            f.update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        } else if ws.overflow_panel.read(cx).is_focused(window, cx) {
            let ovf = ws.overflow_panel.read(cx).editor();
            ovf.update(cx, |ed, cx| {
                ed.replace_text_in_range(None, text, window, cx)
            });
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
        let scope = ws.ui.lab.scope().cloned();
        let text = ws.editor.read(cx).doc().text().to_string();
        let found = crate::lab::offline_suggestions(&text, kind, scope);
        ws.deliver_lab(found, cx);
    }

    /// Current Lab phase (for scoped pass assertions).
    pub fn lab_phase(ws: &Workspace) -> crate::lab::LabPhase {
        ws.ui.lab.clone()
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
        ws.set_brief_note(text, cx);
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
mod startup;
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
        let keys_changed = self
            .prefs
            .lock()
            .is_ok_and(|prefs| prefs.keybindings != updated.keybindings);
        self.save_prefs(updated);
        if keys_changed {
            menubar::sync_gpui_keymap(&updated.keybindings, cx);
        }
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
    let window_id = ws.open(path, doc.clone_without_history());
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
                    initial_lab_elapsed: None,
                    initial_selection_morph: None,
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

pub(crate) fn app_support_dir() -> PathBuf {
    storage::app_support_dir()
}

fn default_socket_path() -> PathBuf {
    storage::default_socket_path()
}

pub(crate) fn load_prefs(path: &Path) -> prefs::Prefs {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| prefs::Prefs::from_json(&raw).ok())
        .unwrap_or_default()
}

/// Runs the desktop Thoughtbox application (or headless `--smoke` PNG render).
pub fn run_cli() {
    startup_trace::init();
    let opts = startup::parse_args();
    startup_trace::mark("args_parsed");
    let mut metal_prewarm = startup::MetalPrewarm::spawn();
    let is_smoke = opts.smoke.is_some();
    let support_dir = if is_smoke {
        std::env::temp_dir().join(format!("thoughtbox-smoke-{}", std::process::id()))
    } else {
        let dir = app_support_dir();
        if let Err(err) =
            storage::migrate_legacy_support_dir(&storage::legacy_app_support_dir(), &dir)
        {
            eprintln!("thoughtbox: legacy support directory migration failed: {err}");
        }
        dir
    };
    let prefs_path = (!is_smoke).then(|| support_dir.join("prefs.json"));
    let mut loaded_prefs = prefs_path.as_deref().map(load_prefs).unwrap_or_default();
    if !is_smoke {
        match settings::key_file::load(&support_dir, &loaded_prefs.keybindings) {
            Ok(keys) => loaded_prefs.keybindings = keys,
            Err(err) => eprintln!("thoughtbox: could not read keybindings: {err}"),
        }
    }
    startup_trace::mark("prefs_and_keys_loaded");

    let theme_preview_target = startup::apply_cli_prefs(&opts, &mut loaded_prefs, is_smoke);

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
                    if let Some(pos) = doc.text().find("Most") {
                        doc.select(pos..pos);
                    }
                    doc.key("v");
                    doc.key("w");
                    doc.key("e");
                }
                "visual-line" => {
                    if let Some(pos) = doc.text().find("Most") {
                        doc.select((pos + 5)..(pos + 5));
                    }
                    doc.key("V");
                }
                "yank-flash" => {
                    if let Some(pos) = doc.text().find("Most") {
                        doc.select((pos + 5)..(pos + 5));
                    }
                    doc.key("y");
                    doc.key("y");
                }
                "normal" if is_smoke => {
                    // Place the block caret on `"Most"` in Vim Normal smoke captures.
                    if let Some(pos) = doc.text().find("Most") {
                        doc.select((pos + 2)..(pos + 2));
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(sel) = &opts.select {
        startup::apply_smoke_selection(&mut doc, sel);
    }
    startup_trace::mark("storage_and_doc_loaded");

    let workspace = Arc::new(Mutex::new(ControlWorkspace::new(Box::new(
        SystemEntropy::default(),
    ))));
    let window_id = match workspace.lock() {
        Ok(mut ws) => {
            let id = ws.open(opts.file.clone(), doc.clone_without_history());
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
    startup_trace::mark("workspace_and_socket_ready");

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
    let settings_scroll = opts.settings_scroll;
    let settings_menu = opts.settings_menu;
    let settings_smoke = is_smoke
        && matches!(
            initial_panel.as_deref(),
            Some("settings-window" | "settings")
        );
    let (initial_lab, initial_scan, initial_lab_elapsed) =
        (opts.lab_mode, opts.lab_scan, opts.lab_elapsed);
    let initial_scan_progress = opts.scan_progress;
    let initial_selection_morph = opts.selection_morph;
    let initial_scan_reveal = opts.scan_reveal;
    let initial_scroll_y = opts.scroll_y;
    let initial_sidebar_scroll_y = opts.sidebar_scroll_y;
    let initial_walk = opts.lab_walk;
    let initial_lab_hover = opts.lab_hover;
    let initial_smoke_prediction = opts.smoke_prediction;
    let initial_caret = !opts.no_caret;
    let bg_appearance = if loaded_prefs.translucent {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };

    let app = gpui_platform::application();
    startup_trace::mark("gpui_platform_created");
    app.run(move |cx| {
        startup_trace::mark("gpui_run_callback");
        init(cx);
        menubar::sync_gpui_keymap(&loaded_prefs.keybindings, cx);
        let mut loaded_prefs = loaded_prefs;
        if smoke_out.is_none() && loaded_prefs.appearance == prefs::Appearance::System {
            shared_app.follow_system_look(cx.window_appearance(), cx);
            if let Ok(shared) = shared_app.prefs.lock() {
                loaded_prefs.theme.clone_from(&shared.theme);
            }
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
        let deferred_shared = shared_app.clone();
        metal_prewarm.wait_ready();
        startup_trace::mark("open_window_enter");
        let result = if settings_smoke {
            settings::smoke(
                shared_app,
                section,
                settings_scroll,
                settings_menu.as_deref(),
                cx,
            )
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
                            initial_lab_elapsed,
                            initial_selection_morph,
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
        drop(metal_prewarm);
        let handle = match result {
            Ok(h) => h,
            Err(err) => {
                eprintln!("open Thoughtbox failed: {err}");
                cx.quit();
                return;
            }
        };
        startup_trace::mark("open_window_returned");

        if let Some(out) = smoke_out {
            if settings_smoke && settings_menu.as_deref() == Some("model-tooltip") {
                settings::smoke_capture_model_tooltip(handle, out, output_size, quit_handle, cx);
                return;
            }
            if let Some(scroll_y) = initial_scroll_y
                && let Err(err) = handle.update(cx, |root_view, w, cx| {
                    if let Err(err) = w.render_offscreen(cx) {
                        eprintln!("warmup offscreen render failed: {err}");
                    }
                    match root_view.downcast::<AppWindow>() {
                        Ok(app_win) => {
                            app_win.update(cx, |win, cx| {
                                win.editor.update(cx, |ed, cx| {
                                    ed.scroll_to_y(scroll_y);
                                    cx.notify();
                                });
                            });
                        }
                        Err(_) => {
                            eprintln!("scroll skipped: window root is not AppWindow");
                        }
                    }
                    w.refresh();
                })
            {
                eprintln!("seed scroll failed: {err}");
            }
            if let Some(sidebar_y) = initial_sidebar_scroll_y
                && let Err(err) = handle.update(cx, |root_view, w, cx| {
                    if let Err(err) = w.render_offscreen(cx) {
                        eprintln!("warmup offscreen render failed: {err}");
                    }
                    match root_view.downcast::<AppWindow>() {
                        Ok(app_win) => {
                            app_win.update(cx, |win, cx| {
                                win.overflow_panel.update(cx, |p, cx| {
                                    p.set_scroll_y(sidebar_y, cx);
                                    cx.notify();
                                });
                                win.alternatives_panel.update(cx, |p, cx| {
                                    p.set_scroll_y(sidebar_y);
                                    cx.notify();
                                });
                                win.review_panel.update(cx, |p, cx| {
                                    p.set_scroll_y(sidebar_y);
                                    cx.notify();
                                });
                            });
                        }
                        Err(_) => {
                            eprintln!("sidebar scroll skipped: window root is not AppWindow");
                        }
                    }
                    w.refresh();
                })
            {
                eprintln!("seed sidebar scroll failed: {err}");
            }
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
            if let Some(hover_idx) = initial_lab_hover {
                crate::window_lab::seed_smoke_lab_hover(handle, hover_idx, cx);
            }
            if let Some(pred) = initial_smoke_prediction
                && let Err(err) = handle.update(cx, |root_view, w, cx| {
                    match root_view.downcast::<AppWindow>() {
                        Ok(app_win) => app_win.update(cx, |win, cx| {
                            win.editor.update(cx, |ed, cx| {
                                ed.set_smoke_prediction(pred);
                                cx.notify();
                            });
                        }),
                        Err(_) => eprintln!("smoke-prediction skipped: root is not AppWindow"),
                    }
                    w.refresh();
                })
            {
                eprintln!("seed smoke prediction failed: {err}");
            }
            if let Some(preview) = theme_preview_target {
                crate::theme_transition::seed_smoke_preview(
                    handle,
                    &preview.target_theme,
                    preview.progress,
                    preview.origin_uv,
                    cx,
                );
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
            startup_trace::mark("after_activate");
            if let Some(editor_window) = handle.downcast::<Workspace>()
                && let Err(err) = editor_window.update(cx, |ws, w, cx| {
                    ws.editor.update(cx, |ed, cx| {
                        if !ed.is_focused(w) {
                            ed.focus(w, cx);
                        }
                    });
                    if startup_trace::enabled() {
                        w.on_next_frame(|w, _| {
                            startup_trace::mark("frame_1_start");
                            w.on_next_frame(|_, _| {
                                startup_trace::mark("frame_2_start");
                            });
                        });
                    }
                })
            {
                eprintln!("thoughtbox: failed to focus initial editor: {err}");
            }
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    menubar::install(cx);
                    settings::key_file::watch(deferred_shared, cx);
                    startup_trace::mark("deferred_menubar_and_watchers");
                });
            })
            .detach();
            startup_trace::mark("activate_and_focus_done");
        }
    });
}
