//! Settings > Shortcuts: Vim switches, the app shortcut editor and the keybindings file.
//!
//! Port of `Sources/WriteOn/ShortcutsEditorView.swift`. The page owns its focus and banner
//! state. Recording is a pure transition (`record`, `confirm`) over `Keybindings`; the entity
//! only applies the outcome and commits prefs to every window.

use gpui::{prelude::*, *};

use crate::app::{SharedApp, keystroke_to_chord};
use crate::chrome::palette_from_theme;
use crate::design::keycap;
use crate::prefs::{self, Keybindings, Prefs};
use crate::text_field::{TextField, TextFieldEvent};

use super::SettingsWindow;
use super::key_file;
use super::shortcuts_model::{
    Banner, Entry, EscapeStep, Outcome, SearchFilter, SearchMode, confirm, escape_step, label,
    must_keep, record, visible,
};
use super::widgets::{
    ButtonVariant, CONTROL_HEIGHT, Look, RADIUS_CARD, RADIUS_CONTROL, RADIUS_INNER, action_button,
    card, card_divider, card_surface, close_icon, keyboard_icon, section_heading, setting_row,
    text_input_shell, toggle_button, toggle_switch,
};

pub(super) struct ShortcutPage {
    parent: WeakEntity<SettingsWindow>,
    shared: SharedApp,
    focus: FocusHandle,
    search: Entity<TextField>,
    query: String,
    search_mode: SearchMode,
    banner: Banner,
    /// The recorder that keyboard keys act on while the page has focus.
    selected: Option<&'static str>,
    /// The window a recording started in; the keystroke interceptor ignores other windows.
    window: Option<WindowId>,
    search_theme: &'static str,
    _intercept: Subscription,
    _wired: Option<[Subscription; 2]>,
}

impl ShortcutPage {
    pub(super) fn new(
        view: WeakEntity<SettingsWindow>,
        shared: SharedApp,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = shared
            .prefs
            .lock()
            .map(|p| p.current_theme())
            .unwrap_or_else(|_| prefs::theme_by_id(""));
        let search = cx.new(|cx| {
            let mut field = TextField::new(&palette_from_theme(theme), cx);
            field.set_placeholder("Search shortcuts");
            field.set_wrap(false);
            field
        });
        let page = cx.weak_entity();
        // Escape and Cmd+F stay with the Settings root, which calls `escape` and `find`.
        let intercept = cx.intercept_keystrokes(move |ev, w, cx| {
            let ks = &ev.keystroke;
            use crate::input_router::{InputDecision, InputRouter};
            let root_key = InputRouter::settings(ks.into(), true, false);
            if ks.is_modifier_key()
                || matches!(
                    root_key,
                    InputDecision::SettingsEscape | InputDecision::SettingsFind
                )
            {
                return;
            }
            let id = w.window_handle().window_id();
            let taken = page
                .update(cx, |page, cx| page.capture(id, ks, cx))
                .unwrap_or(false);
            if taken {
                w.prevent_default();
                cx.stop_propagation();
            }
        });
        Self {
            parent: view,
            shared,
            focus: cx.focus_handle().tab_stop(true),
            search,
            query: String::new(),
            search_mode: SearchMode::Text,
            banner: Banner::Idle,
            selected: None,
            window: None,
            search_theme: "",
            _intercept: intercept,
            _wired: None,
        }
    }

    /// Cmd+F. A running recorder or active reverse-search takes the chord first;
    /// otherwise the search field takes focus.
    pub(super) fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.banner, Banner::Recording(_)) {
            self.recorded("Cmd+F", cx);
            return;
        }
        if matches!(self.search_mode, SearchMode::ByKey(_)) {
            self.capture_reverse_chord("Cmd+F".to_owned(), cx);
            return;
        }
        self.search.update(cx, |field, cx| field.focus_end(w, cx));
        cx.notify();
    }

    /// Plain Escape. Returns false when the window should close instead.
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        match escape_step(&self.banner, &self.search_mode) {
            EscapeStep::CancelRecording => self.banner = Banner::Idle,
            EscapeStep::CancelConflict(command) => {
                self.banner = Banner::Idle;
                self.selected = Some(command);
                self.focus.focus(w, cx);
            }
            EscapeStep::ClearReverseChord => {
                self.search_mode = SearchMode::ByKey(None);
            }
            EscapeStep::ExitReverseSearch => {
                self.search_mode = SearchMode::Text;
            }
            EscapeStep::Pass => return false,
        }
        cx.notify();
        true
    }

    /// The section is left: a recorder, conflict, or reverse-search capture does not survive it.
    pub(super) fn deactivate(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        if matches!(self.banner, Banner::Recording(_) | Banner::Conflict(_)) {
            self.banner = Banner::Idle;
            changed = true;
        }
        if !matches!(self.search_mode, SearchMode::Text) {
            self.search_mode = SearchMode::Text;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Deterministic smoke-render seeding via `--settings-menu <name>`.
    pub(super) fn open_smoke_state(&mut self, name: &str, cx: &mut Context<Self>) {
        if name == "reverse-recording" {
            self.search_mode = SearchMode::ByKey(None);
            cx.notify();
        } else if let Some(raw) = name.strip_prefix("reverse:") {
            let chord = prefs::parse_chord(raw).unwrap_or_else(|_| raw.to_owned());
            self.search_mode = SearchMode::ByKey(Some(chord));
            cx.notify();
        }
    }

    /// `idle`, `recording`, `conflict` or `notice`, for test snapshots.
    #[cfg(feature = "test-support")]
    pub(super) fn status(&self) -> &'static str {
        match self.banner {
            Banner::Idle => "idle",
            Banner::Recording(_) => "recording",
            Banner::Conflict(_) => "conflict",
            Banner::Notice(_) => "notice",
        }
    }

    #[cfg(feature = "test-support")]
    pub(super) fn reverse_search_active(&self) -> bool {
        matches!(self.search_mode, SearchMode::ByKey(_))
    }

    #[cfg(feature = "test-support")]
    pub(super) fn reverse_search_chord(&self) -> Option<String> {
        match &self.search_mode {
            SearchMode::ByKey(chord) => chord.clone(),
            SearchMode::Text => None,
        }
    }

    #[cfg(feature = "test-support")]
    pub(super) fn visible_command_ids(&self) -> Vec<&'static str> {
        self.visible_commands()
    }

    pub(super) fn search_focused(&self, w: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle().is_focused(w)
    }

    fn bindings(&self) -> Option<Keybindings> {
        self.shared.prefs.lock().ok().map(|p| p.keybindings.clone())
    }

    fn active_filter(&self) -> SearchFilter<'_> {
        match &self.search_mode {
            SearchMode::Text => SearchFilter::Text(&self.query),
            SearchMode::ByKey(None) => SearchFilter::Text(""),
            SearchMode::ByKey(Some(chord)) => SearchFilter::Chord(chord.as_str()),
        }
    }

    fn capture(&mut self, window: WindowId, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.window != Some(window) {
            return false;
        }
        if matches!(self.banner, Banner::Recording(_)) {
            if crate::input_router::InputRouter::shortcut_recording_cancel(ks.into()) {
                self.banner = Banner::Idle;
                cx.notify();
            } else if let Some(chord) = keystroke_to_chord(ks) {
                self.recorded(&chord, cx);
            }
            return true;
        }
        if matches!(self.search_mode, SearchMode::ByKey(_)) {
            if let Some(chord) = keystroke_to_chord(ks) {
                self.capture_reverse_chord(chord, cx);
            }
            return true;
        }
        false
    }

    fn capture_reverse_chord(&mut self, chord: String, cx: &mut Context<Self>) {
        self.search_mode = SearchMode::ByKey(Some(chord));
        cx.notify();
    }

    fn toggle_reverse_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.search_mode, SearchMode::ByKey(_)) {
            self.search_mode = SearchMode::Text;
        } else {
            if matches!(self.banner, Banner::Recording(_) | Banner::Conflict(_)) {
                self.banner = Banner::Idle;
            }
            self.window = Some(w.window_handle().window_id());
            self.search_mode = SearchMode::ByKey(None);
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match &mut self.search_mode {
            SearchMode::Text => {
                self.query.clear();
                self.search.update(cx, |field, cx| {
                    field.set_text_to_end("", cx);
                    field.focus_end(w, cx);
                });
            }
            SearchMode::ByKey(chord) => {
                *chord = None;
                self.focus.focus(w, cx);
            }
        }
        cx.notify();
    }

    fn recorded(&mut self, chord: &str, cx: &mut Context<Self>) {
        let Banner::Recording(command) = self.banner else {
            return;
        };
        self.banner = Banner::Idle;
        if let Some(bindings) = self.bindings() {
            self.apply(record(&bindings, command, chord), cx);
        }
        cx.notify();
    }

    fn apply(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        self.banner = match outcome {
            Outcome::Unchanged => Banner::Idle,
            Outcome::Notice(message) => Banner::Notice(message),
            Outcome::Prompt(conflict) => Banner::Conflict(conflict),
            Outcome::Apply(keys) => {
                self.commit(cx, |p| p.keybindings = keys);
                Banner::Idle
            }
        };
        cx.notify();
    }

    /// Same commit as `SettingsWindow::change`, without re-entering the parent entity.
    fn commit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        let Ok(mut next) = self.shared.prefs.lock().map(|p| p.clone()) else {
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
        let parent = self.parent.clone();
        cx.defer(move |cx| {
            if let Err(err) = parent.update(cx, |_, cx| cx.notify()) {
                eprintln!("thoughtbox: could not refresh Settings after editing shortcuts: {err}");
            }
        });
        cx.notify();
    }

    fn press_recorder(&mut self, command: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        self.search_mode = SearchMode::Text;
        self.selected = Some(command);
        self.focus.focus(w, cx);
        if self.banner == Banner::Recording(command) {
            self.banner = Banner::Idle;
        } else {
            self.start(command, w);
        }
        cx.notify();
    }

    fn start(&mut self, command: &'static str, w: &Window) {
        self.window = Some(w.window_handle().window_id());
        self.banner = Banner::Recording(command);
    }

    fn clear(&mut self, command: &'static str, cx: &mut Context<Self>) {
        self.banner = Banner::Idle;
        if must_keep(command) {
            self.banner = Banner::Notice(format!("{} must keep a shortcut.", label(command)));
        } else if let Some(bindings) = self.bindings()
            && !bindings.keys_for(command).is_empty()
        {
            let mut next = bindings;
            match next.set(command, &[]) {
                Ok(()) => self.commit(cx, |p| p.keybindings = next),
                Err(err) => self.banner = Banner::Notice(format!("{err}.")),
            }
        }
        cx.notify();
    }

    fn reset(&mut self, command: &'static str, cx: &mut Context<Self>) {
        self.banner = Banner::Idle;
        if let Some(mut next) = self.bindings()
            && next.keys.contains_key(command)
        {
            next.reset(command);
            self.commit(cx, |p| p.keybindings = next);
        }
        cx.notify();
    }

    fn reset_all(&mut self, cx: &mut Context<Self>) {
        self.banner = Banner::Idle;
        if self.bindings().is_some_and(|b| !b.keys.is_empty()) {
            self.commit(cx, |p| p.keybindings.reset_all());
        }
        cx.notify();
    }

    fn cancel_conflict(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Banner::Conflict(c) = &self.banner {
            self.selected = Some(c.command);
            self.banner = Banner::Idle;
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    fn replace_conflict(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Banner::Conflict(pending) = self.banner.clone() else {
            return;
        };
        self.banner = Banner::Idle;
        if let Some(bindings) = self.bindings() {
            self.apply(confirm(&bindings, &pending), cx);
        }
        self.selected = Some(pending.command);
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn visible_commands(&self) -> Vec<&'static str> {
        let bindings = self.bindings().unwrap_or_default();
        visible(&bindings, self.active_filter())
            .into_iter()
            .flat_map(|(_, entries)| entries.into_iter().map(|e| e.command))
            .collect()
    }

    fn move_selection(&mut self, delta: isize) {
        let rows = self.visible_commands();
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let at = self
            .selected
            .and_then(|c| rows.iter().position(|r| *r == c))
            .unwrap_or(0);
        self.selected = Some(rows[at.saturating_add_signed(delta).min(last)]);
    }

    fn key_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        if !self.focus.is_focused(w)
            || matches!(self.banner, Banner::Recording(_))
            || matches!(self.search_mode, SearchMode::ByKey(_))
            || m.control
            || m.platform
            || m.alt
        {
            return;
        }
        let key = e.keystroke.key.as_str();
        if matches!(self.banner, Banner::Conflict(_)) && key == "enter" && !m.shift {
            self.cancel_conflict(w, cx);
            cx.stop_propagation();
            return;
        }
        let Some(command) = self.selected else {
            return;
        };
        match (key, m.shift) {
            ("enter" | "space", false) => self.start(command, w),
            ("backspace" | "delete", false) => self.clear(command, cx),
            ("backspace" | "delete", true) => self.reset(command, cx),
            ("up", false) => self.move_selection(-1),
            ("down", false) => self.move_selection(1),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn search_event(&mut self, ev: &TextFieldEvent, w: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TextFieldEvent::Changed(query) => {
                self.query = query.clone();
                if let Banner::Recording(command) = self.banner
                    && !self.visible_commands().contains(&command)
                {
                    self.banner = Banner::Idle;
                }
            }
            TextFieldEvent::Down => {
                if let Some(first) = self.visible_commands().first() {
                    self.selected = Some(first);
                    self.focus.focus(w, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn wire(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self._wired.is_some() {
            return;
        }
        let search = cx.subscribe_in(&self.search, w, |page, _, ev, w, cx| {
            page.search_event(ev, w, cx);
        });
        // The original cancels a recorder when the window resigns key.
        let activation = cx.observe_window_activation(w, |page, w, cx| {
            if !w.is_window_active() && matches!(page.banner, Banner::Recording(_)) {
                page.banner = Banner::Idle;
                cx.notify();
            }
        });
        self._wired = Some([search, activation]);
    }

    fn style_search(&mut self, prefs: &Prefs, look: Look, cx: &mut Context<Self>) {
        let theme = prefs.current_theme();
        if self.search_theme == theme.id {
            return;
        }
        self.search_theme = theme.id;
        let palette = palette_from_theme(theme);
        self.search.update(cx, |field, cx| {
            field.apply_palette(&palette, ".SystemUIFont", 13., 16., look.text, look.note);
            cx.notify();
        });
    }

    fn vim_card(&self, prefs: &Prefs, look: Look, cx: &mut Context<Self>) -> Div {
        card(
            look,
            "Vim",
            vec![
                setting_row(
                    look,
                    "Vim mode",
                    "Modal editing with Normal, Insert, and Visual modes.",
                    toggle_switch(
                        look,
                        "settings-vim-mode",
                        prefs.vim_mode,
                        true,
                        cx.listener(|page, _, _, cx| page.commit(cx, |p| p.vim_mode = !p.vim_mode)),
                    ),
                ),
                setting_row(
                    look,
                    "Move by wrapped lines",
                    "Move with j and k by visual line instead of paragraph.",
                    toggle_switch(
                        look,
                        "settings-vim-wrapped-lines",
                        prefs.vim_wrapped_lines,
                        true,
                        cx.listener(|page, _, _, cx| {
                            page.commit(cx, |p| p.vim_wrapped_lines = !p.vim_wrapped_lines);
                        }),
                    ),
                ),
            ],
        )
    }

    fn banner_view(&self, look: Look, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (message, conflict) = match &self.banner {
            Banner::Conflict(c) => (c.message(), true),
            Banner::Notice(m) => (m.clone(), false),
            Banner::Idle | Banner::Recording(_) => return None,
        };
        let buttons = if conflict {
            div()
                .flex()
                .gap(px(6.))
                .child(
                    action_button(
                        look,
                        "shortcut-conflict-cancel",
                        ButtonVariant::Secondary,
                        true,
                        "Cancel",
                        cx.listener(|page, _, w, cx| page.cancel_conflict(w, cx)),
                    )
                    .debug_selector(|| "shortcut-conflict-cancel".into()),
                )
                .child(
                    action_button(
                        look,
                        "shortcut-conflict-replace",
                        ButtonVariant::Primary,
                        true,
                        "Replace",
                        cx.listener(|page, _, w, cx| page.replace_conflict(w, cx)),
                    )
                    .debug_selector(|| "shortcut-conflict-replace".into()),
                )
        } else {
            div().flex().child(
                action_button(
                    look,
                    "shortcuts-notice-dismiss",
                    ButtonVariant::Secondary,
                    true,
                    "Dismiss",
                    cx.listener(|page, _, _, cx| {
                        page.banner = Banner::Idle;
                        cx.notify();
                    }),
                )
                .debug_selector(|| "shortcuts-notice-dismiss".into()),
            )
        };
        Some(
            div()
                .id("shortcuts-banner")
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(RADIUS_CARD))
                .border_1()
                .border_color(if conflict { look.accent } else { look.edge })
                .bg(look.card)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .child(message),
                )
                .child(div().flex_none().child(buttons)),
        )
    }

    fn command_row(&self, entry: &Entry, look: Look, focused: bool, cx: &mut Context<Self>) -> Div {
        let command = entry.command;
        let recording = self.banner == Banner::Recording(command);
        let selected = focused && self.selected == Some(command);
        let multi = !recording && entry.keys.len() > 1;
        let edge = if recording {
            look.accent
        } else if selected {
            look.accent.opacity(0.75)
        } else if entry.custom {
            look.accent.opacity(0.45)
        } else {
            look.control_edge
        };
        let recorder = if multi {
            let pill_border = if entry.custom {
                look.accent.opacity(0.45)
            } else {
                look.control_edge
            };
            let style = keycap::PillStyle {
                font_size: 12.5,
                min_width: 34.0,
                height: CONTROL_HEIGHT,
                pad_x: 9.0,
                radius: RADIUS_CONTROL,
                token_gap: 2.0,
                fg: look.text,
                bg: look.control_bg,
                border: pill_border,
            };
            div()
                .id(format!("shortcut-record-{command}"))
                .debug_selector(|| format!("shortcut-record-{command}"))
                .min_w(px(108.))
                .h(px(CONTROL_HEIGHT))
                .px(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(if selected {
                    look.accent.opacity(0.75)
                } else {
                    transparent_black()
                })
                .cursor_pointer()
                .child(keycap::multi_chord_pills(
                    &entry.keys,
                    style,
                    look.note.opacity(0.6),
                ))
                .on_click(cx.listener(move |page, _, w, cx| page.press_recorder(command, w, cx)))
        } else {
            let content = if recording {
                div()
                    .font_family(keycap::UI_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(12.))
                    .text_color(look.text)
                    .child("Press a key…")
            } else if entry.keys.is_empty() {
                div()
                    .font_family(keycap::UI_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(12.))
                    .text_color(look.note)
                    .child("None")
            } else {
                keycap::inline(&entry.keys[0], look.text, 12.5)
            };
            div()
                .id(format!("shortcut-record-{command}"))
                .debug_selector(|| format!("shortcut-record-{command}"))
                .min_w(px(108.))
                .h(px(CONTROL_HEIGHT))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_CONTROL))
                .bg(if recording {
                    look.accent.opacity(0.16)
                } else {
                    look.control_bg
                })
                .border_1()
                .border_color(edge)
                .when(!recording, |d| {
                    d.hover(move |s| {
                        s.bg(look.control_hover_bg)
                            .border_color(look.control_hover_edge)
                    })
                })
                .cursor_pointer()
                .child(content)
                .on_click(cx.listener(move |page, _, w, cx| page.press_recorder(command, w, cx)))
        };
        let can_clear = !must_keep(command) && !entry.keys.is_empty();
        let clear = action_button(
            look,
            format!("shortcut-clear-{command}"),
            ButtonVariant::IconSquare,
            can_clear,
            "×",
            cx.listener(move |page, _, _, cx| page.clear(command, cx)),
        )
        .debug_selector(|| format!("shortcut-clear-{command}"));
        let reset = action_button(
            look,
            format!("shortcut-reset-{command}"),
            ButtonVariant::IconSquare,
            entry.custom,
            "↺",
            cx.listener(move |page, _, _, cx| page.reset(command, cx)),
        )
        .debug_selector(|| format!("shortcut-reset-{command}"));
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_h(px(40.))
            .px(px(14.))
            .py(px(6.))
            .child(div().flex_1().min_w_0().child(label(command).to_owned()))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(recorder)
                    .child(clear)
                    .child(reset),
            )
    }

    fn search_bar(&self, look: Look, w: &Window, cx: &mut Context<Self>) -> Div {
        let reverse_active = matches!(self.search_mode, SearchMode::ByKey(_));
        let has_clearable = match &self.search_mode {
            SearchMode::Text => !self.query.is_empty(),
            SearchMode::ByKey(chord) => chord.is_some(),
        };
        let clear_btn = has_clearable.then(|| {
            div()
                .id("shortcuts-search-clear")
                .debug_selector(|| "shortcuts-search-clear".into())
                .flex_none()
                .size(px(18.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_INNER))
                .cursor_pointer()
                .hover(move |s| s.bg(look.hover_surface))
                .child(close_icon(look.note))
                .on_click(cx.listener(|page, _, w, cx| {
                    cx.stop_propagation();
                    page.clear_search(w, cx);
                }))
        });

        let search_box = match &self.search_mode {
            SearchMode::Text => {
                text_input_shell(look, self.search_focused(w, cx), self.search.clone())
                    .id("shortcuts-search")
                    .debug_selector(|| "shortcuts-search".into())
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .when(has_clearable, |d| d.pr(px(5.0)))
                    .children(clear_btn)
            }
            SearchMode::ByKey(captured) => {
                let inner = match captured {
                    None => div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .w_full()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .size(px(6.0))
                                        .rounded_full()
                                        .bg(look.accent),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(look.text.opacity(0.85))
                                        .truncate()
                                        .child("Press a shortcut…"),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.0))
                                .text_color(look.note.opacity(0.8))
                                .whitespace_nowrap()
                                .child("Esc to exit"),
                        ),
                    Some(chord) => {
                        let badge_style = keycap::PillStyle {
                            font_size: 12.0,
                            min_width: 24.0,
                            height: 20.0,
                            pad_x: 7.0,
                            radius: RADIUS_INNER,
                            token_gap: 2.0,
                            fg: look.text,
                            bg: look.accent.opacity(if look.dark { 0.24 } else { 0.13 }),
                            border: look.accent.opacity(if look.dark { 0.55 } else { 0.42 }),
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .w_full()
                            .min_w_0()
                            .child(keycap::pill_styled(chord, badge_style))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(look.note)
                                    .truncate()
                                    .child("Press another shortcut…"),
                            )
                    }
                };
                text_input_shell(look, true, inner)
                    .id("shortcuts-search")
                    .debug_selector(|| "shortcuts-search".into())
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .border_color(look.accent)
                    .when(captured.is_some(), |d| d.pl(px(5.0)))
                    .when(has_clearable, |d| d.pr(px(5.0)))
                    .children(clear_btn)
                    .on_click(cx.listener(|page, _, w, cx| {
                        page.window = Some(w.window_handle().window_id());
                        page.focus.focus(w, cx);
                        cx.notify();
                    }))
            }
        };

        let icon_color = if reverse_active {
            look.accent_fg
        } else {
            look.note
        };
        let toggle = toggle_button(
            look,
            "shortcuts-reverse-search",
            reverse_active,
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .whitespace_nowrap()
                .child(keyboard_icon(icon_color))
                .child("By key"),
            cx.listener(|page, _, w, cx| page.toggle_reverse_search(w, cx)),
        )
        .debug_selector(|| "shortcuts-reverse-search".into())
        .flex_none();
        let toggle = crate::design::motion::with_tooltip(
            toggle,
            if reverse_active {
                "Exit key search"
            } else {
                "Search by pressing a shortcut"
            },
        );

        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .child(search_box)
            .child(toggle)
    }

    fn editor(
        &self,
        prefs: &Prefs,
        look: Look,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focused = self.focus.is_focused(w);
        let groups = visible(&prefs.keybindings, self.active_filter());
        let any_custom = !prefs.keybindings.keys.is_empty();
        let mut list = card_surface(look);
        if groups.is_empty() {
            let empty_view = match &self.search_mode {
                SearchMode::ByKey(Some(chord)) => div()
                    .px(px(14.))
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .text_color(look.note)
                    .child("No shortcut uses")
                    .child(keycap::inline(chord, look.text, 12.0)),
                _ => div()
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(11.))
                    .text_color(look.note)
                    .child("No matching shortcuts."),
            };
            list = list.child(empty_view);
        }
        for (index, (group, entries)) in groups.iter().enumerate() {
            if index != 0 {
                list = list.child(div().h(px(1.)).bg(look.divider));
            }
            list = list.child(
                div()
                    .px(px(14.))
                    .pt(px(9.))
                    .pb(px(6.))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.note)
                    .child(group.to_uppercase()),
            );
            for (at, entry) in entries.iter().enumerate() {
                if at != 0 {
                    list = list.child(card_divider(look));
                }
                list = list.child(self.command_row(entry, look, focused, cx));
            }
        }
        let reset_all = action_button(
            look,
            "shortcuts-reset-all",
            ButtonVariant::Secondary,
            any_custom,
            "Reset All",
            cx.listener(|page, _, _, cx| page.reset_all(cx)),
        )
        .debug_selector(|| "shortcuts-reset-all".into());
        div()
            .id("shortcuts-editor")
            .track_focus(&self.focus)
            .key_context("ShortcutPage")
            .on_key_down(cx.listener(Self::key_down))
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_h(px(CONTROL_HEIGHT))
                    .child(section_heading(look, "App Shortcuts"))
                    .child(reset_all),
            )
            .child(self.search_bar(look, w, cx))
            .children(self.banner_view(look, cx))
            .child(list)
    }

    fn configuration_card(&self, look: Look, cx: &mut Context<Self>) -> Div {
        let path = key_file::path(&self.shared.support_dir);
        let shown = path.display().to_string();
        card(
            look,
            "Configuration",
            vec![
                setting_row(
                    look,
                    "keybindings.json",
                    "Edits above save here automatically. Manual edits reload live.",
                    action_button(
                        look,
                        "shortcuts-reveal",
                        ButtonVariant::Secondary,
                        true,
                        "Reveal in Finder",
                        cx.listener(move |page, _, _, cx| {
                            if page.shared.is_live() {
                                cx.reveal_path(&path);
                            }
                        }),
                    )
                    .debug_selector(|| "shortcuts-reveal".into()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(look.note)
                        .child(shown),
                ),
            ],
        )
    }
}

impl Render for ShortcutPage {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wire(w, cx);
        // Focus leaving the page ends a recording, as `resignFirstResponder` does.
        if matches!(self.banner, Banner::Recording(_)) && !self.focus.is_focused(w) {
            self.banner = Banner::Idle;
        }
        let prefs = self
            .shared
            .prefs
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        let look = Look::new(prefs.current_theme());
        self.style_search(&prefs, look, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .w_full()
            .child(self.vim_card(&prefs, look, cx))
            .child(self.editor(&prefs, look, w, cx))
            .child(self.configuration_card(look, cx))
    }
}
