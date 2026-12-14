//! Settings > AI. Mirrors `SettingsWindowController.swift:1205-1215` (Service and Connection
//! cards) and its handlers (:323-420, :931-945).
//!
//! The API key never enters `Prefs`, logs or a `Debug` string. It is typed into
//! [`KeyInput`], which draws bullets and keeps the value only until it is handed to the login
//! keychain. Hermetic windows never touch the keychain, the environment or the network.

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::general::{closed, finish};
use super::widgets::{
    ButtonVariant, FIELD_WIDTH, Look, SelectItem, action_button, card, chevron_down_icon, select,
    select_menu, setting_row, text_input_shell,
};
use crate::ai_client::{
    self, AiConfig, DEFAULT_GATEWAY, DEFAULT_GATEWAY_MODEL, DEFAULT_KEYCHAIN_ACCOUNT,
    KEYCHAIN_SERVICE, KeySource, Keychain, LEGACY_KEYCHAIN_SERVICE, NoKeychain, Provider, Route,
    SystemKeychain, Wire,
};
use crate::app::SharedApp;
use crate::chrome::palette_from_theme;
use crate::menubar;
use crate::prefs::Prefs;
use crate::text_field::{TextField, TextFieldEvent};

/// Canonical environment variable names (legacy `WRITEON_*` fallbacks are still accepted).
const KEY_NAMES: [&str; 2] = ["THOUGHTBOX_API_KEY", "LUNAROUTE_API_KEY"];
const ADDRESS_NAMES: [&str; 3] = [
    "THOUGHTBOX_BASE_URL",
    "WRITEON_BASE_URL",
    "LUNAROUTE_BASE_URL",
];
/// The model the offline Studio reports; not a model to send to a service.
const STUDIO_MODEL: &str = "offline-studio";
const KEYCHAIN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);
/// Character budget for model rows inside the 230px `select_menu` popover (leaves room for the
/// checkmark gutter so GPUI's trailing `.truncate()` never replaces our middle ellipsis).
const MODEL_MENU_MAX_CHARS: usize = 25;
/// Character budget for the resting model input trigger (198px shell minus padding).
const MODEL_TRIGGER_MAX_CHARS: usize = 24;

/// Strips a leading `"models/"` prefix (common on Gemini endpoints) without altering the stored ID.
pub(crate) fn strip_model_prefix(raw_id: &str) -> &str {
    raw_id
        .strip_prefix("models/")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(raw_id)
}

/// Formats a raw provider model ID for compact display without altering the stored value.
///
/// Strips a leading `"models/"` prefix (common on Gemini endpoints) and middle-truncates overly
/// long names with `…` (~55% head / ~45% tail) on Unicode scalar boundaries so both the model
/// family prefix and distinguishing version/variant suffix remain readable.
pub(crate) fn format_model_display_name(raw_id: &str, max_chars: usize) -> String {
    let stripped = strip_model_prefix(raw_id);
    let chars: Vec<char> = stripped.chars().collect();
    if chars.len() <= max_chars {
        return stripped.to_string();
    }
    match max_chars {
        0 => String::new(),
        1 => "…".to_string(),
        2 => format!("{}…", chars[0]),
        _ => {
            let keep = max_chars - 1;
            let head_len = ((keep * 55) / 100).clamp(1, keep - 1);
            let tail_len = keep - head_len;
            let mut out = String::with_capacity(stripped.len().min(max_chars * 4));
            out.extend(&chars[..head_len]);
            out.push('…');
            out.extend(&chars[chars.len() - tail_len..]);
            out
        }
    }
}

/// Returns the cleaned full model name for a hover tooltip only when the compact display label was
/// truncated. Never includes a leading `"models/"` prefix.
pub(crate) fn model_tooltip_text(raw_id: &str, max_chars: usize) -> Option<String> {
    let cleaned = strip_model_prefix(raw_id);
    let display = format_model_display_name(raw_id, max_chars);
    (display != cleaned).then(|| cleaned.to_string())
}

fn wire_title(wire: Wire) -> &'static str {
    match wire {
        Wire::OpenAi => "OpenAI-style",
        Wire::Anthropic => "Anthropic-style",
    }
}

fn wire_id(wire: Wire) -> &'static str {
    match wire {
        Wire::OpenAi => "openai",
        Wire::Anthropic => "anthropic",
    }
}

/// The config requests use, read from Prefs. The saved key is looked for under Thoughtbox's
/// keychain service (with transparent fallback to legacy `dev.iurysouza.writeon`).
pub(super) fn config(prefs: &Prefs) -> AiConfig {
    let provider = Provider::parse(&prefs.ai_provider).unwrap_or(Provider::Offline);
    let mut cfg = AiConfig::for_provider(provider);
    let model = prefs.ai_model.trim();
    if !model.is_empty() && model != STUDIO_MODEL {
        cfg.model = Some(model.to_string());
    }
    let endpoint = prefs.ai_endpoint.trim();
    if !endpoint.is_empty() {
        cfg.endpoint = Some(endpoint.to_string());
    }
    cfg.format = prefs.ai_format.clone();
    cfg.keychain_service = Some(KEYCHAIN_SERVICE.to_string());
    cfg
}

/// Settings speaks to a service: an offline provider becomes the gateway, and the Studio's
/// model name is dropped so the service's default applies.
fn go_online(p: &mut Prefs) {
    if Provider::parse(&p.ai_provider).is_none_or(|v| v == Provider::Offline) {
        p.ai_provider = "gateway".into();
    }
    if p.ai_model.trim() == STUDIO_MODEL {
        p.ai_model.clear();
    }
}

// ---------------------------------------------------------------------------
// Secure key input
// ---------------------------------------------------------------------------

pub(super) enum KeyEvent {
    Submit,
}

/// A one-line secure field, like `NSSecureTextField`: shows one bullet per character, takes
/// typing and paste, never copies, and has no `Debug`.
pub(super) struct KeyInput {
    focus: FocusHandle,
    value: String,
}

impl EventEmitter<KeyEvent> for KeyInput {}

impl KeyInput {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            value: String::new(),
        }
    }

    /// Hands over the typed key, trimmed, and empties the field.
    fn take(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let typed = std::mem::take(&mut self.value);
        cx.notify();
        let trimmed = typed.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.value.extend(text.chars().filter(|c| !c.is_control()));
            cx.notify();
        }
    }

    fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for KeyInput {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(w);
        let palette = crate::design::palette();
        let shown: SharedString = if self.value.is_empty() {
            "Paste API key".into()
        } else {
            "•".repeat(self.value.chars().count()).into()
        };
        div()
            .id("ai-key-input")
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor_text()
            .track_focus(&self.focus)
            .key_context("SecureField")
            .text_size(px(13.0))
            .text_color(if self.value.is_empty() {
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
                    "v" if mods.platform && !mods.control && !mods.alt => this.paste(cx),
                    "backspace" if mods.platform || mods.alt => this.value.clear(),
                    "backspace" => {
                        this.value.pop();
                    }
                    "enter" => cx.emit(KeyEvent::Submit),
                    _ if mods.platform || mods.control => return,
                    _ => match ks.key_char.as_deref() {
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
            .child(div().truncate().child(shown))
            .when(focused, |d| {
                d.child(div().w(px(1.5)).h(px(15.0)).bg(palette.accent_hsla()))
            })
    }
}

/// Saves (`Some`) or removes (`None`) the key in the login keychain, under Thoughtbox's
/// service. Removing also clears the legacy keychain item so it does not resurface via fallback.
/// The key goes through stdin, never the command line.
fn store_key(shared: &SharedApp, key: Option<&str>) -> Result<(), String> {
    if !shared.is_live() || !SystemKeychain::enabled() {
        return Err("the keychain is off in this window".into());
    }
    let account = DEFAULT_KEYCHAIN_ACCOUNT;
    let res = run_security_keychain(KEYCHAIN_SERVICE, account, key);
    if key.is_none()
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

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

/// What `showKey` worked out (:350-378). Holds no key.
#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyReport {
    note: String,
    saved_here: bool,
    address: String,
    model: String,
    automatic: Wire,
}

impl KeyReport {
    fn pending() -> Self {
        Self {
            note: String::new(),
            saved_here: false,
            address: DEFAULT_GATEWAY.into(),
            model: DEFAULT_GATEWAY_MODEL.into(),
            automatic: Wire::taken_for(DEFAULT_GATEWAY),
        }
    }
}

/// `showKey`, off the main thread: where the key comes from, and the defaults in force.
fn report_key(cfg: &AiConfig, env: &HashMap<String, String>, keychain: &dyn Keychain) -> KeyReport {
    let first = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| env.get(*n).map(|v| v.trim()).filter(|v| !v.is_empty()))
            .map(str::to_string)
    };
    let address = first(&ADDRESS_NAMES).unwrap_or_else(|| DEFAULT_GATEWAY.into());
    let model = first(&["THOUGHTBOX_MODEL", "WRITEON_MODEL"])
        .unwrap_or_else(|| DEFAULT_GATEWAY_MODEL.into());
    let chosen = cfg.endpoint.clone().unwrap_or_else(|| address.clone());
    let automatic = first(&["THOUGHTBOX_API_FORMAT", "WRITEON_API_FORMAT"])
        .and_then(|f| Wire::named(&f))
        .unwrap_or_else(|| Wire::taken_for(&chosen));
    // Asked as the gateway would be, so an offline provider still reports the key.
    let mut asked = cfg.clone();
    if asked.provider == Provider::Offline {
        asked.provider = Provider::Gateway;
        asked.api_key_env = Provider::Gateway.default_key_env();
    }
    let source = match ai_client::resolve(&asked, env, keychain) {
        Route::Live(live) => live.key.map(|k| k.source),
        Route::Offline(_) => None,
    };
    let note = match source {
        Some(KeySource::Keychain) => "Using the key saved here.".to_string(),
        Some(KeySource::Environment) => "Using the key from the app\u{2019}s environment.".into(),
        None if first(&KEY_NAMES[1..]).is_some() => format!(
            "The key in {} is LunaRoute\u{2019}s, and is not sent to this address. Paste one \
             here, or set {}.",
            KEY_NAMES[1], KEY_NAMES[0]
        ),
        None => format!("No key yet. Paste one here, or set {}.", KEY_NAMES[0]),
    };
    KeyReport {
        note,
        saved_here: source == Some(KeySource::Keychain),
        address,
        model,
        automatic,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Closed,
    Format,
    Model,
}

enum Connection {
    Idle,
    Testing,
    Report(String),
}

impl Connection {
    fn note(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Testing => Some("Testing…"),
            Self::Report(note) => Some(note),
        }
    }
}

/// State of the AI page that outlives one render.
pub(super) struct AiPage {
    key: Entity<KeyInput>,
    address: Entity<TextField>,
    model: Entity<TextField>,
    theme_id: &'static str,
    menu: Menu,
    report: KeyReport,
    models: Vec<String>,
    connection: Connection,
    /// Only the latest lookup's and listing's answers are shown.
    lookups: u64,
    listings: u64,
    _events: Vec<Subscription>,
}

impl AiPage {
    pub(super) fn new(prefs: &Prefs, w: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let text_field = |text: &str, ph: &str, cx: &mut Context<SettingsWindow>| {
            let (text, ph) = (text.to_string(), ph.to_string());
            cx.new(|cx| {
                let mut f = TextField::new(&crate::design::palette(), cx);
                f.set_placeholder(ph);
                f.set_wrap(false);
                f.set_text_to_end(text, cx);
                f
            })
        };
        let key = cx.new(KeyInput::new);
        let address = text_field(&prefs.ai_endpoint, DEFAULT_GATEWAY, cx);
        let shown_model = if prefs.ai_model == STUDIO_MODEL {
            ""
        } else {
            &prefs.ai_model
        };
        let model = text_field(shown_model, DEFAULT_GATEWAY_MODEL, cx);
        let address_focus = address.read(cx).focus_handle();
        let model_focus = model.read(cx).focus_handle();
        let events = vec![
            cx.subscribe(&key, |this: &mut SettingsWindow, _, _: &KeyEvent, cx| {
                save_key(this, cx);
            }),
            cx.subscribe(
                &address,
                |this: &mut SettingsWindow, _, ev: &TextFieldEvent, cx| {
                    if *ev == TextFieldEvent::Submit {
                        save_address(this, cx);
                    }
                },
            ),
            cx.subscribe(
                &model,
                |this: &mut SettingsWindow, _, ev: &TextFieldEvent, cx| {
                    if *ev == TextFieldEvent::Submit {
                        save_model(this, cx);
                    }
                },
            ),
            cx.on_blur(&address_focus, w, |this: &mut SettingsWindow, _, cx| {
                save_address(this, cx);
            }),
            cx.on_blur(&model_focus, w, |this: &mut SettingsWindow, _, cx| {
                save_model(this, cx);
            }),
        ];
        Self {
            key,
            address,
            model,
            theme_id: "",
            menu: Menu::Closed,
            report: KeyReport::pending(),
            models: Vec::new(),
            connection: Connection::Idle,
            lookups: 0,
            listings: 0,
            _events: events,
        }
    }

    pub(super) fn sync_theme(
        &mut self,
        prefs: &Prefs,
        look: Look,
        cx: &mut Context<SettingsWindow>,
    ) {
        let theme = prefs.current_theme();
        if self.theme_id == theme.id {
            return;
        }
        self.theme_id = theme.id;
        let palette = palette_from_theme(theme);
        for field in [&self.address, &self.model] {
            field.update(cx, |f, cx| {
                f.apply_palette(&palette, ".SystemUIFont", 13.0, 16.0, look.text, look.note);
                cx.notify();
            });
        }
    }

    pub(super) fn open_smoke_menu(&mut self, name: &str, cx: &mut Context<SettingsWindow>) {
        let seed_models = |page: &mut Self, cx: &mut Context<SettingsWindow>| {
            if page.models.is_empty() {
                page.models = [
                    "models/gemini-embedding-2",
                    "models/gemini-embedding-2-preview",
                    "models/gemini-flash-latest",
                    "models/gemini-robotics-er-2.5-preview",
                    "models/gemini-transcribe-1",
                    "models/gemini-transcribe-live-preview",
                    "models/gemma-4-26b-a4b-it",
                    "models/gemma-4-31b-it",
                    "models/genie-4",
                    "models/lyria-3-clip-preview",
                    "models/lyria-3-pro-preview",
                    "models/lyria-3.5",
                    "models/lyria-realtime-exp",
                    "models/nano-banana-pro-preview",
                    "claude-sonnet-4-5-20250929",
                ]
                .into_iter()
                .map(str::to_string)
                .collect();
                let sample = page.models[1].clone();
                page.model.update(cx, |f, cx| f.set_text_to_end(sample, cx));
            }
        };
        self.menu = match name {
            "format" => Menu::Format,
            "model" | "model-tooltip" => {
                seed_models(self, cx);
                Menu::Model
            }
            "model-trigger" => {
                seed_models(self, cx);
                Menu::Closed
            }
            _ => Menu::Closed,
        };
    }

    #[cfg(feature = "test-support")]
    pub(super) fn seed_models(
        &mut self,
        models: Vec<String>,
        selected: Option<String>,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.models = models;
        if let Some(model) = selected {
            self.model.update(cx, |f, cx| f.set_text_to_end(model, cx));
        }
    }

    /// Esc: closes an open popup. Returns whether Esc was taken.
    pub(super) fn dismiss_transient(&mut self) -> bool {
        std::mem::replace(&mut self.menu, Menu::Closed) != Menu::Closed
    }
}

fn snapshot(view: &SettingsWindow) -> Prefs {
    view.shared
        .prefs
        .lock()
        .map(|p| p.clone())
        .unwrap_or_default()
}

/// Looks up the key and the models again (`show()` -> `showKey`, `showModels`). Call when the
/// window opens.
pub(super) fn refresh(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    show_key(view, cx);
    show_models(view, cx);
}

fn show_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.lookups += 1;
    let mine = view.ai.lookups;
    let cfg = config(&snapshot(view));
    let live = view.shared.is_live();
    cx.spawn(async move |this, cx| {
        let report = cx
            .background_executor()
            .spawn(async move {
                if live {
                    let env: HashMap<String, String> = std::env::vars().collect();
                    report_key(&cfg, &env, &SystemKeychain)
                } else {
                    report_key(&cfg, &HashMap::new(), &NoKeychain)
                }
            })
            .await;
        let updated = this.update(cx, |view, cx| {
            if view.ai.lookups != mine {
                return;
            }
            view.ai.address.update(cx, |f, cx| {
                f.set_placeholder(report.address.clone());
                cx.notify();
            });
            view.ai.model.update(cx, |f, cx| {
                f.set_placeholder(report.model.clone());
                cx.notify();
            });
            view.ai.report = report;
            cx.notify();
        });
        closed("the key was looked up", updated);
    })
    .detach();
}

fn show_models(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.listings += 1;
    let mine = view.ai.listings;
    if !view.shared.is_live() {
        view.ai.models.clear();
        return;
    }
    let client = view.shared.effects.ai_client(&config(&snapshot(view)));
    cx.spawn(async move |this, cx| {
        let names = cx
            .background_executor()
            .spawn(async move { client.list_models() })
            .await;
        let updated = this.update(cx, |view, cx| {
            if view.ai.listings == mine {
                view.ai.models = names;
                cx.notify();
            }
        });
        closed("the models were listed", updated);
    })
    .detach();
}

/// `saveKey`. Returns whether a key was saved.
fn save_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) -> bool {
    let Some(typed) = view.ai.key.update(cx, |k, cx| k.take(cx)) else {
        return false;
    };
    if let Err(why) = store_key(&view.shared, Some(&typed)) {
        view.ai.lookups += 1;
        view.ai.report.note = format!("Could not save key to Keychain: {why}");
        cx.notify();
        return false;
    }
    view.change(cx, go_online);
    show_key(view, cx);
    show_models(view, cx);
    true
}

/// `forgetKey`.
fn forget_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    if let Err(why) = store_key(&view.shared, None) {
        view.ai.lookups += 1;
        view.ai.report.note = format!("Could not remove key from Keychain: {why}");
        cx.notify();
        return;
    }
    show_key(view, cx);
    show_models(view, cx);
}

/// `saveAddress`.
fn save_address(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let typed = view.ai.address.read(cx).text().trim().to_string();
    if typed == snapshot(view).ai_endpoint {
        return;
    }
    view.change(cx, |p| {
        if !typed.is_empty() {
            go_online(p);
        }
        p.ai_endpoint = typed;
    });
    show_key(view, cx);
    show_models(view, cx);
}

/// `saveFormat`.
fn save_format(view: &mut SettingsWindow, format: Option<Wire>, cx: &mut Context<SettingsWindow>) {
    let format = format.map(|w| wire_id(w).to_string());
    if format == snapshot(view).ai_format {
        return;
    }
    view.change(cx, |p| p.ai_format = format);
    show_key(view, cx);
    show_models(view, cx);
}

/// `saveModel`.
fn save_model(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let typed = view.ai.model.read(cx).text().trim().to_string();
    let saved = snapshot(view).ai_model;
    let shown = if saved == STUDIO_MODEL {
        ""
    } else {
        saved.as_str()
    };
    if typed == shown {
        return;
    }
    view.change(cx, |p| p.ai_model = typed);
}

fn pick_model(
    view: &mut SettingsWindow,
    name: String,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai
        .model
        .update(cx, |f, cx| f.set_text_to_end(name, cx));
    save_model(view, cx);
    if view.ai.model.read(cx).focus_handle().is_focused(w) {
        view.focus.focus(w, cx);
    }
}

/// `test`: saves what is typed, then asks the service a one-word question.
fn test_connection(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    if matches!(view.ai.connection, Connection::Testing) {
        return;
    }
    save_key(view, cx);
    save_address(view, cx);
    save_model(view, cx);
    view.ai.connection = Connection::Testing;
    cx.notify();
    let client = view.shared.effects.ai_client(&config(&snapshot(view)));
    cx.spawn(async move |this, cx| {
        let said = cx
            .background_executor()
            .spawn(async move { client.test_connection() })
            .await;
        let updated = this.update(cx, |view, cx| {
            view.ai.connection = Connection::Report(said);
            show_key(view, cx);
            cx.notify();
        });
        closed("the connection test finished", updated);
    })
    .detach();
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

pub(super) fn render(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.ai;
    let chosen = prefs.ai_format.as_deref().and_then(Wire::named);
    let automatic = format!("Automatic: {}", wire_title(page.report.automatic));
    let mut formats = vec![SelectItem::choice(
        automatic.clone(),
        chosen.is_none(),
        |this, _, cx| save_format(this, None, cx),
    )];
    for wire in [Wire::OpenAi, Wire::Anthropic] {
        formats.push(SelectItem::choice(
            wire_title(wire),
            chosen == Some(wire),
            move |this, _, cx| save_format(this, Some(wire), cx),
        ));
    }
    let format_title: SharedString = chosen
        .map_or(automatic, |w| wire_title(w).to_string())
        .into();

    let key_focused = page.key.read(cx).focus_handle().is_focused(w);
    let address_focused = page.address.read(cx).focus_handle().is_focused(w);
    let key_field = text_input_shell(look, key_focused, page.key.clone()).w(px(FIELD_WIDTH));
    let key_line = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(14.0))
        .pb(px(11.0))
        .text_size(px(11.0))
        .text_color(look.note)
        .child(div().flex_1().min_w_0().child(page.report.note.clone()))
        .when(page.report.saved_here, |d| {
            d.child(action_button(
                look,
                "ai-remove-key",
                ButtonVariant::Destructive,
                true,
                "Remove Key",
                cx.listener(|this, _: &ClickEvent, _, cx| forget_key(this, cx)),
            ))
        });

    let show_key_line = !page.report.note.is_empty() || page.report.saved_here;
    let testing = matches!(page.connection, Connection::Testing);
    let test_button = action_button(
        look,
        "ai-test",
        ButtonVariant::Secondary,
        !testing,
        "Test",
        cx.listener(|this, _: &ClickEvent, _, cx| test_connection(this, cx)),
    );

    div()
        .flex()
        .flex_col()
        .gap(px(20.0))
        .child(card(
            look,
            "Service",
            vec![
                div()
                    .flex()
                    .flex_col()
                    .child(setting_row(
                        look,
                        "API key",
                        "Stored in your keychain and never displayed again.",
                        key_field,
                    ))
                    .when(show_key_line, |d| d.child(key_line)),
                setting_row(
                    look,
                    "Address",
                    "API base URL. Leave blank for the default.",
                    text_input_shell(look, address_focused, page.address.clone())
                        .w(px(FIELD_WIDTH)),
                ),
                setting_row(
                    look,
                    "Format",
                    "API protocol for requests.",
                    select(
                        look,
                        "ai-format",
                        format_title,
                        page.menu == Menu::Format,
                        formats,
                        |this, open, _| {
                            this.ai.menu = if open { Menu::Format } else { Menu::Closed };
                        },
                        cx,
                    ),
                ),
                setting_row(
                    look,
                    "Model",
                    "Type a model ID or pick one from the service.",
                    model_combo(view, look, w, cx),
                ),
            ],
        ))
        .child(card(
            look,
            "Connection",
            vec![
                div()
                    .flex()
                    .flex_col()
                    .child(setting_row(
                        look,
                        "Test connection",
                        "Verify the API key, address, format, and model.",
                        test_button,
                    ))
                    .when_some(page.connection.note(), |d, note| {
                        d.child(
                            div()
                                .px(px(14.0))
                                .pb(px(11.0))
                                .text_size(px(11.0))
                                .text_color(look.note)
                                .child(note.to_owned()),
                        )
                    }),
            ],
        ))
}

/// The combo box's input + list of the service's models using shared Settings kit primitives.
fn model_combo(
    view: &SettingsWindow,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.ai;
    let none = page.models.is_empty();
    let model_focus = page.model.read(cx).focus_handle();
    let model_focused = model_focus.is_focused(w);
    let typed = page.model.read(cx).text().to_string();
    let input_child: AnyElement = if model_focused {
        page.model.clone().into_any_element()
    } else {
        let is_placeholder = typed.trim().is_empty();
        let raw_value = if is_placeholder {
            page.report.model.as_str()
        } else {
            typed.trim()
        };
        let display = format_model_display_name(raw_value, MODEL_TRIGGER_MAX_CHARS);
        let tip = model_tooltip_text(raw_value, MODEL_TRIGGER_MAX_CHARS).map(SharedString::from);
        div()
            .id("ai-model-display")
            .debug_selector(|| "ai-model-display".to_string())
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor_text()
            .track_focus(&model_focus)
            .text_size(px(13.0))
            .line_height(px(16.0))
            .text_color(if is_placeholder { look.note } else { look.text })
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                this.ai.model.read(cx).focus_handle().focus(w, cx);
                cx.notify();
            }))
            .when_some(tip, crate::design::motion::with_tooltip)
            .child(div().truncate().child(display))
            .into_any_element()
    };
    let trigger_row = div()
        .w(px(FIELD_WIDTH))
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(
            text_input_shell(look, model_focused, input_child)
                .flex_1()
                .min_w_0(),
        )
        .child(
            action_button(
                look,
                "ai-model-list",
                ButtonVariant::IconSquare,
                !none,
                chevron_down_icon(look.note),
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.ai.menu = Menu::Model;
                    cx.notify();
                }),
            )
            .debug_selector(|| "ai-model-list".to_string()),
        );
    let mut wrap = div().flex().flex_col().child(trigger_row);
    if page.menu == Menu::Model && !none {
        let items: Vec<SelectItem<SettingsWindow>> = page
            .models
            .iter()
            .map(|name| {
                let picked = name.clone();
                let display = format_model_display_name(name, MODEL_MENU_MAX_CHARS);
                let tip = model_tooltip_text(name, MODEL_MENU_MAX_CHARS).map(SharedString::from);
                SelectItem::choice_with_tooltip(display, tip, *name == typed, move |this, w, cx| {
                    pick_model(this, picked.clone(), w, cx);
                })
            })
            .collect();
        wrap = wrap.child(select_menu(
            look,
            "ai-model",
            FIELD_WIDTH,
            items,
            |this, _| this.ai.menu = Menu::Closed,
            cx,
        ));
    }
    wrap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_client::MemoryKeychain;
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
        let report = report_key(&config(&prefs), &HashMap::new(), &saved);
        assert_eq!(report.note, "Using the key saved here.");
        assert!(report.saved_here);
        assert!(!format!("{report:?}").contains("sk-secret"));

        let mut legacy_saved = MemoryKeychain::with(
            LEGACY_KEYCHAIN_SERVICE,
            DEFAULT_KEYCHAIN_ACCOUNT,
            "sk-legacy",
        );
        let report = report_key(&config(&prefs), &HashMap::new(), &legacy_saved);
        assert_eq!(report.note, "Using the key saved here.");
        assert!(report.saved_here);
        // Canonical service takes precedence over legacy when both exist.
        legacy_saved.0.insert(
            (KEYCHAIN_SERVICE.into(), DEFAULT_KEYCHAIN_ACCOUNT.into()),
            "sk-new".into(),
        );
        let mut online = prefs.clone();
        go_online(&mut online);
        let Route::Live(live) =
            ai_client::resolve(&config(&online), &HashMap::new(), &legacy_saved)
        else {
            panic!("live");
        };
        assert_eq!(
            live.key,
            Some(ai_client::Key::new("sk-new", KeySource::Keychain))
        );

        let report = report_key(
            &config(&prefs),
            &env(&[("THOUGHTBOX_API_KEY", "sk-env")]),
            &NoKeychain,
        );
        assert_eq!(
            report.note,
            "Using the key from the app\u{2019}s environment."
        );
        assert!(!report.saved_here);

        let report = report_key(&config(&prefs), &HashMap::new(), &NoKeychain);
        assert_eq!(
            report.note,
            "No key yet. Paste one here, or set THOUGHTBOX_API_KEY."
        );
    }

    #[test]
    fn lunaroute_key_is_kept_from_other_addresses() {
        let prefs = Prefs {
            ai_endpoint: "https://api.example.com/v1".into(),
            ..Prefs::default()
        };
        let report = report_key(
            &config(&prefs),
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
    fn automatic_format_follows_the_address() {
        let prefs = Prefs {
            ai_endpoint: "https://api.anthropic.com".into(),
            ..Prefs::default()
        };
        assert_eq!(
            report_key(&config(&prefs), &HashMap::new(), &NoKeychain).automatic,
            Wire::Anthropic
        );
        assert_eq!(
            report_key(&config(&Prefs::default()), &HashMap::new(), &NoKeychain).address,
            DEFAULT_GATEWAY
        );
    }

    #[test]
    fn going_online_drops_the_studio_model() {
        let mut prefs = Prefs::default();
        go_online(&mut prefs);
        assert_eq!(prefs.ai_provider, "gateway");
        assert!(prefs.ai_model.is_empty());
        assert!(config(&prefs).model.is_none());
    }

    #[test]
    fn format_model_display_name_strips_models_prefix_and_preserves_other_providers() {
        assert_eq!(
            format_model_display_name("models/gemini-transcribe-1", 25),
            "gemini-transcribe-1"
        );
        assert_eq!(
            format_model_display_name("models/gemma-4-26b-a4b-it", 25),
            "gemma-4-26b-a4b-it"
        );
        assert_eq!(
            format_model_display_name("gpt-5.4-mini", 25),
            "gpt-5.4-mini"
        );
        assert_eq!(
            format_model_display_name("claude-opus-4-6", 25),
            "claude-opus-4-6"
        );
        // Bare "models/" is preserved rather than producing an empty string.
        assert_eq!(format_model_display_name("models/", 25), "models/");
    }

    #[test]
    fn format_model_display_name_leaves_exact_fit_untouched() {
        let exact = "nano-banana-pro-preview"; // 23 chars
        assert_eq!(exact.chars().count(), 23);
        assert_eq!(
            format_model_display_name("models/nano-banana-pro-preview", 23),
            exact
        );
        assert_eq!(format_model_display_name(exact, 23), exact);
    }

    #[test]
    fn format_model_display_name_middle_truncates_long_names_with_head_and_tail() {
        let formatted = format_model_display_name("models/gemini-robotics-er-2.5-preview", 25);
        assert_eq!(formatted.chars().count(), 25);
        assert!(!formatted.starts_with("models/"));
        assert!(formatted.contains('…'));
        assert!(formatted.starts_with("gemini-roboti"));
        assert!(formatted.ends_with("2.5-preview"));

        let claude = format_model_display_name("claude-sonnet-4-5-20250929", 23);
        assert_eq!(claude.chars().count(), 23);
        assert!(claude.contains('…'));
        assert!(claude.starts_with("claude-sonne"));
        assert!(claude.ends_with("5-20250929"));
    }

    #[test]
    fn format_model_display_name_is_unicode_safe_and_handles_tiny_budgets() {
        let utf8 = "models/modèle-日本語-🚀-v2-preview-long";
        let truncated = format_model_display_name(utf8, 12);
        assert_eq!(truncated.chars().count(), 12);
        assert!(truncated.starts_with("modèle"));
        assert!(truncated.contains('…'));
        assert!(truncated.ends_with("long"));

        assert_eq!(format_model_display_name(utf8, 0), "");
        assert_eq!(format_model_display_name(utf8, 1), "…");
        assert_eq!(format_model_display_name(utf8, 2), "m…");
        assert_eq!(format_model_display_name(utf8, 3), "m…g");
    }

    #[test]
    fn model_tooltip_text_strips_models_prefix_and_skips_untruncated_names() {
        assert_eq!(
            model_tooltip_text("models/gemini-embedding-2-preview", MODEL_MENU_MAX_CHARS)
                .as_deref(),
            Some("gemini-embedding-2-preview")
        );
        assert_eq!(
            model_tooltip_text("models/gemini-embedding-2-preview", MODEL_TRIGGER_MAX_CHARS)
                .as_deref(),
            Some("gemini-embedding-2-preview")
        );
        assert_eq!(
            model_tooltip_text(
                "models/gemini-robotics-er-2.5-preview",
                MODEL_MENU_MAX_CHARS
            )
            .as_deref(),
            Some("gemini-robotics-er-2.5-preview")
        );
        // Non-truncated Gemini names should not show a redundant tooltip or re-introduce "models/".
        assert_eq!(
            model_tooltip_text("models/gemini-embedding-2", MODEL_MENU_MAX_CHARS),
            None
        );
        assert_eq!(
            model_tooltip_text("models/gemini-flash-latest", MODEL_MENU_MAX_CHARS),
            None
        );
        assert_eq!(
            model_tooltip_text("models/nano-banana-pro-preview", MODEL_TRIGGER_MAX_CHARS),
            None
        );
        // Long non-Gemini names show their full ID; short names omit the tooltip.
        assert_eq!(
            model_tooltip_text("claude-sonnet-4-5-20250929", MODEL_MENU_MAX_CHARS).as_deref(),
            Some("claude-sonnet-4-5-20250929")
        );
        assert_eq!(
            model_tooltip_text("gpt-5.4-mini", MODEL_MENU_MAX_CHARS),
            None
        );
        assert_eq!(model_tooltip_text("models/", MODEL_MENU_MAX_CHARS), None);
    }
}
