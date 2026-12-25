//! Settings > AI UI and async OAuth PKCE controller for OpenRouter (States 1, 2, and 3,
//! paste-key fallback, credit balance display, and searchable curated model picker).

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::ai::{Connection, Menu, config, pick_model, show_key, show_models};
use super::ai_key::{
    KeyReport, forget_key, render_api_key_row, start_key_edit, store_key_blocking,
};
use super::ai_views::{
    MODEL_MENU_MAX_CHARS, format_model_display_name, model_tooltip_text, plural_model,
};
use super::general::closed;
use super::widgets::{
    ButtonVariant, FIELD_WIDTH, Look, RADIUS_INNER, RADIUS_POPOVER, action_button, check_icon,
    select_trigger, setting_row, text_input_shell,
};
use crate::ai_client::ai_openrouter::{
    self, DEFAULT_PKCE_TIMEOUT, OPENROUTER_CREDITS_PAGE_URL, PkcePair, build_auth_url,
};
use crate::ai_client::{
    self, CancelToken, CloudPreset, DEFAULT_OPENROUTER_MODEL, OPENROUTER_CURATED_MODELS,
    OPENROUTER_KEYCHAIN_ACCOUNT, PkceCancel, PkceError, PkceSession, SystemKeychain, model_in_list,
    openrouter_curated_count, order_openrouter_models,
};
use crate::chrome::palette_from_theme;
use crate::prefs::Prefs;
use crate::text_field::{TextField, TextFieldEvent};

const MODEL_POPOVER_WIDTH: f32 = 276.0;
const MODEL_ROW_HEIGHT: f32 = 26.0;
const MODEL_LIST_MAX_HEIGHT: f32 = 182.0; // 7 exact rows (7 * 26px) so rows never clip mid-line
const OPENROUTER_TRIGGER_MAX_CHARS: usize = 28;

#[derive(Default)]
pub(super) enum OpenRouterAuth {
    #[default]
    Idle,
    Waiting {
        cancel: PkceCancel,
    },
}

/// Persistent OpenRouter Settings > AI state. Cancels any in-flight loopback listener on Drop.
pub(super) struct OpenRouterState {
    pub(super) auth: OpenRouterAuth,
    pub(super) paste_mode: bool,
    pub(super) error: Option<String>,
    pub(super) balance: Option<f64>,
    /// Hermetic-only saved-key state (isolated from non-OpenRouter presets in tests/smoke).
    pub(super) hermetic_key_saved: bool,
    pub(super) model_search: Entity<TextField>,
    pub(super) model_scroll: UniformListScrollHandle,
    theme_id: &'static str,
    flow_id: u64,
    balance_req_id: u64,
    _events: Subscription,
}

impl Drop for OpenRouterState {
    fn drop(&mut self) {
        if let OpenRouterAuth::Waiting { cancel } = &self.auth {
            cancel.cancel();
        }
    }
}

impl OpenRouterState {
    pub(super) fn new(w: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let model_search = cx.new(|cx| {
            let mut f = TextField::new(&crate::design::palette(), cx);
            f.set_placeholder("Search models...");
            f.set_wrap(false);
            f
        });
        let events = cx.subscribe_in(
            &model_search,
            w,
            |this: &mut SettingsWindow, _, ev: &TextFieldEvent, w, cx| match ev {
                TextFieldEvent::Changed(_) => {
                    this.ai
                        .openrouter
                        .model_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
                TextFieldEvent::Cancel => {
                    this.ai.menu = Menu::Closed;
                    this.ai
                        .openrouter
                        .model_search
                        .update(cx, |f, cx| f.set_text_to_end(String::new(), cx));
                    cx.notify();
                }
                TextFieldEvent::Submit => {
                    let query = this.ai.openrouter.model_search.read(cx).text().to_string();
                    if let Some(first) = first_matching_model(&this.ai.models, &query) {
                        this.ai.menu = Menu::Closed;
                        this.ai
                            .openrouter
                            .model_search
                            .update(cx, |f, cx| f.set_text_to_end(String::new(), cx));
                        pick_model(this, first, w, cx);
                    }
                }
                _ => {}
            },
        );
        Self {
            auth: OpenRouterAuth::Idle,
            paste_mode: false,
            error: None,
            balance: None,
            hermetic_key_saved: false,
            model_search,
            model_scroll: UniformListScrollHandle::new(),
            theme_id: "",
            flow_id: 0,
            balance_req_id: 0,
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
        self.model_search.update(cx, |f, cx| {
            f.apply_palette(&palette, ".SystemUIFont", 12.5, 16.0, look.text, look.note);
            cx.notify();
        });
    }

    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.auth, OpenRouterAuth::Waiting { .. })
    }

    pub(super) fn cancel_flow(&mut self) {
        self.flow_id = self.flow_id.wrapping_add(1);
        if let OpenRouterAuth::Waiting { cancel } =
            std::mem::replace(&mut self.auth, OpenRouterAuth::Idle)
        {
            cancel.cancel();
        }
    }

    pub(super) fn clear_search(&mut self, cx: &mut Context<SettingsWindow>) {
        self.model_search
            .update(cx, |f, cx| f.set_text_to_end(String::new(), cx));
    }
}

pub(super) fn is_connected(report: &KeyReport) -> bool {
    report.saved_here || report.from_env
}

pub(super) fn is_zero_balance(balance: Option<f64>) -> bool {
    balance.is_some_and(|b| b < 0.005)
}

pub(super) fn format_connected_status(balance: Option<f64>) -> String {
    match balance {
        Some(amount) => format!("Connected (${:.2})", amount.max(0.0)),
        None => "Connected".to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ModelPickerRow {
    Section(&'static str),
    Model { id: String, curated: bool },
}

fn build_model_picker_rows(models: &[String], query: &str) -> Vec<ModelPickerRow> {
    let source: Vec<String> = if models.is_empty() {
        OPENROUTER_CURATED_MODELS
            .iter()
            .map(|id| (*id).to_string())
            .collect()
    } else {
        order_openrouter_models(models)
    };
    let needle = query.trim().to_ascii_lowercase();
    if !needle.is_empty() {
        return source
            .into_iter()
            .filter(|id| id.to_ascii_lowercase().contains(&needle))
            .map(|id| {
                let curated = OPENROUTER_CURATED_MODELS
                    .iter()
                    .any(|c| id.eq_ignore_ascii_case(c));
                ModelPickerRow::Model { id, curated }
            })
            .collect();
    }
    let curated_len = openrouter_curated_count(&source);
    let mut rows = Vec::with_capacity(source.len() + 2);
    if curated_len > 0 {
        rows.push(ModelPickerRow::Section("Recommended for writing"));
        for id in &source[..curated_len] {
            rows.push(ModelPickerRow::Model {
                id: id.clone(),
                curated: true,
            });
        }
        if curated_len < source.len() {
            rows.push(ModelPickerRow::Section("All models"));
        }
    }
    for id in &source[curated_len..] {
        rows.push(ModelPickerRow::Model {
            id: id.clone(),
            curated: false,
        });
    }
    rows
}

fn first_matching_model(models: &[String], query: &str) -> Option<String> {
    build_model_picker_rows(models, query)
        .into_iter()
        .find_map(|row| match row {
            ModelPickerRow::Model { id, .. } => Some(id),
            ModelPickerRow::Section(_) => None,
        })
}

// ---------------------------------------------------------------------------
// Async PKCE sign-in, cancel, disconnect, and credit balance refresh

pub(super) fn start_connect(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.error = None;
    view.ai.openrouter.paste_mode = false;
    view.ai.key_error = None;
    view.ai.connection = Connection::Idle;
    view.ai.menu = Menu::Closed;

    let mine = view.ai.openrouter.flow_id;
    let cancel = PkceCancel::new();
    view.ai.openrouter.auth = OpenRouterAuth::Waiting {
        cancel: cancel.clone(),
    };

    if !view.shared.is_live() {
        let pair = PkcePair::from_entropy(&[0x54; 32]);
        let auth_url = build_auth_url(43210, pair.challenge());
        view.shared.effects.open_url(&auth_url, cx);
        cx.notify();
        return;
    }

    let live = view.shared.is_live();
    cx.notify();
    cx.spawn(async move |this, cx| {
        let bound = cx
            .background_executor()
            .spawn(async move { PkceSession::bind() })
            .await;
        let session = match bound {
            Ok(session) => session,
            Err(err) => {
                let updated = this.update(cx, |view, cx| {
                    if view.ai.openrouter.flow_id != mine {
                        return;
                    }
                    view.ai.openrouter.auth = OpenRouterAuth::Idle;
                    view.ai.openrouter.error = Some(err.user_message());
                    cx.notify();
                });
                closed("OpenRouter PKCE bind failed", updated);
                return;
            }
        };

        let auth_url = session.auth_url().to_string();
        let opened = this.update(cx, |view, cx| {
            if view.ai.openrouter.flow_id != mine || cancel.is_cancelled() {
                return false;
            }
            view.shared.effects.open_url(&auth_url, cx);
            true
        });
        match opened {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => {
                closed("OpenRouter browser launch", Err(err));
                return;
            }
        }

        let cancel_bg = cancel.clone();
        let outcome = cx
            .background_executor()
            .spawn(async move {
                let code = session.wait_for_code(&cancel_bg, DEFAULT_PKCE_TIMEOUT)?;
                if cancel_bg.is_cancelled() {
                    return Err(PkceError::Cancelled);
                }
                let api_key =
                    ai_openrouter::exchange_code(&code, session.verifier(), &CancelToken::new())?;
                if cancel_bg.is_cancelled() {
                    return Err(PkceError::Cancelled);
                }
                store_key_blocking(live, OPENROUTER_KEYCHAIN_ACCOUNT, Some(&api_key)).map_err(
                    |why| {
                        PkceError::Exchange(format!(
                            "could not save key to {}: {why}",
                            crate::platform::KEY_STORE
                        ))
                    },
                )?;
                let balance = ai_openrouter::fetch_balance(&api_key);
                Ok::<Option<f64>, PkceError>(balance)
            })
            .await;

        let updated = this.update(cx, |view, cx| {
            if view.ai.openrouter.flow_id != mine {
                return;
            }
            view.ai.openrouter.auth = OpenRouterAuth::Idle;
            match outcome {
                Ok(balance) => {
                    view.ai.openrouter.error = None;
                    view.ai.openrouter.paste_mode = false;
                    view.ai.openrouter.balance = balance;
                    view.ai.report.saved_here = true;
                    view.ai.report.note.clear();
                    show_key(view, cx);
                    show_models(view, cx);
                }
                Err(PkceError::Cancelled) => {}
                Err(err) => {
                    view.ai.openrouter.error = Some(err.user_message());
                }
            }
            cx.notify();
        });
        closed("OpenRouter PKCE flow finished", updated);
    })
    .detach();
}

pub(super) fn cancel_connect(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.error = None;
    cx.notify();
}

pub(super) fn disconnect(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.error = None;
    view.ai.openrouter.balance = None;
    view.ai.openrouter.paste_mode = false;
    view.ai.menu = Menu::Closed;
    forget_key(view, cx);
}

/// Fetches OpenRouter's credit balance off the UI thread when OpenRouter is already connected.
pub(super) fn refresh_balance(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.openrouter.balance_req_id = view.ai.openrouter.balance_req_id.wrapping_add(1);
    let mine = view.ai.openrouter.balance_req_id;
    if !view.shared.is_live() {
        return;
    }
    let prefs = view.prefs_snapshot();
    if CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint) != CloudPreset::OpenRouter {
        return;
    }
    let cfg = config(&prefs);
    cx.spawn(async move |this, cx| {
        let balance = cx
            .background_executor()
            .spawn(async move {
                let env: HashMap<String, String> = std::env::vars().collect();
                ai_client::fetch_openrouter_balance(&cfg, &env, &SystemKeychain)
            })
            .await;
        let updated = this.update(cx, |view, cx| {
            if view.ai.openrouter.balance_req_id != mine {
                return;
            }
            view.ai.openrouter.balance = balance;
            cx.notify();
        });
        closed("OpenRouter balance was fetched", updated);
    })
    .detach();
}

#[cfg(feature = "test-support")]
pub(super) fn seed_connected(
    view: &mut SettingsWindow,
    balance: Option<f64>,
    models: Vec<String>,
    selected: Option<String>,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.hermetic_key_saved = true;
    view.ai.openrouter.paste_mode = false;
    view.ai.openrouter.balance = balance;
    view.ai.openrouter.error = None;
    view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
    view.ai.report.saved_here = true;
    view.ai.models = order_openrouter_models(&models);
    if let Some(model) = selected {
        view.ai
            .model
            .update(cx, |f, cx| f.set_text_to_end(model.clone(), cx));
        view.change(cx, |p| p.ai_model = model);
    }
    cx.notify();
}

// ---------------------------------------------------------------------------
// Smoke / QA deterministic states

pub(super) fn apply_smoke_state(
    view: &mut SettingsWindow,
    name: &str,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) -> Option<Menu> {
    let mut set_openrouter_prefs = |view: &mut SettingsWindow, model: &str| {
        match view.shared.prefs.lock() {
            Ok(mut p) => {
                p.ai_provider = "openrouter".to_string();
                p.ai_endpoint.clear();
                p.ai_model = model.to_string();
                p.ai_format = None;
            }
            Err(err) => {
                eprintln!("thoughtbox: prefs lock poisoned during openrouter smoke setup: {err}");
            }
        }
        view.ai.model.update(cx, |f, cx| {
            f.set_text_to_end(model.to_string(), cx);
        });
    };
    let sample_models = || {
        order_openrouter_models(
            &[
                "z-ai/glm-5.3:free",
                "deepseek/deepseek-v4.1-flash",
                "qwen/qwen4-max",
                "google/gemini-helium",
                "google/gemma-4-31b-it:free",
                "moonshotai/kimi-k3",
                "meta-llama/llama-4-maverick",
                "mistralai/mistral-large",
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>(),
        )
    };

    match name {
        "openrouter-disconnected" => {
            set_openrouter_prefs(view, "");
            view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
            view.ai.openrouter.cancel_flow();
            view.ai.openrouter.hermetic_key_saved = false;
            view.ai.openrouter.paste_mode = false;
            view.ai.openrouter.balance = None;
            view.ai.openrouter.error = None;
            view.ai.models.clear();
            Some(Menu::Closed)
        }
        "openrouter-paste-key" => {
            set_openrouter_prefs(view, "");
            view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
            view.ai.openrouter.cancel_flow();
            view.ai.openrouter.hermetic_key_saved = false;
            view.ai.openrouter.paste_mode = true;
            view.ai.openrouter.balance = None;
            view.ai.openrouter.error = None;
            view.ai.key.read(cx).focus_handle().focus(w, cx);
            Some(Menu::Closed)
        }
        "openrouter-waiting" => {
            set_openrouter_prefs(view, "");
            view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
            view.ai.openrouter.hermetic_key_saved = false;
            view.ai.openrouter.paste_mode = false;
            view.ai.openrouter.balance = None;
            view.ai.openrouter.error = None;
            view.ai.openrouter.auth = OpenRouterAuth::Waiting {
                cancel: PkceCancel::new(),
            };
            Some(Menu::Closed)
        }
        "openrouter-connected" | "openrouter-connected-menu" => {
            set_openrouter_prefs(view, DEFAULT_OPENROUTER_MODEL);
            view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
            view.ai.report.saved_here = true;
            view.ai.openrouter.cancel_flow();
            view.ai.openrouter.hermetic_key_saved = true;
            view.ai.openrouter.paste_mode = false;
            view.ai.openrouter.balance = Some(4.82);
            view.ai.openrouter.error = None;
            view.ai.models = sample_models();
            Some(if name == "openrouter-connected-menu" {
                Menu::Model
            } else {
                Menu::Closed
            })
        }
        "openrouter-zero-balance" => {
            set_openrouter_prefs(view, DEFAULT_OPENROUTER_MODEL);
            view.ai.report = KeyReport::pending(CloudPreset::OpenRouter);
            view.ai.report.saved_here = true;
            view.ai.openrouter.cancel_flow();
            view.ai.openrouter.hermetic_key_saved = true;
            view.ai.openrouter.paste_mode = false;
            view.ai.openrouter.balance = Some(0.0);
            view.ai.openrouter.error = None;
            view.ai.models = sample_models();
            Some(Menu::Closed)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Rendering: Account row (States 1, 1b, 2, 3) & Model row (locked / searchable)

pub(super) fn render_account_row(
    view: &SettingsWindow,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.ai;
    let or = &page.openrouter;

    // State 3: Connected
    if is_connected(&page.report) {
        let zero = is_zero_balance(or.balance);
        let status_label = format_connected_status(or.balance);
        let dot_color = if zero { look.warning } else { look.success };
        let status_color = if zero { look.warning } else { look.text };
        let status_chip = div()
            .id("ai-openrouter-status")
            .debug_selector(|| "ai-openrouter-status".to_string())
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(status_color)
            .whitespace_nowrap()
            .child(div().size(px(7.0)).flex_none().rounded_full().bg(dot_color))
            .child(status_label);
        let disconnect_btn = action_button(
            look,
            "ai-openrouter-disconnect",
            ButtonVariant::Secondary,
            true,
            "Disconnect",
            cx.listener(|this, _: &ClickEvent, _, cx| disconnect(this, cx)),
        )
        .debug_selector(|| "ai-openrouter-disconnect".to_string());
        let controls = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(status_chip)
            .child(disconnect_btn);

        let prefix = if page.report.saved_here {
            crate::platform::copy(
                "Stored in Keychain. Top up at ",
                "Stored on this computer. Top up at ",
            )
        } else {
            "Using key from environment. Top up at "
        };
        let subtitle = div()
            .flex()
            .items_center()
            .flex_wrap()
            .line_height(px(14.0))
            .text_size(px(11.0))
            .text_color(look.note)
            .child(prefix)
            .child(
                div()
                    .id("ai-openrouter-credits-link")
                    .debug_selector(|| "ai-openrouter-credits-link".to_string())
                    .cursor_pointer()
                    .text_color(look.note)
                    .underline()
                    .hover(move |s| s.text_color(look.text))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.shared
                            .effects
                            .open_url(OPENROUTER_CREDITS_PAGE_URL, cx);
                    }))
                    .child("openrouter.ai/credits"),
            )
            .child(".");

        return div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(11.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_h(px(28.0))
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .line_height(px(16.0))
                                            .text_color(look.text)
                                            .child("Account"),
                                    )
                                    .child(subtitle),
                            )
                            .child(div().flex_none().child(controls)),
                    ),
            )
            .when(zero, |d| {
                d.child(
                    div()
                        .id("ai-openrouter-zero-balance")
                        .debug_selector(|| "ai-openrouter-zero-balance".to_string())
                        .px(px(14.0))
                        .pb(px(11.0))
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(look.warning)
                        .child("No credits remaining. Top up at openrouter.ai/credits to run cloud models."),
                )
            })
            .when_some(page.key_error.clone(), |d, err| {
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

    // State 2: Waiting for browser sign-in
    if or.is_waiting() {
        let status = div()
            .id("ai-openrouter-waiting")
            .debug_selector(|| "ai-openrouter-waiting".to_string())
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.0))
            .text_color(look.note)
            .whitespace_nowrap()
            .child(
                div()
                    .size(px(6.0))
                    .flex_none()
                    .rounded_full()
                    .bg(look.accent),
            )
            .child("Waiting for browser...");
        let cancel_btn = action_button(
            look,
            "ai-openrouter-cancel",
            ButtonVariant::Secondary,
            true,
            "Cancel",
            cx.listener(|this, _: &ClickEvent, _, cx| cancel_connect(this, cx)),
        )
        .debug_selector(|| "ai-openrouter-cancel".to_string());
        return setting_row(
            look,
            "Account",
            "Finish signing in on openrouter.ai.",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(status)
                .child(cancel_btn),
        );
    }

    // State 1b: Disconnected (inline paste-API-key fallback)
    if or.paste_mode {
        let key_row = render_api_key_row(
            look,
            page.key.clone(),
            &page.report,
            page.key_editing,
            page.connection.key_rejected(),
            page.key_error.as_deref(),
            w,
            cx,
            start_key_edit,
            forget_key,
        );
        let back_link = div()
            .px(px(14.0))
            .mt(px(-5.0))
            .pb(px(10.0))
            .flex()
            .justify_end()
            .child(
                div()
                    .id("ai-openrouter-browser-toggle")
                    .debug_selector(|| "ai-openrouter-browser-toggle".to_string())
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .text_color(look.note)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(look.text).underline())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.ai.openrouter.paste_mode = false;
                        this.ai.key_error = None;
                        this.ai.key.update(cx, |k, cx| k.clear(cx));
                        cx.notify();
                    }))
                    .child("Use browser sign-in"),
            );
        return div().flex().flex_col().child(key_row).child(back_link);
    }

    // State 1a: Disconnected (primary 1-click OAuth PKCE sign-in + quiet paste-key toggle)
    let connect_btn = action_button(
        look,
        "ai-openrouter-connect",
        ButtonVariant::Primary,
        true,
        "Connect OpenRouter",
        cx.listener(|this, _: &ClickEvent, _, cx| start_connect(this, cx)),
    )
    .debug_selector(|| "ai-openrouter-connect".to_string());

    let paste_link = div()
        .id("ai-openrouter-paste-toggle")
        .debug_selector(|| "ai-openrouter-paste-toggle".to_string())
        .text_size(px(11.0))
        .line_height(px(14.0))
        .text_color(look.note)
        .cursor_pointer()
        .hover(move |s| s.text_color(look.text).underline())
        .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
            this.ai.openrouter.paste_mode = true;
            this.ai.openrouter.error = None;
            this.ai.key.update(cx, |k, cx| {
                k.set_placeholder("Paste OpenRouter API key", cx);
                k.focus_handle().focus(w, cx);
            });
            cx.notify();
        }))
        .child("Or paste an API key");

    let right_stack = div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(5.0))
        .child(connect_btn)
        .child(paste_link);

    div()
        .flex()
        .flex_col()
        .child(setting_row(
            look,
            "Account",
            "Opens openrouter.ai in your browser.",
            right_stack,
        ))
        .when_some(or.error.clone(), |d, err| {
            d.child(
                div()
                    .id("ai-openrouter-error")
                    .debug_selector(|| "ai-openrouter-error".to_string())
                    .px(px(14.0))
                    .pb(px(11.0))
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .text_color(look.danger)
                    .child(err),
            )
        })
}

pub(super) fn render_model_row(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.ai;
    if !is_connected(&page.report) {
        return setting_row(look, "Model", "Available after connecting.", Empty)
            .debug_selector(|| "ai-openrouter-model-locked".to_string());
    }

    let current_raw = prefs.ai_model.trim();
    let current = if current_raw.is_empty() || current_raw.eq_ignore_ascii_case("offline-studio") {
        DEFAULT_OPENROUTER_MODEL
    } else {
        current_raw
    };
    let model_mismatch = !page.models.is_empty() && !model_in_list(current, &page.models);
    let (model_note, model_note_color) = if let Some(auto) = page.model_auto_note.as_deref() {
        (auto.to_string(), Some(look.success))
    } else if page.models_loading {
        ("Fetching models...".to_string(), None)
    } else if model_mismatch {
        let count = page.models.len();
        (
            format!("Not found in {count} {}.", plural_model(count)),
            Some(look.warning),
        )
    } else if !page.models.is_empty() {
        let count = page.models.len();
        (format!("{count} {} available.", plural_model(count)), None)
    } else {
        ("Curated writing models ready.".to_string(), None)
    };

    let control = render_searchable_model_picker(view, current, look, w, cx);
    if let Some(tint) = model_note_color {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .px(px(14.0))
            .py(px(11.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(28.0))
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(16.0))
                                    .text_color(look.text)
                                    .child("Model"),
                            )
                            .child(
                                div()
                                    .id("ai-model-note")
                                    .debug_selector(|| "ai-model-note".to_string())
                                    .line_height(px(14.0))
                                    .text_size(px(11.0))
                                    .text_color(tint)
                                    .child(model_note),
                            ),
                    )
                    .child(div().flex_none().child(control)),
            )
    } else {
        setting_row(look, "Model", model_note, control)
    }
}

fn render_searchable_model_picker(
    view: &SettingsWindow,
    current_model: &str,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.ai;
    let open = page.menu == Menu::Model;
    let display = format_model_display_name(current_model, OPENROUTER_TRIGGER_MAX_CHARS);
    let trigger_tip =
        model_tooltip_text(current_model, OPENROUTER_TRIGGER_MAX_CHARS).map(SharedString::from);

    let trigger = select_trigger(
        look,
        "ai-openrouter-model",
        FIELD_WIDTH,
        display.into(),
        open,
        cx.listener(|this, _: &ClickEvent, w, cx| {
            if this.ai.menu == Menu::Model {
                this.ai.menu = Menu::Closed;
                this.ai.openrouter.clear_search(cx);
            } else {
                this.ai.menu = Menu::Model;
                this.ai.openrouter.clear_search(cx);
                this.ai
                    .openrouter
                    .model_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                this.ai
                    .openrouter
                    .model_search
                    .update(cx, |f, cx| f.focus_end(w, cx));
            }
            cx.notify();
        }),
    )
    .when_some(trigger_tip, crate::design::motion::with_tooltip);

    let mut wrap = div().flex().flex_col().child(trigger);
    if !open {
        return wrap;
    }

    let query = page.openrouter.model_search.read(cx).text().to_string();
    let rows: Rc<[ModelPickerRow]> = Rc::from(build_model_picker_rows(&page.models, &query));
    let count = rows.len();
    let selected_id = current_model.to_string();
    let entity = cx.entity();

    let list_height = if count == 0 {
        44.0
    } else {
        (count as f32 * MODEL_ROW_HEIGHT).min(MODEL_LIST_MAX_HEIGHT)
    };

    let list = uniform_list("ai-openrouter-model-list", count, move |range, _, _| {
        let rows = rows.clone();
        range
            .map(|idx| match &rows[idx] {
                ModelPickerRow::Section(title) => div()
                    .id(("ai-or-sec", idx))
                    .h(px(MODEL_ROW_HEIGHT))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.note)
                    .child(*title)
                    .into_any_element(),
                ModelPickerRow::Model { id, curated } => {
                    let picked = id.clone();
                    let entity = entity.clone();
                    let is_selected = id.eq_ignore_ascii_case(&selected_id);
                    let display = format_model_display_name(id, MODEL_MENU_MAX_CHARS + 5);
                    let tip =
                        model_tooltip_text(id, MODEL_MENU_MAX_CHARS + 5).map(SharedString::from);
                    let selector = format!("ai-openrouter-model-item-{idx}");
                    let curated_dot = *curated;
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .mx(px(4.0))
                        .px(px(8.0))
                        .h(px(MODEL_ROW_HEIGHT))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(RADIUS_INNER))
                        .text_size(px(12.5))
                        .line_height(px(16.0))
                        .font_weight(if is_selected {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(look.text)
                        .cursor_pointer()
                        .hover(move |s| s.bg(look.menu_hover_bg))
                        .when_some(tip, crate::design::motion::with_tooltip)
                        .child(
                            div()
                                .w(px(14.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(is_selected, |d| d.child(check_icon(look.text)))
                                .when(!is_selected && curated_dot, |d| {
                                    d.child(
                                        div()
                                            .size(px(4.0))
                                            .rounded_full()
                                            .bg(look.note.opacity(0.6)),
                                    )
                                }),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(display))
                        .on_click(move |_: &ClickEvent, w, cx: &mut App| {
                            let picked = picked.clone();
                            entity.update(cx, |this, cx| {
                                this.ai.menu = Menu::Closed;
                                this.ai.openrouter.clear_search(cx);
                                pick_model(this, picked, w, cx);
                            });
                        })
                        .into_any_element()
                }
            })
            .collect()
    })
    .track_scroll(&page.openrouter.model_scroll)
    .w_full()
    .h(px(list_height));

    let search_focused = page
        .openrouter
        .model_search
        .read(cx)
        .focus_handle()
        .is_focused(w);
    let panel = div()
        .id("ai-openrouter-model-popover")
        .debug_selector(|| "ai-openrouter-model-popover".to_string())
        .occlude()
        .w(px(MODEL_POPOVER_WIDTH))
        .rounded(px(RADIUS_POPOVER))
        .border_1()
        .border_color(look.popover_edge)
        .bg(look.popover_bg)
        .shadow_lg()
        .overflow_hidden()
        .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.ai.menu = Menu::Closed;
            this.ai.openrouter.clear_search(cx);
            cx.notify();
        }))
        .child(
            div()
                .p(px(6.0))
                .border_b_1()
                .border_color(look.divider)
                .child(
                    text_input_shell(look, search_focused, page.openrouter.model_search.clone())
                        .debug_selector(|| "ai-openrouter-model-search".to_string()),
                ),
        )
        .child(
            div()
                .py(px(4.0))
                .relative()
                .child(list)
                .when(count == 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(look.note)
                            .child("No matching models."),
                    )
                }),
        );

    wrap = wrap.child(
        div().relative().h_0().w_full().child(
            deferred(
                anchored()
                    .offset(point(px(FIELD_WIDTH - MODEL_POPOVER_WIDTH), px(4.0)))
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(1),
        ),
    );
    wrap
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn format_connected_status_and_zero_balance_threshold_behave_cleanly() {
        assert_eq!(format_connected_status(None), "Connected");
        assert_eq!(format_connected_status(Some(4.82)), "Connected ($4.82)");
        assert_eq!(format_connected_status(Some(0.0)), "Connected ($0.00)");
        assert_eq!(format_connected_status(Some(-0.2)), "Connected ($0.00)");
        assert!(!is_zero_balance(None));
        assert!(!is_zero_balance(Some(4.82)));
        assert!(is_zero_balance(Some(0.0)));
        assert!(is_zero_balance(Some(0.001)));
    }

    #[test]
    fn model_picker_rows_pin_curated_writing_models_and_filter_catalog() {
        let catalog: Vec<String> = [
            "moonshotai/kimi-k3",
            "deepseek/deepseek-v4.1-flash",
            "meta-llama/llama-4-maverick",
            "z-ai/glm-5.3:free",
            "qwen/qwen4-max",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let rows = build_model_picker_rows(&catalog, "");
        assert_eq!(
            rows,
            vec![
                ModelPickerRow::Section("Recommended for writing"),
                ModelPickerRow::Model {
                    id: "z-ai/glm-5.3:free".into(),
                    curated: true
                },
                ModelPickerRow::Model {
                    id: "deepseek/deepseek-v4.1-flash".into(),
                    curated: true
                },
                ModelPickerRow::Model {
                    id: "qwen/qwen4-max".into(),
                    curated: true
                },
                ModelPickerRow::Section("All models"),
                ModelPickerRow::Model {
                    id: "moonshotai/kimi-k3".into(),
                    curated: false
                },
                ModelPickerRow::Model {
                    id: "meta-llama/llama-4-maverick".into(),
                    curated: false
                },
            ]
        );

        let filtered = build_model_picker_rows(&catalog, "kimi");
        assert_eq!(
            filtered,
            vec![ModelPickerRow::Model {
                id: "moonshotai/kimi-k3".into(),
                curated: false
            }]
        );
    }
}
