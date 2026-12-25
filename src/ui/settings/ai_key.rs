//! Secure API key input, macOS Keychain persistence, key status reporting, and masked saved UI
//! for Settings -> AI.
//!
//! The API key never enters `Prefs`, logs, or any `Debug` representation. It lives inside
//! [`KeyInput`] only until saved to the login keychain on paste, blur, or Return.

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::ai::{Connection, show_key, show_models};
use super::ai_openrouter;
use super::general::{closed, finish};
use super::widgets::{
    ButtonVariant, CONTROL_HEIGHT, FIELD_WIDTH, Look, RADIUS_CONTROL, action_button, check_icon,
    setting_row, text_input_shell,
};
use crate::ai_client::{
    self, AiConfig, CloudPreset, DEFAULT_GATEWAY, DEFAULT_GATEWAY_MODEL, DEFAULT_GEMINI_MODEL,
    DEFAULT_KEYCHAIN_ACCOUNT, GEMINI_ADDRESS, KEYCHAIN_SERVICE, KeySource, Keychain,
    LEGACY_KEYCHAIN_SERVICE, Provider, Route, SystemKeychain, Wire,
};
use crate::app::SharedApp;
use crate::menubar;
use crate::platform::{KEY_STORE, copy};
use crate::platform_input::primary_held;

const KEY_NAMES: [&str; 2] = ["THOUGHTBOX_API_KEY", "LUNAROUTE_API_KEY"];
const ADDRESS_NAMES: [&str; 3] = [
    "THOUGHTBOX_BASE_URL",
    "WRITEON_BASE_URL",
    "LUNAROUTE_BASE_URL",
];
const KEYCHAIN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyEvent {
    /// Emitted immediately on paste or Return so keys are never left unsaved.
    Save,
    /// Emitted when the secure field loses focus (deferred to avoid parent-entity re-entrancy).
    Blur,
    /// Emitted on Escape to cancel replacement editing and return to the masked saved view.
    Cancel,
}

/// One-line secure field (`NSSecureTextField`-like): draws bullets, auto-saves on paste/blur/Return,
/// never copies, and has no `Debug`.
pub(super) struct KeyInput {
    focus: FocusHandle,
    value: String,
    placeholder: SharedString,
    _blur: Subscription,
}

impl EventEmitter<KeyEvent> for KeyInput {}

impl KeyInput {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let blur = cx.on_blur(&focus, w, |_, _, cx| {
            // Defer emission so blurs triggered inside a `SettingsWindow` click handler never
            // collide with an active mutable borrow on `SettingsWindow`.
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                if let Some(entity) = weak.upgrade() {
                    entity.update(cx, |_, cx| cx.emit(KeyEvent::Blur));
                }
            });
        });
        Self {
            focus,
            value: String::new(),
            placeholder: "Paste API key".into(),
            _blur: blur,
        }
    }

    pub(super) fn set_placeholder(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// Hands over the typed key, trimmed, and empties the field.
    pub(super) fn take(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let typed = std::mem::take(&mut self.value);
        cx.notify();
        let trimmed = typed.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.value.is_empty() {
            self.value.clear();
            cx.notify();
        }
    }

    pub(super) fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let before = self.value.len();
            self.value.extend(text.chars().filter(|c| !c.is_control()));
            cx.notify();
            if self.value.len() > before && !self.value.trim().is_empty() {
                cx.emit(KeyEvent::Save);
            }
        }
    }

    pub(super) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for KeyInput {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(w);
        let empty = self.value.is_empty();
        let palette = crate::design::palette();
        let shown: SharedString = if empty {
            self.placeholder.clone()
        } else {
            "\u{2022}".repeat(self.value.chars().count()).into()
        };
        let caret = || {
            div()
                .id("ai-key-caret")
                .debug_selector(|| "ai-key-caret".to_string())
                .flex_none()
                .w(px(1.5))
                .h(px(15.0))
                .bg(palette.accent_hsla())
        };
        div()
            .id("ai-key-input")
            .debug_selector(|| "ai-key-input".to_string())
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor_text()
            .track_focus(&self.focus)
            .key_context("SecureField")
            .text_size(px(13.0))
            .text_color(if empty {
                palette.dim_text_hsla()
            } else {
                palette.text_hsla()
            })
            .on_action(cx.listener(|this, _: &menubar::PasteAction, _, cx| this.paste(cx)))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if !this.focus.is_focused(w) {
                    return;
                }
                let ks = &e.keystroke;
                let mods = ks.modifiers;
                match ks.key.as_str() {
                    "v" if primary_held(&mods) && !mods.alt => this.paste(cx),
                    "backspace" if mods.platform || mods.alt || primary_held(&mods) => {
                        this.value.clear()
                    }
                    "backspace" => {
                        this.value.pop();
                    }
                    "enter" => cx.emit(KeyEvent::Save),
                    "escape" => {
                        this.value.clear();
                        cx.emit(KeyEvent::Cancel);
                    }
                    _ if mods.platform || mods.control => return,
                    _ => match ks.key_char.as_deref().or_else(|| {
                        (!mods.alt && ks.key.chars().count() == 1).then_some(ks.key.as_str())
                    }) {
                        Some(typed) if !typed.chars().any(char::is_control) => {
                            this.value.push_str(typed);
                        }
                        _ => return,
                    },
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.focus.focus(w, cx)))
            .when(focused && empty, |d| d.child(caret()))
            .child(
                div()
                    .id("ai-key-text")
                    .debug_selector(|| "ai-key-text".to_string())
                    .min_w_0()
                    .truncate()
                    .child(shown),
            )
            .when(focused && !empty, |d| d.child(caret()))
    }
}

/// Saves (`Some`) or removes (`None`) the key in the login keychain, under Thoughtbox's
/// service and the preset's keychain account. Removing the default account also clears the legacy
/// keychain item so it does not resurface via fallback. The key goes through stdin, never the
/// command line. Call off the UI thread.
pub(super) fn store_key_blocking(
    live: bool,
    account: &str,
    key: Option<&str>,
) -> Result<(), String> {
    if !live || !SystemKeychain::enabled() {
        return Err("the keychain is off in this window".into());
    }
    if !cfg!(target_os = "macos") {
        let store = ai_client::linux_store();
        return match key {
            Some(key) => store.store(KEYCHAIN_SERVICE, account, key),
            None => store.remove(KEYCHAIN_SERVICE, account),
        }
        .map_err(|err| err.to_string());
    }
    let res = run_security_keychain(KEYCHAIN_SERVICE, account, key);
    if key.is_none()
        && account == DEFAULT_KEYCHAIN_ACCOUNT
        && res.is_ok()
        && let Err(err) = run_security_keychain(LEGACY_KEYCHAIN_SERVICE, account, None)
    {
        eprintln!("thoughtbox: legacy keychain cleanup skipped: {err}");
    }
    res
}

fn run_security_keychain(service: &str, account: &str, key: Option<&str>) -> Result<(), String> {
    let mut command = Command::new("/usr/bin/security");
    match key {
        Some(_) => command.args([
            "add-generic-password",
            "-U",
            "-s",
            service,
            "-a",
            account,
            "-w",
        ]),
        None => command.args(["delete-generic-password", "-s", service, "-a", account]),
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let (Some(key), Some(mut stdin)) = (key, child.stdin.take()) {
        // `security` asks for the password and then for it again.
        let entered = stdin
            .write_all(key.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.write_all(key.as_bytes()))
            .and_then(|()| stdin.write_all(b"\n"));
        drop(stdin);
        entered.map_err(|e| e.to_string())?;
    }
    match finish(child, KEYCHAIN_DEADLINE) {
        Ok((status, _)) if status.success() => Ok(()),
        // Removing a key that is not there is fine.
        Ok((status, _)) if key.is_none() && status.code() == Some(44) => Ok(()),
        Ok(_) => Err("the keychain refused it".into()),
        Err(err) => Err(format!("the keychain {err}")),
    }
}

pub(super) fn can_persist_real_keychain(shared: &SharedApp) -> bool {
    shared.is_live() && SystemKeychain::enabled()
}

/// What key resolution worked out off the UI thread. Holds no key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeyReport {
    pub(super) note: String,
    pub(super) saved_here: bool,
    pub(super) from_env: bool,
    pub(super) address: String,
    pub(super) model: String,
    pub(super) automatic: Wire,
}

impl KeyReport {
    pub(super) fn pending(preset: CloudPreset) -> Self {
        let address = preset
            .default_address()
            .unwrap_or(GEMINI_ADDRESS)
            .to_string();
        let model = preset
            .default_model()
            .unwrap_or(DEFAULT_GEMINI_MODEL)
            .to_string();
        let automatic = preset
            .default_wire()
            .unwrap_or_else(|| Wire::taken_for(&address));
        Self {
            note: String::new(),
            saved_here: false,
            from_env: false,
            address,
            model,
            automatic,
        }
    }
}

/// Resolves key source and effective preset defaults off the main thread.
pub(super) fn report_key(
    cfg: &AiConfig,
    preset: CloudPreset,
    env: &HashMap<String, String>,
    keychain: &dyn Keychain,
) -> KeyReport {
    let first = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| env.get(*n).map(|v| v.trim()).filter(|v| !v.is_empty()))
            .map(str::to_string)
    };
    let preset_address = preset
        .default_address()
        .map(str::to_string)
        .or_else(|| first(&ADDRESS_NAMES))
        .unwrap_or_else(|| DEFAULT_GATEWAY.into());
    let preset_model = preset
        .default_model()
        .map(str::to_string)
        .or_else(|| first(&["THOUGHTBOX_MODEL", "WRITEON_MODEL"]))
        .unwrap_or_else(|| DEFAULT_GATEWAY_MODEL.into());
    let chosen = cfg
        .endpoint
        .clone()
        .unwrap_or_else(|| preset_address.clone());
    let automatic = preset
        .default_wire()
        .or_else(|| {
            first(&["THOUGHTBOX_API_FORMAT", "WRITEON_API_FORMAT"]).and_then(|f| Wire::named(&f))
        })
        .unwrap_or_else(|| Wire::taken_for(&chosen));

    let mut asked = cfg.clone();
    if matches!(asked.provider, Provider::Offline | Provider::Local) {
        asked.provider = preset.provider();
        asked.api_key_env = asked.provider.default_key_env();
        asked.keychain_account = preset.keychain_account().to_string();
    }
    let source = match ai_client::resolve(&asked, env, keychain) {
        Route::Live(live) => live.key.map(|k| k.source),
        Route::Offline(_) => None,
    };
    let note = match source {
        Some(KeySource::Keychain | KeySource::Environment) => String::new(),
        None if !matches!(preset, CloudPreset::LunaRoute | CloudPreset::OpenRouter)
            && first(&KEY_NAMES[1..]).is_some() =>
        {
            format!(
                "The key in {} is LunaRoute\u{2019}s and is not sent to {}.",
                KEY_NAMES[1],
                preset.label()
            )
        }
        None => String::new(),
    };
    KeyReport {
        note,
        saved_here: source == Some(KeySource::Keychain),
        from_env: source == Some(KeySource::Environment),
        address: preset_address,
        model: preset_model,
        automatic,
    }
}

/// Renders the API key row: one calm single row with masked dots + neutral check glyph + compact
/// `×` remove button when stored in Keychain, or direct-click editable `KeyInput` (saving on
/// paste/blur/Enter, quietly keeping the existing key on Esc or empty blur).
#[expect(
    clippy::too_many_arguments,
    reason = "groups key row state, callbacks, and look tokens without duplicating SettingsWindow borrows"
)]
pub(super) fn render_api_key_row(
    look: Look,
    key_entity: Entity<KeyInput>,
    report: &KeyReport,
    key_editing: bool,
    key_rejected: bool,
    key_error: Option<&str>,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
    on_start_edit: impl Fn(&mut SettingsWindow, &mut Window, &mut Context<SettingsWindow>) + 'static,
    on_remove: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
) -> Div {
    let show_saved_mask = report.saved_here && !key_editing;
    let remove_button = || {
        crate::design::motion::with_tooltip(
            action_button(
                look,
                "ai-remove-key",
                ButtonVariant::IconSquare,
                true,
                "\u{00d7}",
                cx.listener(move |this, _: &ClickEvent, _, cx| on_remove(this, cx)),
            )
            .debug_selector(|| "ai-remove-key".to_string()),
            "Remove API key",
        )
    };
    if show_saved_mask {
        let border_color = if key_rejected {
            look.danger_edge
        } else {
            look.control_edge
        };
        let hover_border = if key_rejected {
            look.danger
        } else {
            look.control_hover_edge
        };
        let masked_box = div()
            .id("ai-key-saved-display")
            .debug_selector(|| "ai-key-saved-display".to_string())
            .flex_1()
            .min_w_0()
            .h(px(CONTROL_HEIGHT))
            .px(px(9.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .rounded(px(RADIUS_CONTROL))
            .border_1()
            .border_color(border_color)
            .bg(look.input_bg)
            .cursor_text()
            .hover(move |s| s.border_color(hover_border))
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| on_start_edit(this, w, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.text)
                    .child("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"),
            )
            .when(!key_rejected, |d| {
                d.child(
                    div()
                        .id("ai-key-saved-check")
                        .debug_selector(|| "ai-key-saved-check".to_string())
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(check_icon(look.note)),
                )
            });
        let control = div()
            .w(px(FIELD_WIDTH))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(masked_box)
            .child(remove_button());
        let subtitle = if key_rejected {
            "Rejected by endpoint. Click to replace."
        } else {
            copy("Stored in Keychain.", "Stored on this computer.")
        };
        return div()
            .flex()
            .flex_col()
            .child(setting_row(look, "API key", subtitle, control))
            .when_some(key_error.map(str::to_string), |d, err| {
                d.child(
                    div()
                        .px(px(14.0))
                        .pb(px(11.0))
                        .text_size(px(11.0))
                        .text_color(look.danger)
                        .child(err),
                )
            });
    }

    let key_focused = key_entity.read(cx).focus_handle().is_focused(w);
    let control = if report.saved_here {
        div()
            .w(px(FIELD_WIDTH))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                text_input_shell(look, key_focused, key_entity)
                    .flex_1()
                    .min_w_0(),
            )
            .child(remove_button())
    } else {
        text_input_shell(look, key_focused, key_entity).w(px(FIELD_WIDTH))
    };
    let subtitle = if !key_editing && report.from_env {
        "Using key from environment."
    } else {
        copy("Stored in Keychain.", "Stored on this computer.")
    };
    let sub_text = key_error
        .map(str::to_string)
        .or_else(|| (!key_editing && !report.note.is_empty()).then(|| report.note.clone()));
    let sub_color = if key_error.is_some() {
        look.danger
    } else {
        look.note
    };
    div()
        .flex()
        .flex_col()
        .child(setting_row(look, "API key", subtitle, control))
        .when_some(sub_text, |d, note| {
            d.child(
                div()
                    .px(px(14.0))
                    .pb(px(11.0))
                    .text_size(px(11.0))
                    .text_color(sub_color)
                    .child(note),
            )
        })
}

/// Saves the key from [`KeyInput`] asynchronously to Keychain, then refreshes key report and
/// fetches `/models` strictly AFTER persistence finishes (avoiding the save/fetch race).
pub(super) fn save_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) -> bool {
    let Some(typed) = view.ai.key.update(cx, |k, cx| {
        let taken = k.take(cx);
        if taken.is_some() {
            k.set_placeholder("Paste API key", cx);
        }
        taken
    }) else {
        return false;
    };
    let prefs = view.prefs_snapshot();
    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    let account = preset.keychain_account();
    view.ai.key_error = None;
    view.ai.key_editing = false;
    view.ai.connection = Connection::Idle;
    if preset == CloudPreset::OpenRouter {
        view.ai.openrouter.paste_mode = false;
        view.ai.openrouter.error = None;
    }
    if !can_persist_real_keychain(&view.shared) {
        if preset == CloudPreset::OpenRouter {
            view.ai.openrouter.hermetic_key_saved = true;
        } else {
            view.ai.hermetic_key_saved = true;
        }
        view.ai.report.saved_here = true;
        view.ai.report.note.clear();
        cx.notify();
        return true;
    }
    let live = view.shared.is_live();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { store_key_blocking(live, account, Some(&typed)) })
            .await;
        let updated = this.update(cx, |view, cx| match res {
            Ok(()) => {
                view.ai.key_error = None;
                view.ai.report.saved_here = true;
                view.ai.report.note.clear();
                show_key(view, cx);
                show_models(view, cx);
                if preset == CloudPreset::OpenRouter {
                    ai_openrouter::refresh_balance(view, cx);
                }
                cx.notify();
            }
            Err(why) => {
                view.ai.key_error = Some(format!("Could not save key to {KEY_STORE}: {why}"));
                cx.notify();
            }
        });
        closed("the API key was saved", updated);
    })
    .detach();
    true
}

pub(super) fn handle_key_blur(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    if save_key(view, cx) {
        return;
    }
    if view.ai.key_editing {
        view.ai.key_editing = false;
        view.ai.key.update(cx, |k, cx| {
            k.clear(cx);
            k.set_placeholder("Paste API key", cx);
        });
        cx.notify();
    }
}

pub(super) fn start_key_edit(
    view: &mut SettingsWindow,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai.key_editing = true;
    view.ai.key_error = None;
    view.ai.key.update(cx, |k, cx| {
        k.clear(cx);
        k.set_placeholder("Paste new API key", cx);
        k.focus_handle().focus(w, cx);
    });
    cx.notify();
}

pub(super) fn cancel_key_edit(
    view: &mut SettingsWindow,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai.key_editing = false;
    view.ai.key_error = None;
    view.ai.key.update(cx, |k, cx| {
        k.clear(cx);
        k.set_placeholder("Paste API key", cx);
    });
    if view.ai.key.read(cx).focus_handle().is_focused(w) {
        view.focus.focus(w, cx);
    }
    cx.notify();
}

pub(super) fn forget_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let prefs = view.prefs_snapshot();
    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    let account = preset.keychain_account();
    view.ai.key_error = None;
    view.ai.key_editing = false;
    view.ai.connection = Connection::Idle;
    view.ai.models.clear();
    view.ai.model_auto_note = None;
    view.ai.key.update(cx, |k, cx| {
        k.clear(cx);
        k.set_placeholder("Paste API key", cx);
    });
    if !can_persist_real_keychain(&view.shared) {
        if preset == CloudPreset::OpenRouter {
            view.ai.openrouter.hermetic_key_saved = false;
            view.ai.openrouter.balance = None;
        } else {
            view.ai.hermetic_key_saved = false;
        }
        view.ai.report.saved_here = false;
        view.ai.report.note.clear();
        cx.notify();
        return;
    }
    let live = view.shared.is_live();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { store_key_blocking(live, account, None) })
            .await;
        let updated = this.update(cx, |view, cx| match res {
            Ok(()) => {
                view.ai.report.saved_here = false;
                if preset == CloudPreset::OpenRouter {
                    view.ai.openrouter.balance = None;
                }
                show_key(view, cx);
                cx.notify();
            }
            Err(why) => {
                view.ai.key_error = Some(format!("Could not remove key from {KEY_STORE}: {why}"));
                cx.notify();
            }
        });
        closed("the API key was removed", updated);
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_client::{DEFAULT_OPENAI_MODEL, MemoryKeychain, NoKeychain};
    use crate::prefs::Prefs;
    use crate::ui::settings::ai::config;
    use core::prelude::v1::test;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn report_names_where_the_key_comes_from_and_never_the_key() {
        let prefs = Prefs::default();
        let saved = MemoryKeychain::with(KEYCHAIN_SERVICE, DEFAULT_KEYCHAIN_ACCOUNT, "sk-secret");
        let report = report_key(
            &config(&prefs),
            CloudPreset::Gemini,
            &HashMap::new(),
            &saved,
        );
        assert!(report.note.is_empty());
        assert!(report.saved_here);
        assert!(!format!("{report:?}").contains("sk-secret"));
        assert_eq!(report.address, GEMINI_ADDRESS);
        assert_eq!(report.model, DEFAULT_GEMINI_MODEL);

        let mut legacy_saved = MemoryKeychain::with(
            LEGACY_KEYCHAIN_SERVICE,
            DEFAULT_KEYCHAIN_ACCOUNT,
            "sk-legacy",
        );
        let report = report_key(
            &config(&prefs),
            CloudPreset::Gemini,
            &HashMap::new(),
            &legacy_saved,
        );
        assert!(report.saved_here);
        assert!(report.note.is_empty());
        legacy_saved.0.insert(
            (KEYCHAIN_SERVICE.into(), DEFAULT_KEYCHAIN_ACCOUNT.into()),
            "sk-new".into(),
        );
        let Route::Live(live) = ai_client::resolve(&config(&prefs), &HashMap::new(), &legacy_saved)
        else {
            panic!("live");
        };
        assert_eq!(
            live.key,
            Some(ai_client::Key::new("sk-new", KeySource::Keychain))
        );

        let report = report_key(
            &config(&prefs),
            CloudPreset::Gemini,
            &env(&[("GEMINI_API_KEY", "sk-env")]),
            &NoKeychain,
        );
        assert!(report.from_env);
        assert!(!report.saved_here);
        assert!(report.note.is_empty());

        let report = report_key(
            &config(&prefs),
            CloudPreset::Gemini,
            &HashMap::new(),
            &NoKeychain,
        );
        assert!(!report.saved_here);
        assert!(!report.from_env);
        assert!(report.note.is_empty());
    }

    #[test]
    fn lunaroute_key_is_kept_from_other_addresses() {
        let prefs = Prefs {
            ai_provider: "custom".into(),
            ai_endpoint: "https://api.example.com/v1".into(),
            ..Prefs::default()
        };
        let report = report_key(
            &config(&prefs),
            CloudPreset::Custom,
            &env(&[("LUNAROUTE_API_KEY", "sk-luna")]),
            &NoKeychain,
        );
        assert!(
            report
                .note
                .starts_with("The key in LUNAROUTE_API_KEY is LunaRoute")
        );
    }

    #[test]
    fn automatic_format_and_preset_defaults_resolve_cleanly() {
        let anthropic = Prefs {
            ai_provider: "anthropic".into(),
            ..Prefs::default()
        };
        assert_eq!(
            report_key(
                &config(&anthropic),
                CloudPreset::Anthropic,
                &HashMap::new(),
                &NoKeychain
            )
            .automatic,
            Wire::Anthropic
        );

        let openai = Prefs {
            ai_provider: "openai".into(),
            ..Prefs::default()
        };
        let rep = report_key(
            &config(&openai),
            CloudPreset::OpenAi,
            &HashMap::new(),
            &NoKeychain,
        );
        assert_eq!(rep.model, DEFAULT_OPENAI_MODEL);
        assert_eq!(rep.automatic, Wire::OpenAi);

        let luna = Prefs {
            ai_provider: "gateway".into(),
            ..Prefs::default()
        };
        assert_eq!(
            report_key(
                &config(&luna),
                CloudPreset::LunaRoute,
                &HashMap::new(),
                &NoKeychain
            )
            .address,
            DEFAULT_GATEWAY
        );

        // OpenRouter uses isolated OPENROUTER_API_KEY in Keychain and env.
        let openrouter = Prefs {
            ai_provider: "openrouter".into(),
            ..Prefs::default()
        };
        let default_kc =
            MemoryKeychain::with(KEYCHAIN_SERVICE, DEFAULT_KEYCHAIN_ACCOUNT, "sk-gemini");
        let rep = report_key(
            &config(&openrouter),
            CloudPreset::OpenRouter,
            &env(&[
                ("LUNAROUTE_API_KEY", "sk-luna"),
                ("THOUGHTBOX_API_KEY", "sk-tb"),
            ]),
            &default_kc,
        );
        assert!(!rep.saved_here);
        assert!(!rep.from_env);

        let or_kc = MemoryKeychain::with(
            KEYCHAIN_SERVICE,
            crate::ai_client::OPENROUTER_KEYCHAIN_ACCOUNT,
            "sk-or-v1-saved",
        );
        let rep = report_key(
            &config(&openrouter),
            CloudPreset::OpenRouter,
            &HashMap::new(),
            &or_kc,
        );
        assert!(rep.saved_here);
        assert!(!rep.from_env);
        assert_eq!(rep.automatic, Wire::OpenAi);

        // OpenRouter's keychain item never shows up as saved under Gemini.
        let gemini = Prefs::default();
        let rep_gem = report_key(
            &config(&gemini),
            CloudPreset::Gemini,
            &env(&[("OPENROUTER_API_KEY", "sk-or-v1-env")]),
            &or_kc,
        );
        assert!(!rep_gem.saved_here);
        assert!(!rep_gem.from_env);
    }
}
