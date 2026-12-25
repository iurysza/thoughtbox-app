//! Settings > AI (Direction B: Provider-First Setup).
//!
//! Clean `Cloud | Local` mode switch with built-in provider presets (Google Gemini, OpenAI,
//! Anthropic, LunaRoute, Custom), auto-saving masked Keychain input, automatic `/models` fetch
//! and default model selection, split connection diagnostics, and zero-setup Ollama / LM Studio
//! local server detection.

use std::collections::HashMap;

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::ai_key::{
    KeyEvent, KeyInput, KeyReport, can_persist_real_keychain, cancel_key_edit, handle_key_blur,
    report_key, save_key, start_key_edit, store_key_blocking,
};
use super::ai_openrouter::{self, OpenRouterState};
use super::ai_views::{
    active_engine_subtitle, local_testing_status, plural_model, render_cloud_rows,
    render_connection_banner, render_local_rows, resolve_local_model,
};
use super::general::closed;
use super::widgets::{ButtonVariant, Look, action_button, card, segmented_control, setting_row};
use crate::ai_client::{
    self, AiConfig, AiMode, CloudPreset, ConnectionDiagnostic, DEFAULT_GEMINI_MODEL,
    DEFAULT_KEYCHAIN_ACCOUNT, DetectedLocalServer, DiagnosticTone, KEYCHAIN_SERVICE,
    LocalDetection, LocalServerKind, NoKeychain, Provider, SystemKeychain, Wire,
    is_known_default_model, is_on_this_mac, model_in_list, order_openrouter_models,
    pick_best_model,
};
use crate::chrome::palette_from_theme;
use crate::prefs::Prefs;
use crate::text_field::{TextField, TextFieldEvent};

const STUDIO_MODEL: &str = "offline-studio";

fn wire_id(wire: Wire) -> &'static str {
    match wire {
        Wire::OpenAi => "openai",
        Wire::Anthropic => "anthropic",
    }
}

/// Builds the runtime [`AiConfig`] from `Prefs`.
pub(super) fn config(prefs: &Prefs) -> AiConfig {
    if AiMode::from_provider_str(&prefs.ai_provider) == AiMode::Local {
        let mut cfg = AiConfig::for_provider(Provider::Local);
        let endpoint = prefs.ai_endpoint.trim();
        if !endpoint.is_empty() {
            cfg.endpoint = Some(endpoint.to_string());
        }
        let model = prefs.ai_model.trim();
        if !model.is_empty() && model != STUDIO_MODEL {
            cfg.model = Some(model.to_string());
        }
        cfg.format = Some("openai".to_string());
        cfg.local_fallback = false;
        return cfg;
    }

    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    let mut cfg = AiConfig::for_provider(preset.provider());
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
    cfg.local_fallback = prefs.ai_local_fallback;
    cfg
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Closed,
    Provider,
    Format,
    Model,
    LocalModel,
}

pub(super) enum Connection {
    Idle,
    Testing {
        headline: String,
        detail: Option<String>,
    },
    Report(ConnectionDiagnostic),
}

impl Connection {
    pub(super) fn key_rejected(&self) -> bool {
        matches!(self, Self::Report(diag) if diag.key_rejected)
    }
}

/// State of the AI page that outlives one render.
pub(super) struct AiPage {
    pub(super) key: Entity<KeyInput>,
    pub(super) address: Entity<TextField>,
    pub(super) model: Entity<TextField>,
    theme_id: &'static str,
    pub(super) menu: Menu,
    pub(super) report: KeyReport,
    pub(super) models: Vec<String>,
    pub(super) models_loading: bool,
    pub(super) model_auto_note: Option<String>,
    pub(super) key_editing: bool,
    pub(super) key_error: Option<String>,
    /// In-memory saved key flag used only when Keychain is disabled (hermetic tests/smoke).
    pub(super) hermetic_key_saved: bool,
    pub(super) openrouter: OpenRouterState,
    pub(super) endpoint_expanded: bool,
    last_cloud_preset: CloudPreset,
    last_cloud_endpoint: String,
    last_cloud_model: String,
    last_local_endpoint: String,
    last_local_model: String,
    pub(super) local_detection: LocalDetection,
    local_scanning: bool,
    local_auto_note: Option<String>,
    pub(super) connection: Connection,
    lookups: u64,
    listings: u64,
    local_scans: u64,
    _events: Vec<Subscription>,
}

impl AiPage {
    pub(super) fn new(prefs: &Prefs, w: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let mode = AiMode::from_provider_str(&prefs.ai_provider);
        let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
        let report = KeyReport::pending(preset);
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
        let key = cx.new(|cx| KeyInput::new(w, cx));
        let shown_address = if mode == AiMode::Local {
            ""
        } else {
            prefs.ai_endpoint.as_str()
        };
        let address = text_field(shown_address, &report.address, cx);
        let shown_model = if mode == AiMode::Local || prefs.ai_model.trim() == STUDIO_MODEL {
            ""
        } else {
            prefs.ai_model.as_str()
        };
        let model = text_field(shown_model, &report.model, cx);
        let address_focus = address.read(cx).focus_handle();
        let model_focus = model.read(cx).focus_handle();
        let events = vec![
            cx.subscribe_in(
                &key,
                w,
                |this: &mut SettingsWindow, _, ev: &KeyEvent, w, cx| match ev {
                    KeyEvent::Save => {
                        save_key(this, cx);
                    }
                    KeyEvent::Blur => {
                        handle_key_blur(this, cx);
                    }
                    KeyEvent::Cancel => {
                        cancel_key_edit(this, w, cx);
                    }
                },
            ),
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
            report,
            models: Vec::new(),
            models_loading: false,
            model_auto_note: None,
            key_editing: false,
            key_error: None,
            hermetic_key_saved: false,
            openrouter: OpenRouterState::new(w, cx),
            endpoint_expanded: false,
            last_cloud_preset: preset,
            last_cloud_endpoint: if mode == AiMode::Local {
                String::new()
            } else {
                prefs.ai_endpoint.clone()
            },
            last_cloud_model: if mode == AiMode::Local || shown_model.is_empty() {
                preset
                    .default_model()
                    .unwrap_or(DEFAULT_GEMINI_MODEL)
                    .to_string()
            } else {
                shown_model.to_string()
            },
            last_local_endpoint: if mode == AiMode::Local && is_on_this_mac(&prefs.ai_endpoint) {
                prefs.ai_endpoint.clone()
            } else {
                String::new()
            },
            last_local_model: if mode == AiMode::Local && prefs.ai_model.trim() != STUDIO_MODEL {
                prefs.ai_model.clone()
            } else {
                String::new()
            },
            local_detection: LocalDetection::default(),
            local_scanning: false,
            local_auto_note: None,
            connection: Connection::Idle,
            lookups: 0,
            listings: 0,
            local_scans: 0,
            _events: events,
        }
    }

    pub(super) fn sync_theme(
        &mut self,
        prefs: &Prefs,
        look: Look,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.openrouter.sync_theme(prefs, look, cx);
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

    #[cfg(feature = "test-support")]
    pub(super) fn seed_local_detection(&mut self, detection: LocalDetection) {
        self.local_detection = detection;
        self.local_scanning = false;
    }

    /// Esc: cancels key replacement editing or closes an open popup. Returns whether Esc was taken.
    pub(super) fn dismiss_transient(&mut self, cx: &mut Context<SettingsWindow>) -> bool {
        if self.menu != Menu::Closed {
            self.menu = Menu::Closed;
            self.openrouter.clear_search(cx);
            return true;
        }
        if self.key_editing {
            self.key_editing = false;
            self.key.update(cx, |k, cx| {
                k.clear(cx);
                k.set_placeholder("Paste API key", cx);
            });
            return true;
        }
        false
    }
}

fn snapshot(view: &SettingsWindow) -> Prefs {
    view.prefs_snapshot()
}

/// Configures deterministic visual QA states for `--settings-menu <name>`.
pub(super) fn open_smoke_menu(
    view: &mut SettingsWindow,
    name: &str,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    if let Some(menu) = ai_openrouter::apply_smoke_state(view, name, w, cx) {
        view.ai.menu = menu;
        return;
    }
    let seed_models = |page: &mut AiPage, cx: &mut Context<SettingsWindow>| {
        if page.models.is_empty() {
            page.models = [
                "models/gemini-4-hydrogen",
                "models/gemini-embedding-2",
                "models/gemini-embedding-2-preview",
                "models/gemini-flash-latest",
                "models/gemini-robotics-er-2.5-preview",
                "models/gemma-4-26b-a4b-it",
                "claude-sonnet-4-5-20250929",
            ]
            .into_iter()
            .map(str::to_string)
            .collect();
            let sample = page.models[2].clone();
            page.model.update(cx, |f, cx| f.set_text_to_end(sample, cx));
        }
    };
    view.ai.menu = match name {
        "provider" => Menu::Provider,
        "format" => {
            view.ai.endpoint_expanded = true;
            Menu::Format
        }
        "model" | "model-tooltip" => {
            seed_models(&mut view.ai, cx);
            Menu::Model
        }
        "model-trigger" => {
            seed_models(&mut view.ai, cx);
            Menu::Closed
        }
        "key-focused" => {
            view.ai.key.read(cx).focus_handle().focus(w, cx);
            Menu::Closed
        }
        "key-editing" => {
            view.ai.hermetic_key_saved = true;
            view.ai.report.saved_here = true;
            view.ai.report.note.clear();
            start_key_edit(view, w, cx);
            Menu::Closed
        }
        "saved-key" => {
            view.ai.hermetic_key_saved = true;
            view.ai.report.saved_here = true;
            view.ai.report.note.clear();
            view.ai.local_detection = LocalDetection {
                servers: vec![DetectedLocalServer {
                    kind: LocalServerKind::Ollama,
                    base_url: "http://127.0.0.1:11434/v1".to_string(),
                    models: vec!["qwen3.5:27b".to_string()],
                }],
            };
            view.ai.model_auto_note = Some("Auto-selected from 38 models".to_string());
            view.ai.model.update(cx, |f, cx| {
                f.set_text_to_end(DEFAULT_GEMINI_MODEL.to_string(), cx);
            });
            view.ai.connection = Connection::Report(ConnectionDiagnostic {
                tone: DiagnosticTone::Ok,
                headline: "Connected \u{00b7} gemini-4-hydrogen (38 models available)".into(),
                detail: Some("Answered in 0.6 s.".into()),
                suggested_model: None,
                fetched_models: None,
                key_rejected: false,
            });
            Menu::Closed
        }
        "local-testing" => {
            let ollama = DetectedLocalServer {
                kind: LocalServerKind::Ollama,
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                models: vec!["qwen3.5:27b".to_string()],
            };
            let (headline, detail) = local_testing_status(Some(&ollama), "qwen3.5:27b");
            view.ai.local_detection = LocalDetection {
                servers: vec![ollama],
            };
            view.ai.local_scanning = false;
            view.ai.connection = Connection::Testing { headline, detail };
            match view.shared.prefs.lock() {
                Ok(mut p) => {
                    p.ai_provider = "local".to_string();
                    p.ai_endpoint = "http://127.0.0.1:11434/v1".to_string();
                    p.ai_model = "qwen3.5:27b".to_string();
                    p.ai_format = Some("openai".to_string());
                }
                Err(err) => {
                    eprintln!(
                        "thoughtbox: prefs lock poisoned during local-testing smoke setup: {err}"
                    );
                }
            }
            Menu::Closed
        }
        "model-404" => {
            view.ai.hermetic_key_saved = true;
            view.ai.report.saved_here = true;
            view.ai.report.note.clear();
            view.ai
                .model
                .update(cx, |f, cx| f.set_text_to_end("glm-5.3".to_string(), cx));
            view.ai.connection = Connection::Report(ConnectionDiagnostic {
                tone: DiagnosticTone::Warning,
                headline: "Key & URL are valid (38 models found), but model \"glm-5.3\" was not found \u{2014} pick a model above".into(),
                detail: Some("models/glm-5.3 is not found for API version v1beta.".into()),
                suggested_model: Some(DEFAULT_GEMINI_MODEL.to_string()),
                fetched_models: None,
                key_rejected: false,
            });
            Menu::Closed
        }
        "local" => {
            view.ai.local_detection = LocalDetection {
                servers: vec![DetectedLocalServer {
                    kind: LocalServerKind::Ollama,
                    base_url: "http://127.0.0.1:11434/v1".to_string(),
                    models: vec![
                        "llama3.2:latest".to_string(),
                        "qwen2.5:14b".to_string(),
                        "mistral:7b".to_string(),
                    ],
                }],
            };
            view.ai.local_scanning = false;
            match view.shared.prefs.lock() {
                Ok(mut p) => {
                    p.ai_provider = "local".to_string();
                    p.ai_endpoint = "http://127.0.0.1:11434/v1".to_string();
                    p.ai_model = "llama3.2:latest".to_string();
                    p.ai_format = Some("openai".to_string());
                }
                Err(err) => {
                    eprintln!("thoughtbox: prefs lock poisoned during local smoke setup: {err}");
                }
            }
            Menu::Closed
        }
        _ => Menu::Closed,
    };
}

/// Refreshes credentials, models, or local servers when the Settings window opens.
pub(super) fn refresh(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let prefs = snapshot(view);
    match AiMode::from_provider_str(&prefs.ai_provider) {
        AiMode::Cloud => {
            show_key(view, cx);
            show_models(view, cx);
            if CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint)
                == CloudPreset::OpenRouter
            {
                ai_openrouter::refresh_balance(view, cx);
            }
            scan_local(view, cx);
        }
        AiMode::Local => {
            scan_local(view, cx);
        }
    }
}

pub(super) fn show_key(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.lookups += 1;
    let mine = view.ai.lookups;
    let prefs = snapshot(view);
    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    let cfg = config(&prefs);
    let live = view.shared.is_live();
    let hermetic_saved = if preset == CloudPreset::OpenRouter {
        view.ai.openrouter.hermetic_key_saved
    } else {
        view.ai.hermetic_key_saved
    };
    cx.spawn(async move |this, cx| {
        let mut report = cx
            .background_executor()
            .spawn(async move {
                if live {
                    let env: HashMap<String, String> = std::env::vars().collect();
                    report_key(&cfg, preset, &env, &SystemKeychain)
                } else {
                    report_key(&cfg, preset, &HashMap::new(), &NoKeychain)
                }
            })
            .await;
        if !live && hermetic_saved {
            report.saved_here = true;
            report.note.clear();
        }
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

pub(super) fn show_models(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.listings += 1;
    let mine = view.ai.listings;
    if !view.shared.is_live() {
        view.ai.models_loading = false;
        return;
    }
    let prefs = snapshot(view);
    if AiMode::from_provider_str(&prefs.ai_provider) != AiMode::Cloud {
        view.ai.models_loading = false;
        return;
    }
    view.ai.models_loading = true;
    cx.notify();
    let cfg = config(&prefs);
    let effects = view.shared.effects.clone();
    cx.spawn(async move |this, cx| {
        let names = cx
            .background_executor()
            .spawn(async move { effects.ai_client(&cfg).list_models() })
            .await;
        let updated = this.update(cx, |view, cx| {
            if view.ai.listings != mine {
                return;
            }
            apply_fetched_models(view, names, cx);
        });
        closed("the models were listed", updated);
    })
    .detach();
}

/// Applies freshly fetched `/models` and auto-picks a valid model when current `ai_model` is empty
/// or missing from the returned list (preferring `gemini-4-hydrogen` on Google Gemini).
pub(super) fn apply_fetched_models(
    view: &mut SettingsWindow,
    names: Vec<String>,
    cx: &mut Context<SettingsWindow>,
) {
    let prefs = snapshot(view);
    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    view.ai.models_loading = false;
    view.ai.models = if preset == CloudPreset::OpenRouter {
        order_openrouter_models(&names)
    } else {
        names
    };
    if view.ai.models.is_empty() {
        view.ai.model_auto_note = None;
        cx.notify();
        return;
    }
    let current = prefs.ai_model.trim();
    if current.is_empty() || !model_in_list(current, &view.ai.models) {
        if let Some(best) = pick_best_model(Some(preset), &view.ai.models) {
            let total = view.ai.models.len();
            view.ai
                .model
                .update(cx, |f, cx| f.set_text_to_end(best.clone(), cx));
            view.change(cx, |p| p.ai_model = best);
            view.ai.model_auto_note = Some(format!(
                "Auto-selected from {total} {}",
                plural_model(total)
            ));
        }
    } else {
        view.ai.model_auto_note = None;
    }
    cx.notify();
}

fn scan_local(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.ai.local_scans += 1;
    let mine = view.ai.local_scans;
    if !view.shared.is_live() {
        view.ai.local_scanning = false;
        apply_local_detection(view, view.ai.local_detection.clone(), cx);
        return;
    }
    view.ai.local_scanning = true;
    cx.notify();
    cx.spawn(async move |this, cx| {
        let detected = cx
            .background_executor()
            .spawn(async move { ai_client::detect_local_fresh() })
            .await;
        let updated = this.update(cx, |view, cx| {
            if view.ai.local_scans != mine {
                return;
            }
            apply_local_detection(view, detected, cx);
        });
        closed("local AI servers were scanned", updated);
    })
    .detach();
}

fn apply_local_detection(
    view: &mut SettingsWindow,
    detected: LocalDetection,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai.local_scanning = false;
    view.ai.local_detection = detected;
    let prefs = snapshot(view);
    if AiMode::from_provider_str(&prefs.ai_provider) != AiMode::Local {
        cx.notify();
        return;
    }
    let chosen = view
        .ai
        .local_detection
        .server_for_endpoint(&prefs.ai_endpoint)
        .filter(|s| !s.models.is_empty())
        .or_else(|| view.ai.local_detection.primary_with_models())
        .cloned();
    if let Some(server) = chosen {
        sync_local_server_selection(view, &server, cx);
    } else {
        view.ai.local_auto_note = None;
        cx.notify();
    }
}

fn sync_local_server_selection(
    view: &mut SettingsWindow,
    server: &DetectedLocalServer,
    cx: &mut Context<SettingsWindow>,
) {
    let prefs = snapshot(view);
    let current = prefs.ai_model.trim();
    let model_valid = !current.is_empty() && server.models.iter().any(|m| m == current);
    let next_model = if model_valid {
        view.ai.local_auto_note = None;
        current.to_string()
    } else if let Some(first) = server.models.first() {
        let count = server.models.len();
        view.ai.local_auto_note = Some(format!(
            "Auto-selected from {count} local {}",
            plural_model(count)
        ));
        first.clone()
    } else {
        view.ai.local_auto_note = None;
        String::new()
    };
    let next_endpoint = server.base_url.clone();
    view.ai.last_local_endpoint = next_endpoint.clone();
    view.ai.last_local_model = next_model.clone();
    if prefs.ai_endpoint != next_endpoint
        || prefs.ai_model != next_model
        || prefs.ai_format.as_deref() != Some("openai")
    {
        view.change(cx, |p| {
            p.ai_provider = "local".to_string();
            p.ai_endpoint = next_endpoint;
            p.ai_model = next_model;
            p.ai_format = Some("openai".to_string());
        });
    }
    cx.notify();
}

fn pick_mode(view: &mut SettingsWindow, mode: AiMode, cx: &mut Context<SettingsWindow>) {
    let prefs = snapshot(view);
    if AiMode::from_provider_str(&prefs.ai_provider) == mode {
        return;
    }
    view.ai.menu = Menu::Closed;
    view.ai.connection = Connection::Idle;
    view.ai.key_editing = false;
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.paste_mode = false;
    view.ai.openrouter.error = None;
    match mode {
        AiMode::Local => {
            let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
            view.ai.last_cloud_preset = preset;
            if !is_on_this_mac(&prefs.ai_endpoint) {
                view.ai.last_cloud_endpoint = prefs.ai_endpoint.clone();
            }
            if !prefs.ai_model.trim().is_empty() {
                view.ai.last_cloud_model = prefs.ai_model.clone();
            }
            let server = view
                .ai
                .local_detection
                .server_for_endpoint(&view.ai.last_local_endpoint)
                .filter(|s| !s.models.is_empty())
                .or_else(|| view.ai.local_detection.primary_with_models())
                .cloned();
            let (next_endpoint, next_model) = if let Some(srv) = server {
                let picked = resolve_local_model(&srv, &view.ai.last_local_model)
                    .unwrap_or_default()
                    .to_string();
                (srv.base_url, picked)
            } else {
                (
                    view.ai.last_local_endpoint.clone(),
                    view.ai.last_local_model.clone(),
                )
            };
            view.change(cx, |p| {
                p.ai_provider = "local".to_string();
                p.ai_endpoint = next_endpoint;
                p.ai_model = next_model;
                p.ai_format = Some("openai".to_string());
            });
            scan_local(view, cx);
        }
        AiMode::Cloud => {
            if is_on_this_mac(&prefs.ai_endpoint) {
                view.ai.last_local_endpoint = prefs.ai_endpoint.clone();
            }
            if !prefs.ai_model.trim().is_empty() {
                view.ai.last_local_model = prefs.ai_model.clone();
            }
            let preset = view.ai.last_cloud_preset;
            let restored_endpoint = if is_on_this_mac(&view.ai.last_cloud_endpoint) {
                String::new()
            } else {
                view.ai.last_cloud_endpoint.clone()
            };
            let restored_model = if view.ai.last_cloud_model.trim().is_empty() {
                preset.default_model().unwrap_or("").to_string()
            } else {
                view.ai.last_cloud_model.clone()
            };
            view.ai.address.update(cx, |f, cx| {
                f.set_placeholder(
                    preset
                        .default_address()
                        .unwrap_or("https://api.example.com/v1")
                        .to_string(),
                );
                f.set_text_to_end(restored_endpoint.clone(), cx);
            });
            view.ai.model.update(cx, |f, cx| {
                f.set_placeholder(preset.default_model().unwrap_or("model-id").to_string());
                f.set_text_to_end(restored_model.clone(), cx);
            });
            view.ai.report = KeyReport::pending(preset);
            let hermetic_saved = if preset == CloudPreset::OpenRouter {
                view.ai.openrouter.hermetic_key_saved
            } else {
                view.ai.hermetic_key_saved
            };
            if hermetic_saved {
                view.ai.report.saved_here = true;
                view.ai.report.note.clear();
            }
            view.change(cx, |p| {
                p.ai_provider = preset.id().to_string();
                p.ai_endpoint = restored_endpoint;
                p.ai_model = restored_model;
                p.ai_format = None;
            });
            show_key(view, cx);
            show_models(view, cx);
            if preset == CloudPreset::OpenRouter {
                ai_openrouter::refresh_balance(view, cx);
            }
        }
    }
}

pub(super) fn pick_cloud_preset(
    view: &mut SettingsWindow,
    preset: CloudPreset,
    cx: &mut Context<SettingsWindow>,
) {
    let prefs = snapshot(view);
    let prev = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    view.ai.last_cloud_preset = preset;
    view.ai.menu = Menu::Closed;
    view.ai.connection = Connection::Idle;
    view.ai.models.clear();
    view.ai.model_auto_note = None;
    view.ai.openrouter.cancel_flow();
    view.ai.openrouter.paste_mode = false;
    view.ai.openrouter.error = None;
    view.ai.report = KeyReport::pending(preset);
    let hermetic_saved = if preset == CloudPreset::OpenRouter {
        view.ai.openrouter.hermetic_key_saved
    } else {
        view.ai.hermetic_key_saved
    };
    if hermetic_saved {
        view.ai.report.saved_here = true;
    }
    if preset != CloudPreset::Custom {
        view.ai.endpoint_expanded = false;
    }

    let next_endpoint = if preset == CloudPreset::Custom {
        if prev == CloudPreset::Custom {
            prefs.ai_endpoint.clone()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let current_model = prefs.ai_model.trim();
    let next_model = if preset == CloudPreset::Custom {
        if is_known_default_model(current_model) {
            String::new()
        } else {
            current_model.to_string()
        }
    } else if prev != preset || current_model.is_empty() || is_known_default_model(current_model) {
        preset.default_model().unwrap_or("").to_string()
    } else {
        current_model.to_string()
    };

    view.ai.address.update(cx, |f, cx| {
        f.set_placeholder(
            preset
                .default_address()
                .unwrap_or("https://api.example.com/v1")
                .to_string(),
        );
        f.set_text_to_end(next_endpoint.clone(), cx);
    });
    view.ai.model.update(cx, |f, cx| {
        f.set_placeholder(preset.default_model().unwrap_or("model-id").to_string());
        f.set_text_to_end(next_model.clone(), cx);
    });
    view.ai.last_cloud_endpoint = next_endpoint.clone();
    view.ai.last_cloud_model = next_model.clone();
    view.change(cx, |p| {
        p.ai_provider = preset.id().to_string();
        p.ai_endpoint = next_endpoint;
        p.ai_model = next_model;
        p.ai_format = None;
    });
    show_key(view, cx);
    show_models(view, cx);
    if preset == CloudPreset::OpenRouter {
        ai_openrouter::refresh_balance(view, cx);
    }
}

fn save_address(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let typed = view.ai.address.read(cx).text().trim().to_string();
    let prefs = snapshot(view);
    if typed == prefs.ai_endpoint {
        return;
    }
    view.ai.last_cloud_endpoint = typed.clone();
    view.ai.connection = Connection::Idle;
    view.change(cx, |p| {
        p.ai_endpoint = typed;
    });
    show_key(view, cx);
    show_models(view, cx);
}

pub(super) fn save_format(
    view: &mut SettingsWindow,
    format: Option<Wire>,
    cx: &mut Context<SettingsWindow>,
) {
    let format = format.map(|w| wire_id(w).to_string());
    if format == snapshot(view).ai_format {
        return;
    }
    view.ai.connection = Connection::Idle;
    view.change(cx, |p| p.ai_format = format);
    show_key(view, cx);
    show_models(view, cx);
}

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
    view.ai.model_auto_note = None;
    view.ai.last_cloud_model = typed.clone();
    view.change(cx, |p| p.ai_model = typed);
}

pub(super) fn pick_model(
    view: &mut SettingsWindow,
    name: String,
    w: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    view.ai
        .model
        .update(cx, |f, cx| f.set_text_to_end(name.clone(), cx));
    view.ai.model_auto_note = None;
    view.ai.last_cloud_model = name.clone();
    view.change(cx, |p| p.ai_model = name);
    if matches!(
        view.ai.connection,
        Connection::Report(ConnectionDiagnostic {
            tone: DiagnosticTone::Warning,
            suggested_model: Some(_),
            ..
        })
    ) {
        view.ai.connection = Connection::Idle;
    }
    if view.ai.model.read(cx).focus_handle().is_focused(w) {
        view.focus.focus(w, cx);
    }
    cx.notify();
}

fn pick_local_server(view: &mut SettingsWindow, index: usize, cx: &mut Context<SettingsWindow>) {
    if let Some(server) = view.ai.local_detection.servers.get(index).cloned() {
        view.ai.connection = Connection::Idle;
        sync_local_server_selection(view, &server, cx);
    }
}

fn pick_local_model(view: &mut SettingsWindow, name: String, cx: &mut Context<SettingsWindow>) {
    view.ai.local_auto_note = None;
    view.ai.last_local_model = name.clone();
    view.ai.connection = Connection::Idle;
    view.change(cx, |p| p.ai_model = name);
    cx.notify();
}

/// Runs split connection diagnostics off the UI thread (flushing any unsaved Cloud key/address/model
/// first so Test never races with Keychain save — and never touching Cloud fields in Local mode).
fn test_connection(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    if matches!(view.ai.connection, Connection::Testing { .. }) {
        return;
    }
    let initial_mode = AiMode::from_provider_str(&snapshot(view).ai_provider);
    let pending_key = if initial_mode == AiMode::Cloud {
        let key = view.ai.key.update(cx, |k, cx| k.take(cx));
        save_address(view, cx);
        save_model(view, cx);
        key
    } else {
        None
    };

    let prefs = snapshot(view);
    let mode = AiMode::from_provider_str(&prefs.ai_provider);
    let preset = (mode == AiMode::Cloud)
        .then(|| CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint));
    let active_local = (mode == AiMode::Local).then(|| {
        view.ai
            .local_detection
            .server_for_endpoint(&prefs.ai_endpoint)
            .or_else(|| view.ai.local_detection.primary())
    });
    let active_local = active_local.flatten();
    let provider_label = match preset {
        Some(p) => p.label().to_string(),
        None => active_local
            .map_or("Local server", |s| s.kind.name())
            .to_string(),
    };
    let cached_models = match mode {
        AiMode::Cloud => view.ai.models.clone(),
        AiMode::Local => active_local.map(|s| s.models.clone()).unwrap_or_default(),
    };
    let (testing_headline, testing_detail) = match mode {
        AiMode::Cloud => ("Checking connection\u{2026}".to_string(), None),
        AiMode::Local => local_testing_status(active_local, &prefs.ai_model),
    };

    view.ai.key_editing = false;
    view.ai.connection = Connection::Testing {
        headline: testing_headline,
        detail: testing_detail,
    };
    cx.notify();

    let mut cfg = config(&prefs);
    if mode == AiMode::Local
        && let Some(server) = active_local
    {
        cfg.endpoint = Some(server.base_url.clone());
        cfg.model = resolve_local_model(server, &prefs.ai_model).map(str::to_string);
    }
    let effects = view.shared.effects.clone();
    let persist_keychain = can_persist_real_keychain(&view.shared);
    let live = view.shared.is_live();
    let keychain_account = preset.map_or(DEFAULT_KEYCHAIN_ACCOUNT, CloudPreset::keychain_account);

    cx.spawn(async move |this, cx| {
        let (key_save_err, diag) = cx
            .background_executor()
            .spawn(async move {
                if let Some(typed) = pending_key
                    && persist_keychain
                    && let Err(why) = store_key_blocking(live, keychain_account, Some(&typed))
                {
                    return (
                        Some(format!(
                            "Could not save key to {}: {why}",
                            crate::platform::KEY_STORE
                        )),
                        ConnectionDiagnostic {
                            tone: DiagnosticTone::Error,
                            headline: format!(
                                "Could not save key to {}: {why}",
                                crate::platform::KEY_STORE
                            ),
                            detail: None,
                            suggested_model: None,
                            fetched_models: None,
                            key_rejected: false,
                        },
                    );
                }
                let client = effects.ai_client(&cfg);
                let diag = client.diagnose_connection(&provider_label, preset, &cached_models);
                (None, diag)
            })
            .await;
        let updated = this.update(cx, |view, cx| {
            view.ai.key_error = key_save_err;
            if let Some(fetched) = diag.fetched_models.clone()
                && !fetched.is_empty()
                && mode == AiMode::Cloud
            {
                view.ai.models = fetched;
            }
            view.ai.connection = Connection::Report(diag);
            if mode == AiMode::Cloud {
                show_key(view, cx);
            }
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
    let mode = AiMode::from_provider_str(&prefs.ai_provider);
    let mode_idx = match mode {
        AiMode::Cloud => 0,
        AiMode::Local => 1,
    };
    let use_note = active_engine_subtitle(
        prefs,
        &page.report,
        &page.local_detection,
        page.local_scanning,
    );
    let mut service_rows = vec![setting_row(
        look,
        "Use",
        use_note,
        segmented_control(
            look,
            "ai-mode",
            &["Cloud", "Local"],
            mode_idx,
            |this, idx, cx| {
                let next = if idx == 0 {
                    AiMode::Cloud
                } else {
                    AiMode::Local
                };
                pick_mode(this, next, cx);
            },
            cx,
        ),
    )];

    match mode {
        AiMode::Cloud => {
            render_cloud_rows(view, prefs, look, w, cx, &mut service_rows);
        }
        AiMode::Local => {
            let active_server = page
                .local_detection
                .server_for_endpoint(&prefs.ai_endpoint)
                .or_else(|| page.local_detection.primary());
            service_rows.extend(render_local_rows(
                look,
                &page.local_detection,
                page.local_scanning,
                active_server,
                &prefs.ai_model,
                page.local_auto_note.as_deref(),
                page.menu,
                cx,
                scan_local,
                pick_local_server,
                pick_local_model,
            ));
        }
    }

    let testing = matches!(page.connection, Connection::Testing { .. });
    let test_note = match mode {
        AiMode::Cloud => "Verify key, endpoint, and model.",
        AiMode::Local => "Verify server and model.",
    };
    let test_button = action_button(
        look,
        "ai-test",
        ButtonVariant::Secondary,
        !testing,
        if testing { "Testing\u{2026}" } else { "Test" },
        cx.listener(|this, _: &ClickEvent, _, cx| test_connection(this, cx)),
    )
    .debug_selector(|| "ai-test".to_string());
    let banner = render_connection_banner(look, &page.connection, cx, |this, model, w, cx| {
        pick_model(this, model, w, cx);
    });

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(card(look, "Service", service_rows))
        .child(card(
            look,
            "Connection",
            vec![
                div()
                    .flex()
                    .flex_col()
                    .child(setting_row(look, "Test connection", test_note, test_button))
                    .children(banner),
            ],
        ))
}
