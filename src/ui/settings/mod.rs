//! Native Settings window and the boundary between its pages and shared editor preferences.

mod ai;
mod ai_key;
mod ai_openrouter;
mod ai_views;
mod appearance;
mod font_chooser;
mod general;
mod icons;
pub(crate) mod key_file;
mod shortcuts;
mod shortcuts_model;
mod widgets;

use gpui::{prelude::*, *};

use crate::anim::{Easing, Tween};
use crate::app::SharedApp;
use crate::chrome::palette_from_theme;
use crate::design::{self, motion};
use crate::menubar;
use crate::prefs::Prefs;

use self::shortcuts::ShortcutPage;
use self::widgets::{Look, nav_item};

pub(crate) fn ai_config(prefs: &Prefs) -> crate::ai_client::AiConfig {
    ai::config(prefs)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    General,
    Appearance,
    Ai,
    Shortcuts,
}

impl Section {
    const ALL: [Self; 4] = [Self::General, Self::Appearance, Self::Ai, Self::Shortcuts];

    const fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Ai => "AI",
            Self::Shortcuts => "Shortcuts",
        }
    }

    pub(crate) fn from_cli(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "appearance" => Self::Appearance,
            "ai" => Self::Ai,
            "shortcuts" => Self::Shortcuts,
            _ => Self::General,
        }
    }

    fn step(self, delta: isize) -> Self {
        let index = self as usize;
        Self::ALL[index.saturating_add_signed(delta).min(Self::ALL.len() - 1)]
    }
}

#[derive(Clone, Copy, Default)]
enum OpenSettings {
    #[default]
    New,
    Open(WindowHandle<SettingsWindow>),
    Closed {
        section: Section,
        bounds: WindowBounds,
    },
}
impl Global for OpenSettings {}

pub(crate) fn open(shared: SharedApp, cx: &mut App) -> gpui::Result<WindowHandle<SettingsWindow>> {
    let (section, bounds) = match cx.try_global::<OpenSettings>().copied().unwrap_or_default() {
        OpenSettings::Open(handle)
            if handle
                .update(cx, |view, w, cx| {
                    w.activate_window();
                    general::refresh_vaults(view, cx);
                    ai::refresh(view, cx);
                })
                .is_ok() =>
        {
            return Ok(handle);
        }
        OpenSettings::Closed { section, bounds } => (section, Some(bounds)),
        _ => (Section::General, None),
    };
    let handle = build(shared, section, bounds, true, cx)?;
    *cx.default_global::<OpenSettings>() = OpenSettings::Open(handle);
    Ok(handle)
}

pub(crate) fn smoke_capture_model_tooltip(
    handle: AnyWindowHandle,
    out: std::path::PathBuf,
    output_size: Option<(u32, u32)>,
    quit_handle: Option<crate::control::server::QuitHandle>,
    cx: &mut App,
) {
    if let Err(err) = handle.update(cx, |_, w, cx| {
        if let Err(err) = w.render_offscreen(cx) {
            eprintln!("warmup offscreen render failed: {err}");
        }
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(612.0), px(256.0)),
                modifiers: Modifiers::none(),
                pressed_button: None,
            }),
            cx,
        );
    }) {
        eprintln!("seed model tooltip hover failed: {err}");
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(crate::anim::TOOLTIP_DELAY + std::time::Duration::from_millis(250))
            .await;
        cx.update(|cx| {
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
        });
    })
    .detach();
}

pub(crate) fn smoke(
    shared: SharedApp,
    section: Section,
    scroll_y: f32,
    open_menu: Option<&str>,
    cx: &mut App,
) -> gpui::Result<AnyWindowHandle> {
    // Place offscreen capture windows far outside the desktop (matching main smoke captures)
    // so the host mouse pointer never hovers controls and scale_factor + integer height stay
    // deterministic (2.0x, 1560x1040) regardless of host display scale or odd screen height.
    let offscreen = WindowBounds::Windowed(Bounds::new(
        point(px(-20000.0), px(-20000.0)),
        size(px(780.), px(520.)),
    ));
    let handle = build(shared, section, Some(offscreen), false, cx)?;
    if scroll_y > 0.0 || open_menu.is_some() {
        let menu_name = open_menu.map(str::to_owned);
        handle.update(cx, |view, w, cx| {
            if scroll_y > 0.0 {
                view.scroll.set_offset(point(px(0.), px(-scroll_y)));
            }
            if let Some(name) = menu_name.as_deref() {
                match section {
                    Section::Appearance => view.appearance.open_smoke_menu(name),
                    Section::General => view.general.open_smoke_menu(name),
                    Section::Ai => ai::open_smoke_menu(view, name, w, cx),
                    Section::Shortcuts => view
                        .shortcuts
                        .update(cx, |page, cx| page.open_smoke_state(name, cx)),
                }
            }
            cx.notify();
        })?;
    }
    Ok(handle.into())
}

fn build(
    shared: SharedApp,
    section: Section,
    bounds: Option<WindowBounds>,
    show: bool,
    cx: &mut App,
) -> gpui::Result<WindowHandle<SettingsWindow>> {
    let bounds = bounds.unwrap_or_else(|| {
        WindowBounds::Windowed(Bounds::centered(None, size(px(780.), px(520.)), cx))
    });
    cx.open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            window_min_size: Some(size(px(680.), px(400.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Settings".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            app_id: Some(crate::platform::APP_ID.into()),
            show,
            focus: show,
            ..Default::default()
        },
        move |w, cx| cx.new(|cx| SettingsWindow::new(shared, section, w, cx)),
    )
}

pub(crate) fn refresh(cx: &mut App) {
    if let Some(OpenSettings::Open(handle)) = cx.try_global::<OpenSettings>().copied() {
        cx.defer(move |cx| {
            if let Err(err) = handle.update(cx, |_, w, _| w.refresh())
                && matches!(cx.try_global::<OpenSettings>(), Some(OpenSettings::Open(current)) if *current == handle)
            {
                eprintln!("thoughtbox: Settings no longer available: {err}");
                *cx.default_global::<OpenSettings>() = OpenSettings::New;
            }
        });
    }
}

pub(crate) struct SettingsWindow {
    shared: SharedApp,
    focus: FocusHandle,
    sidebar: Entity<Sidebar>,
    shortcuts: Entity<ShortcutPage>,
    appearance: appearance::AppearancePage,
    general: general::GeneralPage,
    ai: ai::AiPage,
    sound: crate::sound::Sound,
    section: Section,
    scroll: ScrollHandle,
    fade: Tween,
    theme_transition: crate::theme_transition::ThemeTransitionState,
    _events: [Subscription; 2],
}

impl SettingsWindow {
    fn new(shared: SharedApp, section: Section, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let sidebar = cx.new(|cx| Sidebar {
            focus: cx.focus_handle().tab_stop(true),
            shared: shared.clone(),
            selected: section,
            keyboard_focus: false,
        });
        w.set_window_title("Settings");
        sidebar.read(cx).focus.clone().focus(w, cx);
        let shortcuts = cx.new(|cx| ShortcutPage::new(this.clone(), shared.clone(), cx));
        if shared.is_live() {
            let app = shared.clone();
            w.observe_window_appearance(move |w, cx| app.follow_system_look(w.appearance(), cx))
                .detach();
        }
        let id = w.window_handle().window_id();
        let native_close = this.clone();
        w.on_window_should_close(cx, move |w, cx| {
            if let Err(err) = native_close.update(cx, |view, cx| view.remember_close(w, cx)) {
                eprintln!("thoughtbox: Settings already closed: {err}");
            }
            true
        });
        let keys = cx.intercept_keystrokes(move |ev, w, cx| {
            if w.window_handle().window_id() != id {
                return;
            }
            use crate::input_router::{InputDecision, InputRouter};
            let handled = this
                .update(cx, |this, cx| {
                    match InputRouter::settings(
                        (&ev.keystroke).into(),
                        this.section == Section::Shortcuts,
                        this.appearance.chooser_visible(),
                    ) {
                        InputDecision::SettingsEscape => this.escape(w, cx),
                        InputDecision::SettingsFind => {
                            this.shortcuts.update(cx, |page, cx| page.find(w, cx))
                        }
                        InputDecision::Consume => {}
                        _ => return false,
                    }
                    true
                })
                .unwrap_or(false);
            if handled {
                w.prevent_default();
                cx.stop_propagation();
            }
        });
        let selection = cx.subscribe_in(&sidebar, w, |view, _, section: &Section, w, cx| {
            view.select(*section, w, cx);
        });
        let prefs = shared
            .prefs
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default();
        let general = general::GeneralPage::new(&shared, &prefs, w, cx);
        let ai = ai::AiPage::new(&prefs, w, cx);
        let sound = shared.effects.sound_backend(prefs.sound);
        if shared.is_live() {
            cx.defer_in(w, |view, _, cx| ai::refresh(view, cx));
        }
        Self {
            shared,
            focus: cx.focus_handle(),
            sidebar,
            shortcuts,
            appearance: appearance::AppearancePage::new(cx),
            general,
            ai,
            sound,
            section,
            scroll: ScrollHandle::new(),
            fade: Tween::settled_at(1., cx.background_executor().now()),
            theme_transition: crate::theme_transition::ThemeTransitionState::new(&prefs),
            _events: [keys, selection],
        }
    }

    fn select(&mut self, section: Section, w: &mut Window, cx: &mut Context<Self>) {
        if self.section == section {
            return;
        }
        if self.section == Section::Shortcuts {
            self.shortcuts.update(cx, |page, cx| page.deactivate(cx));
        }
        if self.section == Section::Appearance {
            self.appearance.dismiss_transient();
            self.stop_scan_preview();
        }
        if self.section == Section::General {
            self.general.dismiss_transient();
        }
        if self.section == Section::Ai {
            self.ai.dismiss_transient(cx);
        }
        self.section = section;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.sidebar.read(cx).focus.clone().focus(w, cx);
        let now = cx.background_executor().now();
        if cx.reduce_motion() || (self.shared.is_live() && host_reduce_motion()) {
            self.fade.set_settled_at(1., now);
        } else {
            self.fade.set_settled_at(0., now);
            self.fade
                .animate_to_at(1., motion::SETTINGS_SECTION_FADE, Easing::EaseOut, now);
        }
        cx.notify();
    }

    fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if (self.section == Section::Appearance && self.appearance.dismiss_transient())
            || (self.section == Section::General && self.general.dismiss_transient())
            || (self.section == Section::Ai && self.ai.dismiss_transient(cx))
        {
            self.sidebar.read(cx).focus.clone().focus(w, cx);
            cx.notify();
            return;
        }
        if self.section != Section::Shortcuts
            || !self.shortcuts.update(cx, |page, cx| page.escape(w, cx))
        {
            self.close(w, cx);
        }
    }

    fn remember_close(&self, w: &Window, cx: &mut App) {
        self.stop_scan_preview();
        *cx.default_global::<OpenSettings>() = OpenSettings::Closed {
            section: self.section,
            bounds: w.window_bounds(),
        };
    }

    fn close(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.remember_close(w, cx);
        w.remove_window();
    }

    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        let Ok(mut next) = self.shared.prefs.lock().map(|prefs| prefs.clone()) else {
            return;
        };
        f(&mut next);
        next.sanitize();
        let dark = matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        next.apply_system_look(dark);
        self.shared.sync_all_windows(cx.entity_id(), &next, cx);
        cx.notify();
    }

    pub(super) fn set_theme_transition_origin(&mut self, origin_uv: [f32; 2]) {
        self.theme_transition.set_next_origin(origin_uv);
    }

    pub(super) fn prefs_snapshot(&self) -> Prefs {
        self.shared
            .prefs
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default()
    }

    pub(super) fn sync_sound_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.stop_scan_preview();
        }
        self.shared
            .effects
            .sync_sound_enabled(&mut self.sound, enabled);
    }

    pub(super) fn play_sound_pack_preview(&mut self, prefs: &Prefs) {
        self.shared
            .effects
            .sync_sound_enabled(&mut self.sound, prefs.sound);
        self.shared
            .effects
            .play_cycle(prefs, &self.sound, crate::sound::Tone::High);
    }

    pub(super) fn preview_scan_bed(&mut self, prefs: &Prefs) {
        self.shared
            .effects
            .sync_sound_enabled(&mut self.sound, prefs.sound);
        self.shared.effects.preview_scan_bed(prefs, &self.sound);
    }

    fn stop_scan_preview(&self) {
        self.shared.effects.stop_scan_bed(&self.sound);
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let prefs = self
            .shared
            .prefs
            .lock()
            .map(|prefs| prefs.clone())
            .unwrap_or_default();
        let reduce_motion = cx.reduce_motion() || (self.shared.is_live() && host_reduce_motion());
        self.theme_transition.sync_prefs(
            &prefs,
            false,
            crate::theme_transition::SETTINGS_ORIGIN_UV,
            reduce_motion,
            self.shared.is_smoke,
            now,
        );
        let theme_iris_frame = self.theme_transition.prepare_frame(w, now);
        let theme = prefs.current_theme();
        design::set_palette(palette_from_theme(theme));
        let look = Look::new(theme);
        self.general.sync_theme(&prefs, look, cx);
        self.ai.sync_theme(&prefs, look, cx);
        self.appearance.sync_theme(&prefs, look, cx);
        if (self.fade.is_active_at(now) && !cx.reduce_motion())
            || (!self.shared.is_smoke && self.theme_transition.is_animating(now))
        {
            w.request_animation_frame();
        }
        let page = match self.section {
            Section::General => general::render(self, &prefs, look, w, cx).into_any_element(),
            Section::Appearance => appearance::render(self, &prefs, look, cx).into_any_element(),
            Section::Ai => ai::render(self, &prefs, look, w, cx).into_any_element(),
            Section::Shortcuts => self.shortcuts.clone().into_any_element(),
        };
        let sheet = appearance::sheet(self, look, w, cx);
        let reduce_motion = cx.reduce_motion();
        let progress = if reduce_motion {
            1.
        } else {
            self.fade.value_at(now)
        };
        let rise = motion::pop_offset(progress, 3., reduce_motion);
        div()
            .id("settings-window")
            .relative()
            .track_focus(&self.focus)
            .key_context("Settings")
            .size_full()
            .flex()
            .bg(look.ground)
            .text_color(look.text)
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .line_height(px(16.))
            .on_action(|_: &menubar::OpenSettings, w, _| w.activate_window())
            .on_action(|_: &menubar::MinimizeWindow, w, _| w.minimize_window())
            .on_action(cx.listener(|this, _: &menubar::CloseWindow, w, cx| this.close(w, cx)))
            .child(self.sidebar.clone())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .h(px(52.))
                            .pl(px(32.))
                            .flex()
                            .items_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .line_height(px(18.))
                            .child(self.section.title()),
                    )
                    .child(
                        div()
                            .id("settings-pane-scroll")
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .px(px(22.))
                                    .pt(px(6. + rise))
                                    .pb(px(22.))
                                    .opacity(progress)
                                    .child(page),
                            ),
                    ),
            )
            .children(sheet)
            .children(crate::window_frame::client_frame(look.text, w))
            .children(theme_iris_frame.map(crate::theme_transition::overlay_view))
    }
}

struct Sidebar {
    focus: FocusHandle,
    shared: SharedApp,
    selected: Section,
    keyboard_focus: bool,
}

impl EventEmitter<Section> for Sidebar {}

impl Sidebar {
    fn select(
        &mut self,
        next: Section,
        via_keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed_focus_mode = self.keyboard_focus != via_keyboard;
        self.keyboard_focus = via_keyboard;
        self.focus.focus(w, cx);
        if self.selected != next {
            self.selected = next;
            cx.emit(next);
            cx.notify();
        } else if changed_focus_mode {
            cx.notify();
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keyboard_ring = !self.shared.is_smoke
            && self.keyboard_focus
            && self.focus.is_focused(w)
            && w.is_window_active();
        let prefs = self
            .shared
            .prefs
            .lock()
            .map(|prefs| prefs.clone())
            .unwrap_or_default();
        let look = Look::new(prefs.current_theme());
        div()
            .id("settings-sidebar")
            .track_focus(&self.focus)
            .key_context("SettingsSidebar")
            .w(px(196.))
            .h_full()
            .flex_none()
            .pt(px(52.))
            .pl(px(10.))
            .pr(px(9.))
            .border_r_1()
            .border_color(look.edge)
            .bg(look.sidebar)
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if !this.focus.is_focused(w) || e.keystroke.modifiers != Modifiers::none() {
                    return;
                }
                let next = match e.keystroke.key.as_str() {
                    "up" => this.selected.step(-1),
                    "down" => this.selected.step(1),
                    "home" | "pageup" => Section::General,
                    "end" | "pagedown" => Section::Shortcuts,
                    _ => return,
                };
                this.select(next, true, w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }))
            .children(Section::ALL.into_iter().map(|section| {
                nav_item(
                    look,
                    section.title(),
                    icons::tile(section),
                    section.title(),
                    section == self.selected,
                    keyboard_ring,
                    cx.listener(move |this, _, w, cx| this.select(section, false, w, cx)),
                )
            }))
    }
}

// Read AppKit's accessibility setting rather than caching it for the lifetime of the app.
fn host_reduce_motion() -> bool {
    crate::macos_main_thread::accessibility_reduce_motion()
}

#[cfg(feature = "test-support")]
#[derive(Debug, PartialEq)]
pub struct SettingsSnapshot {
    pub section: &'static str,
    pub sidebar_focused: bool,
    pub search_focused: bool,
    pub shortcuts_status: &'static str,
    pub reverse_search_active: bool,
    pub reverse_search_chord: Option<String>,
    pub visible_shortcuts: Vec<&'static str>,
    pub scroll_y: f32,
    pub animating: bool,
}

#[cfg(feature = "test-support")]
impl SettingsWindow {
    pub(crate) fn seed_ai_models(
        &mut self,
        models: Vec<String>,
        selected: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.ai.seed_models(models, selected, cx);
        cx.notify();
    }

    pub(crate) fn apply_fetched_ai_models(&mut self, models: Vec<String>, cx: &mut Context<Self>) {
        ai::apply_fetched_models(self, models, cx);
    }

    pub(crate) fn seed_ai_local_detection(
        &mut self,
        detection: crate::ai_client::LocalDetection,
        cx: &mut Context<Self>,
    ) {
        self.ai.seed_local_detection(detection);
        cx.notify();
    }

    pub(crate) fn seed_openrouter_connected(
        &mut self,
        balance: Option<f64>,
        models: Vec<String>,
        selected: Option<String>,
        cx: &mut Context<Self>,
    ) {
        ai_openrouter::seed_connected(self, balance, models, selected, cx);
    }

    pub(crate) fn snapshot(&self, w: &Window, cx: &App) -> SettingsSnapshot {
        let shortcuts = self.shortcuts.read(cx);
        SettingsSnapshot {
            section: self.section.title(),
            sidebar_focused: self.sidebar.read(cx).focus.is_focused(w),
            search_focused: self.section == Section::Shortcuts && shortcuts.search_focused(w, cx),
            shortcuts_status: shortcuts.status(),
            reverse_search_active: shortcuts.reverse_search_active(),
            reverse_search_chord: shortcuts.reverse_search_chord(),
            visible_shortcuts: shortcuts.visible_command_ids(),
            scroll_y: -f32::from(self.scroll.offset().y),
            animating: !cx.reduce_motion()
                && self.fade.is_active_at(cx.background_executor().now()),
        }
    }
}

#[cfg(feature = "test-support")]
pub fn seed_settings_ai_models(
    handle: AnyWindowHandle,
    models: Vec<String>,
    selected: Option<String>,
    cx: &mut App,
) -> Option<gpui::Result<()>> {
    Some(
        handle
            .downcast::<SettingsWindow>()?
            .update(cx, |view, _, cx| {
                view.seed_ai_models(models, selected, cx);
            }),
    )
}

#[cfg(feature = "test-support")]
pub fn apply_fetched_settings_ai_models(
    handle: AnyWindowHandle,
    models: Vec<String>,
    cx: &mut App,
) -> Option<gpui::Result<()>> {
    Some(
        handle
            .downcast::<SettingsWindow>()?
            .update(cx, |view, _, cx| {
                view.apply_fetched_ai_models(models, cx);
            }),
    )
}

#[cfg(feature = "test-support")]
pub fn seed_settings_openrouter_connected(
    handle: AnyWindowHandle,
    balance: Option<f64>,
    models: Vec<String>,
    selected: Option<String>,
    cx: &mut App,
) -> Option<gpui::Result<()>> {
    Some(
        handle
            .downcast::<SettingsWindow>()?
            .update(cx, |view, _, cx| {
                view.seed_openrouter_connected(balance, models, selected, cx);
            }),
    )
}

#[cfg(feature = "test-support")]
pub fn seed_settings_ai_local_ollama(
    handle: AnyWindowHandle,
    base_url: String,
    models: Vec<String>,
    cx: &mut App,
) -> Option<gpui::Result<()>> {
    let detection = crate::ai_client::LocalDetection {
        servers: vec![crate::ai_client::DetectedLocalServer {
            kind: crate::ai_client::LocalServerKind::Ollama,
            base_url,
            models,
        }],
    };
    Some(
        handle
            .downcast::<SettingsWindow>()?
            .update(cx, |view, _, cx| {
                view.seed_ai_local_detection(detection, cx);
            }),
    )
}
