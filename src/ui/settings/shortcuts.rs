//! Settings > Shortcuts: Vim switches, the app shortcut editor and the keybindings file.
//!
//! Port of `Sources/WriteOn/ShortcutsEditorView.swift`. The page owns its focus and banner
//! state. Recording is a pure transition (`record`, `confirm`) over `Keybindings`; the entity
//! only applies the outcome and commits prefs to every window.

use gpui::{prelude::*, *};

use crate::app::{SharedApp, keystroke_to_chord};
use crate::chrome::palette_from_theme;
use crate::design::keycap;
use crate::panels::command_group;
use crate::prefs::{self, DEFAULT_COMMANDS, KeyError, Keybindings, Prefs};
use crate::text_field::{TextField, TextFieldEvent};

use super::SettingsWindow;
use super::key_file;
use super::widgets::{
    ButtonVariant, CONTROL_HEIGHT, Look, RADIUS_CARD, RADIUS_CONTROL, action_button, card,
    card_divider, card_surface, section_heading, setting_row, text_input_shell, toggle_switch,
};

/// Group order of `keys/catalog.ts`.
const GROUPS: [&str; 8] = [
    "Writing",
    "Alternatives",
    "Review",
    "Overflow & Lab",
    "View",
    "File",
    "Window & App",
    "Other",
];

/// A recorded chord another command already holds, waiting for Cancel or Replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Conflict {
    command: &'static str,
    chord: String,
    owners: Vec<&'static str>,
}

impl Conflict {
    fn message(&self) -> String {
        let names: Vec<String> = self
            .owners
            .iter()
            .map(|c| format!("“{}”", label(c)))
            .collect();
        format!(
            "{} is already used by {}. Replace it?",
            keycap::format_chord(&self.chord),
            names.join(", ")
        )
    }
}

/// The banner and recorder state (`ShortcutsBannerState`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Banner {
    #[default]
    Idle,
    Recording(&'static str),
    Conflict(Conflict),
    Notice(String),
}

/// What a recorded chord or a Replace click does to the bindings.
#[derive(Debug, PartialEq)]
enum Outcome {
    Unchanged,
    Notice(String),
    Prompt(Conflict),
    Apply(Keybindings),
}

/// What Escape does on this page. The slice contract: Escape closes Settings unless a
/// recorder is running; a pending conflict acts as the recorder's modal and is cancelled.
/// The search filter is left alone (the Swift baseline cleared it first).
#[derive(Debug, PartialEq, Eq)]
enum EscapeStep {
    CancelRecording,
    CancelConflict(&'static str),
    Pass,
}

fn escape_step(banner: &Banner) -> EscapeStep {
    match banner {
        Banner::Recording(_) => EscapeStep::CancelRecording,
        Banner::Conflict(c) => EscapeStep::CancelConflict(c.command),
        _ => EscapeStep::Pass,
    }
}

fn label(command: &str) -> &str {
    prefs::command_def(command).map_or(command, |d| d.label)
}

fn overlaps(held: &str, chord: &str) -> bool {
    held == chord
        || held.starts_with(&format!("{chord} "))
        || chord.starts_with(&format!("{held} "))
}

fn owners(bindings: &Keybindings, command: &str, chord: &str) -> Vec<&'static str> {
    DEFAULT_COMMANDS
        .iter()
        .filter(|d| d.command != command)
        .filter(|d| {
            bindings
                .keys_for(d.command)
                .iter()
                .any(|k| overlaps(k, chord))
        })
        .map(|d| d.command)
        .collect()
}

fn must_keep(command: &str) -> bool {
    matches!(
        Keybindings::default().set(command, &[]),
        Err(KeyError::MustKeepKey(_))
    )
}

fn replace(bindings: &Keybindings, conflict: &Conflict) -> Result<Keybindings, String> {
    let mut next = bindings.clone();
    match next.set_replacing(conflict.command, &[conflict.chord.as_str()]) {
        Ok(()) => Ok(next),
        Err(KeyError::MustKeepKey(owner)) => Err(format!(
            "{} is the only shortcut for “{owner}”, which cannot be left without a key.",
            keycap::format_chord(&conflict.chord)
        )),
        Err(err) => Err(format!("{err}.")),
    }
}

fn assign(bindings: &Keybindings, command: &str, chord: &str) -> Outcome {
    let mut next = bindings.clone();
    match next.set(command, &[chord]) {
        Ok(()) => Outcome::Apply(next),
        Err(err) => Outcome::Notice(format!("{err}.")),
    }
}

/// A chord pressed while `command` records (`handleRecordedEvent`).
fn record(bindings: &Keybindings, command: &'static str, chord: &str) -> Outcome {
    if let Some(reason) = prefs::reserved_reason(chord, command) {
        return Outcome::Notice(reason);
    }
    if bindings.keys_for(command) == [chord] && !bindings.keys.contains_key(command) {
        return Outcome::Unchanged;
    }
    let held_by = owners(bindings, command, chord);
    if held_by.is_empty() {
        return assign(bindings, command, chord);
    }
    let conflict = Conflict {
        command,
        chord: chord.to_owned(),
        owners: held_by,
    };
    match replace(bindings, &conflict) {
        Ok(_) => Outcome::Prompt(conflict),
        Err(message) => Outcome::Notice(message),
    }
}

/// Replace on a pending conflict, checked again against the current bindings
/// (`confirmConflict`): new owners ask again instead of being overwritten silently.
fn confirm(bindings: &Keybindings, pending: &Conflict) -> Outcome {
    if let Some(reason) = prefs::reserved_reason(&pending.chord, pending.command) {
        return Outcome::Notice(reason);
    }
    let fresh = owners(bindings, pending.command, &pending.chord);
    if fresh.is_empty() {
        return assign(bindings, pending.command, &pending.chord);
    }
    let conflict = Conflict {
        owners: fresh,
        ..pending.clone()
    };
    match replace(bindings, &conflict) {
        Err(message) => Outcome::Notice(message),
        Ok(_) if conflict.owners.iter().any(|o| !pending.owners.contains(o)) => {
            Outcome::Prompt(conflict)
        }
        Ok(next) => Outcome::Apply(next),
    }
}

fn matches_query(command: &str, keys: &[String], query: &str) -> bool {
    let wanted = query.trim().to_lowercase();
    if wanted.is_empty() {
        return true;
    }
    let hit = |text: &str| text.to_lowercase().contains(&wanted);
    hit(label(command))
        || hit(command_group(command))
        || hit(command)
        || keys.iter().any(|k| hit(k) || hit(&keycap::format_chord(k)))
        || prefs::parse_keys(query.trim()).is_ok_and(|parsed| keys.contains(&parsed))
}

struct Entry {
    command: &'static str,
    keys: Vec<String>,
    custom: bool,
}

/// Visible rows grouped in catalog order.
fn visible(bindings: &Keybindings, query: &str) -> Vec<(&'static str, Vec<Entry>)> {
    GROUPS
        .iter()
        .map(|group| {
            let entries = DEFAULT_COMMANDS
                .iter()
                .filter(|d| command_group(d.command) == *group)
                .map(|d| Entry {
                    command: d.command,
                    keys: bindings.keys_for(d.command),
                    custom: bindings.keys.contains_key(d.command),
                })
                .filter(|e| matches_query(e.command, &e.keys, query))
                .collect::<Vec<_>>();
            (*group, entries)
        })
        .filter(|(_, entries)| !entries.is_empty())
        .collect()
}

pub(super) struct ShortcutPage {
    parent: WeakEntity<SettingsWindow>,
    shared: SharedApp,
    focus: FocusHandle,
    search: Entity<TextField>,
    query: String,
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
            let m = ks.modifiers;
            let root_escape = ks.key == "escape" && m == Modifiers::none();
            let root_find = ks.key == "f" && m.platform && !m.shift && !m.alt && !m.control;
            if ks.is_modifier_key() || root_escape || root_find {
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
            banner: Banner::Idle,
            selected: None,
            window: None,
            search_theme: "",
            _intercept: intercept,
            _wired: None,
        }
    }

    /// Cmd+F. A running recorder takes the chord, as the original window gives the
    /// active recorder every key first. Otherwise the search field takes focus.
    pub(super) fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.banner, Banner::Recording(_)) {
            self.recorded("Cmd+F", cx);
            return;
        }
        self.search.update(cx, |field, cx| field.focus_end(w, cx));
        cx.notify();
    }

    /// Plain Escape. Returns false when the window should close instead.
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        match escape_step(&self.banner) {
            EscapeStep::CancelRecording => self.banner = Banner::Idle,
            EscapeStep::CancelConflict(command) => {
                self.banner = Banner::Idle;
                self.selected = Some(command);
                self.focus.focus(w, cx);
            }
            EscapeStep::Pass => return false,
        }
        cx.notify();
        true
    }

    /// The section is left: a recorder or a pending conflict does not survive it.
    pub(super) fn deactivate(&mut self, cx: &mut Context<Self>) {
        if matches!(self.banner, Banner::Recording(_) | Banner::Conflict(_)) {
            self.banner = Banner::Idle;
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

    pub(super) fn search_focused(&self, w: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle().is_focused(w)
    }

    fn bindings(&self) -> Option<Keybindings> {
        self.shared.prefs.lock().ok().map(|p| p.keybindings.clone())
    }

    fn capture(&mut self, window: WindowId, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        if !matches!(self.banner, Banner::Recording(_)) || self.window != Some(window) {
            return false;
        }
        let m = ks.modifiers;
        if ks.key == "escape" && !(m.control || m.platform || m.alt) {
            self.banner = Banner::Idle;
            cx.notify();
        } else if let Some(chord) = keystroke_to_chord(ks) {
            self.recorded(&chord, cx);
        }
        true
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
        visible(&bindings, &self.query)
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

    fn editor(
        &self,
        prefs: &Prefs,
        look: Look,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focused = self.focus.is_focused(w);
        let groups = visible(&prefs.keybindings, &self.query);
        let any_custom = !prefs.keybindings.keys.is_empty();
        let mut list = card_surface(look);
        if groups.is_empty() {
            list = list.child(
                div()
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(11.))
                    .text_color(look.note)
                    .child("No matching shortcuts."),
            );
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
            .child(
                text_input_shell(look, self.search_focused(w, cx), self.search.clone())
                    .id("shortcuts-search")
                    .debug_selector(|| "shortcuts-search".into()),
            )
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn plain_keys_and_reserved_chords_become_notices() {
        let keys = Keybindings::default();
        assert!(matches!(record(&keys, "read", "G"), Outcome::Notice(_)));
        assert!(matches!(record(&keys, "read", "Cmd+C"), Outcome::Notice(_)));
    }

    #[test]
    fn the_same_default_key_changes_nothing() {
        let keys = Keybindings::default();
        assert_eq!(record(&keys, "read", "Ctrl+Shift+R"), Outcome::Unchanged);
    }

    #[test]
    fn a_free_chord_applies_and_a_held_one_asks() {
        let keys = Keybindings::default();
        let Outcome::Apply(next) = record(&keys, "read", "F5") else {
            panic!("free chord applies");
        };
        assert_eq!(next.keys_for("read"), ["F5"]);
        let Outcome::Prompt(conflict) = record(&keys, "read", "Cmd+K") else {
            panic!("held chord asks");
        };
        assert_eq!(conflict.owners, ["lab"]);
        assert_eq!(
            conflict.message(),
            "⌘K is already used by “The Lab”. Replace it?"
        );
        let Outcome::Apply(next) = confirm(&keys, &conflict) else {
            panic!("replace applies");
        };
        assert_eq!(next.keys_for("read"), ["Cmd+K"]);
        assert!(next.keys_for("lab").is_empty());
    }

    #[test]
    fn replace_asks_again_when_a_new_owner_appeared() {
        let keys = Keybindings::default();
        let Outcome::Prompt(conflict) = record(&keys, "read", "Cmd+K") else {
            panic!("held chord asks");
        };
        let mut changed = keys.clone();
        changed.set_replacing("palette", &["Cmd+K"]).unwrap();
        let Outcome::Prompt(again) = confirm(&changed, &conflict) else {
            panic!("new owner asks again");
        };
        assert_eq!(again.owners, ["palette"]);
    }

    #[test]
    fn the_last_key_of_a_must_keep_command_is_not_taken() {
        let mut keys = Keybindings::default();
        keys.set("quit", &["Ctrl+Alt+Q"]).unwrap();
        let Outcome::Notice(message) = record(&keys, "read", "Ctrl+Alt+Q") else {
            panic!("must-keep owner blocks");
        };
        assert!(message.contains("only shortcut for “Quit”"), "{message}");
        assert!(must_keep("quit") && !must_keep("read"));
    }

    #[test]
    fn escape_only_cancels_a_recorder_or_its_conflict() {
        let conflict = Banner::Conflict(Conflict {
            command: "read",
            chord: "Cmd+K".into(),
            owners: vec!["lab"],
        });
        assert_eq!(
            escape_step(&Banner::Recording("read")),
            EscapeStep::CancelRecording
        );
        assert_eq!(escape_step(&conflict), EscapeStep::CancelConflict("read"));
        assert_eq!(escape_step(&Banner::Notice("x".into())), EscapeStep::Pass);
        assert_eq!(escape_step(&Banner::Idle), EscapeStep::Pass);
    }

    #[test]
    fn search_matches_label_group_command_and_keys() {
        let keys = Keybindings::default();
        let commands = |q: &str| -> Vec<&str> {
            visible(&keys, q)
                .into_iter()
                .flat_map(|(_, e)| e.into_iter().map(|e| e.command))
                .collect()
        };
        assert!(commands("read mode").contains(&"read"));
        assert!(commands("ctrl+shift+r").contains(&"read"));
        assert!(commands("review").contains(&"review.next"));
        assert!(commands("zzz-nothing").is_empty());
        assert_eq!(commands("").len(), DEFAULT_COMMANDS.len());
    }
}
