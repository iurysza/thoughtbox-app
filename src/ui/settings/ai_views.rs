//! View helpers for Settings -> AI: model display & combo picker, collapsible endpoint disclosure,
//! Local server status & model rows, and split connection diagnostic banners.

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::ai::{Connection, Menu, pick_cloud_preset, pick_model, save_format};
use super::ai_key::{KeyReport, forget_key, render_api_key_row, start_key_edit};
use super::ai_openrouter;
use super::widgets::{
    ButtonVariant, FIELD_WIDTH, Look, RADIUS_CONTROL, SelectItem, action_button, chevron_down_icon,
    chevron_right_icon, segmented_control, select, select_menu, setting_row, text_input_shell,
    toggle_switch,
};
use crate::ai_client::{
    AiMode, CloudPreset, ConnectionDiagnostic, DetectedLocalServer, DiagnosticTone, LocalDetection,
    Wire, host_summary, model_in_list, strip_models_prefix,
};
use crate::prefs::Prefs;

fn wire_title(wire: Wire) -> &'static str {
    match wire {
        Wire::OpenAi => "OpenAI-style",
        Wire::Anthropic => "Anthropic-style",
    }
}

pub(super) fn plural_model(count: usize) -> &'static str {
    if count == 1 { "model" } else { "models" }
}

/// Resolves which model a detected Local server should display/use: matches `selected_model` only
/// when it is actually installed on `server`, otherwise falls back to the server's first model so
/// Cloud model IDs (e.g. `gemini-4-hydrogen`) can never leak into the Local Model picker.
pub(super) fn resolve_local_model<'a>(
    server: &'a DetectedLocalServer,
    selected_model: &str,
) -> Option<&'a str> {
    let trimmed = selected_model.trim();
    if !trimmed.is_empty()
        && let Some(found) = server.models.iter().find(|m| m.as_str() == trimmed)
    {
        return Some(found.as_str());
    }
    server.models.first().map(String::as_str)
}

/// Dynamic subtitle for the active `[Cloud | Local]` `Use` row so it reads as the live engine.
pub(super) fn active_engine_subtitle(
    prefs: &Prefs,
    report: &KeyReport,
    local_detection: &LocalDetection,
    local_scanning: bool,
) -> String {
    match AiMode::from_provider_str(&prefs.ai_provider) {
        AiMode::Cloud => {
            let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
            let label = preset.label();
            let has_key = report.saved_here || report.from_env;
            if preset == CloudPreset::OpenRouter {
                if !has_key {
                    return "Using OpenRouter. Connect to get started.".to_string();
                }
                let raw_model = prefs.ai_model.trim();
                let model =
                    if raw_model.is_empty() || raw_model.eq_ignore_ascii_case("offline-studio") {
                        preset.default_model().unwrap_or(report.model.as_str())
                    } else {
                        raw_model
                    };
                let shown = strip_models_prefix(model);
                return if shown.is_empty() {
                    "Using OpenRouter".to_string()
                } else {
                    format!("Using OpenRouter ({shown})")
                };
            }
            if !has_key {
                return format!("Using {label} \u{00b7} add an API key");
            }
            let raw_model = prefs.ai_model.trim();
            let model = if raw_model.is_empty() || raw_model.eq_ignore_ascii_case("offline-studio")
            {
                preset.default_model().unwrap_or(report.model.as_str())
            } else {
                raw_model
            };
            let shown = strip_models_prefix(model);
            if shown.is_empty() {
                format!("Using {label}")
            } else {
                format!("Using {label} \u{00b7} {shown}")
            }
        }
        AiMode::Local => {
            let active = local_detection
                .server_for_endpoint(&prefs.ai_endpoint)
                .or_else(|| local_detection.primary());
            if local_scanning && active.is_none() {
                "Scanning for Ollama or LM Studio\u{2026}".to_string()
            } else if let Some(server) = active {
                if let Some(model) = resolve_local_model(server, &prefs.ai_model) {
                    format!(
                        "Using {} \u{00b7} {model} {}",
                        server.kind.name(),
                        crate::platform::copy("on this Mac", "on this computer")
                    )
                } else {
                    format!(
                        "{} running \u{00b7} no models installed",
                        server.kind.name()
                    )
                }
            } else {
                "No local server running".to_string()
            }
        }
    }
}

/// Dynamic subtitle for the Cloud `Local fallback` toggle row.
pub(super) fn local_fallback_subtitle(detection: &LocalDetection) -> String {
    if let Some(server) = detection.primary_with_models()
        && let Some(model) = server.models.first()
    {
        format!(
            "Use {} ({model}) if Cloud is unavailable.",
            server.kind.name()
        )
    } else {
        "Use Ollama or LM Studio if Cloud is unavailable.".to_string()
    }
}

/// In-progress Test banner copy for Local mode (never mentions credentials; warns first load may
/// take a moment while Ollama / LM Studio loads the model into memory).
pub(super) fn local_testing_status(
    active_server: Option<&DetectedLocalServer>,
    selected_model: &str,
) -> (String, Option<String>) {
    let detail = Some("First run may take a moment while loading the model.".to_string());
    if let Some(server) = active_server {
        if let Some(model) = resolve_local_model(server, selected_model) {
            return (
                format!("Testing {model} on {}\u{2026}", server.kind.name()),
                detail,
            );
        }
        return (format!("Testing {}\u{2026}", server.kind.name()), detail);
    }
    ("Testing local server\u{2026}".to_string(), detail)
}

/// Character budget for model rows inside the 230px `select_menu` popover (leaves room for the
/// checkmark gutter so GPUI's trailing `.truncate()` never replaces our middle ellipsis).
pub(crate) const MODEL_MENU_MAX_CHARS: usize = 25;
/// Character budget for the resting model input trigger (198px shell minus padding).
pub(crate) const MODEL_TRIGGER_MAX_CHARS: usize = 24;

/// Strips a leading `"models/"` prefix (common on Gemini endpoints) without altering the stored ID.
pub(crate) fn strip_model_prefix(raw_id: &str) -> &str {
    strip_models_prefix(raw_id)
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
        1 => "\u{2026}".to_string(),
        2 => format!("{}\u{2026}", chars[0]),
        _ => {
            let keep = max_chars - 1;
            let head_len = ((keep * 55) / 100).clamp(1, keep - 1);
            let tail_len = keep - head_len;
            let mut out = String::with_capacity(stripped.len().min(max_chars * 4));
            out.extend(&chars[..head_len]);
            out.push('\u{2026}');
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

/// The Cloud model combo box (editable input + dropdown list of fetched models with 3s tooltips).
pub(super) fn model_combo(
    view: &SettingsWindow,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
    on_pick: impl Fn(&mut SettingsWindow, String, &mut Window, &mut Context<SettingsWindow>)
    + Clone
    + 'static,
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
                    this.ai.menu = if this.ai.menu == Menu::Model {
                        Menu::Closed
                    } else {
                        Menu::Model
                    };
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
                let on_pick = on_pick.clone();
                let display = format_model_display_name(name, MODEL_MENU_MAX_CHARS);
                let tip = model_tooltip_text(name, MODEL_MENU_MAX_CHARS).map(SharedString::from);
                SelectItem::choice_with_tooltip(display, tip, *name == typed, move |this, w, cx| {
                    on_pick(this, picked.clone(), w, cx);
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

/// Quiet collapsible row for preset providers so Address and Format stay out of the way by default.
pub(super) fn endpoint_disclosure_row(
    look: Look,
    expanded: bool,
    host_label: String,
    cx: &mut Context<SettingsWindow>,
    on_toggle: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
) -> Div {
    div().child(
        div()
            .id("ai-customize-endpoint")
            .debug_selector(|| "ai-customize-endpoint".to_string())
            .w_full()
            .px(px(14.0))
            .py(px(9.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .cursor_pointer()
            .hover(move |s| s.bg(look.hover_surface))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                on_toggle(this, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.note)
                    .child(if expanded {
                        chevron_down_icon(look.note)
                    } else {
                        chevron_right_icon(look.note)
                    })
                    .child("Customize endpoint"),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(look.note.opacity(0.8))
                    .child(host_label),
            ),
    )
}

/// Renders the Cloud mode rows (Provider dropdown, masked/editable API key, Model combo with
/// auto-select feedback, collapsible Customize endpoint disclosure, and Address/Format rows).
pub(super) fn render_cloud_rows(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
    rows: &mut Vec<Div>,
) {
    let page = &view.ai;
    let preset = CloudPreset::from_prefs(&prefs.ai_provider, &prefs.ai_endpoint);
    let provider_items: Vec<SelectItem<SettingsWindow>> = CloudPreset::ALL
        .into_iter()
        .map(|candidate| {
            SelectItem::choice(
                candidate.label(),
                candidate == preset,
                move |this, _, cx| {
                    pick_cloud_preset(this, candidate, cx);
                },
            )
        })
        .collect();
    let provider_note = match preset {
        CloudPreset::OpenRouter => "One login for Claude, GPT, Gemini, and more.",
        CloudPreset::Custom => "Any OpenAI- or Anthropic-compatible endpoint.",
        _ => "Choose your AI provider.",
    };
    rows.push(setting_row(
        look,
        "Provider",
        provider_note,
        select(
            look,
            "ai-provider",
            preset.label().into(),
            page.menu == Menu::Provider,
            provider_items,
            |this, open, _| {
                this.ai.menu = if open { Menu::Provider } else { Menu::Closed };
            },
            cx,
        ),
    ));

    if preset == CloudPreset::OpenRouter {
        rows.push(ai_openrouter::render_account_row(view, look, w, cx));
        rows.push(ai_openrouter::render_model_row(view, prefs, look, w, cx));
    } else {
        rows.push(render_api_key_row(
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
        ));

        let typed_model = page.model.read(cx).text().to_string();
        let model_mismatch = !page.models.is_empty()
            && !typed_model.trim().is_empty()
            && !model_in_list(&typed_model, &page.models);
        let (model_note, model_note_color) = if let Some(auto) = page.model_auto_note.as_deref() {
            (auto.to_string(), Some(look.success))
        } else if page.models_loading {
            ("Fetching models\u{2026}".to_string(), None)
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
            ("Loads after adding a key.".to_string(), None)
        };
        let model_row = if let Some(tint) = model_note_color {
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
                        .child(
                            div()
                                .flex_none()
                                .child(model_combo(view, look, w, cx, pick_model)),
                        ),
                )
        } else {
            setting_row(
                look,
                "Model",
                model_note,
                model_combo(view, look, w, cx, pick_model),
            )
        };
        rows.push(model_row);
    }

    rows.push(setting_row(
        look,
        "Local fallback",
        local_fallback_subtitle(&page.local_detection),
        toggle_switch(
            look,
            "ai-local-fallback",
            prefs.ai_local_fallback,
            true,
            cx.listener(|this, _: &ClickEvent, _, cx| {
                this.change(cx, |p| p.ai_local_fallback = !p.ai_local_fallback);
            }),
        )
        .debug_selector(|| "ai-local-fallback".to_string()),
    ));

    let show_endpoint_fields = preset == CloudPreset::Custom
        || (preset != CloudPreset::OpenRouter && page.endpoint_expanded);
    if !matches!(preset, CloudPreset::Custom | CloudPreset::OpenRouter) {
        let effective_url = if prefs.ai_endpoint.trim().is_empty() {
            preset.default_address().unwrap_or("")
        } else {
            prefs.ai_endpoint.trim()
        };
        rows.push(endpoint_disclosure_row(
            look,
            page.endpoint_expanded,
            host_summary(effective_url),
            cx,
            |this, cx| {
                this.ai.endpoint_expanded = !this.ai.endpoint_expanded;
                cx.notify();
            },
        ));
    }

    if show_endpoint_fields {
        let address_focused = page.address.read(cx).focus_handle().is_focused(w);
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
        rows.push(setting_row(
            look,
            "Address",
            if preset == CloudPreset::Custom {
                "Base URL for API requests."
            } else {
                "Leave blank for provider default."
            },
            text_input_shell(look, address_focused, page.address.clone()).w(px(FIELD_WIDTH)),
        ));
        rows.push(setting_row(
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
        ));
    }
}

/// Renders the Local mode rows (Ollama / LM Studio detection, optional server switch, local model
/// dropdown + Refresh / Rescan button).
#[expect(
    clippy::too_many_arguments,
    reason = "groups local detection state and selection handlers cleanly for the Local mode card"
)]
pub(super) fn render_local_rows(
    look: Look,
    detection: &LocalDetection,
    scanning: bool,
    active_server: Option<&DetectedLocalServer>,
    selected_model: &str,
    auto_note: Option<&str>,
    menu: Menu,
    cx: &mut Context<SettingsWindow>,
    on_rescan: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
    on_pick_server: impl Fn(&mut SettingsWindow, usize, &mut Context<SettingsWindow>) + Clone + 'static,
    on_pick_model: impl Fn(&mut SettingsWindow, String, &mut Context<SettingsWindow>) + Clone + 'static,
) -> Vec<Div> {
    let mut rows = Vec::new();
    let (status_text, dot_color, button_label) = if scanning {
        (
            "Scanning for Ollama and LM Studio\u{2026}".to_string(),
            Some(look.note),
            "Scanning",
        )
    } else if let Some(server) = active_server {
        let color = if server.models.is_empty() {
            look.warning
        } else {
            look.success
        };
        (server.status_summary(), Some(color), "Refresh")
    } else {
        ("No Ollama or LM Studio found.".to_string(), None, "Rescan")
    };
    let status_row = div()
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
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .line_height(px(16.0))
                                .text_color(look.text)
                                .child("Local server"),
                        )
                        .child(
                            div()
                                .id("ai-local-status")
                                .debug_selector(|| "ai-local-status".to_string())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .line_height(px(14.0))
                                .text_size(px(11.0))
                                .text_color(
                                    if active_server.is_some_and(|s| !s.models.is_empty()) {
                                        look.success
                                    } else {
                                        look.note
                                    },
                                )
                                .when_some(dot_color, |d, color| {
                                    d.child(
                                        div().size(px(7.0)).flex_none().rounded_full().bg(color),
                                    )
                                })
                                .child(status_text),
                        ),
                )
                .child(
                    div().flex_none().child(
                        action_button(
                            look,
                            "ai-local-rescan",
                            ButtonVariant::Secondary,
                            !scanning,
                            button_label,
                            cx.listener(move |this, _: &ClickEvent, _, cx| on_rescan(this, cx)),
                        )
                        .debug_selector(|| "ai-local-rescan".to_string()),
                    ),
                ),
        );
    rows.push(status_row);

    if detection.servers.len() > 1 {
        let labels: Vec<&str> = detection.servers.iter().map(|s| s.kind.name()).collect();
        let selected_idx = active_server
            .and_then(|cur| detection.servers.iter().position(|s| s.kind == cur.kind))
            .unwrap_or(0);
        rows.push(setting_row(
            look,
            "Server",
            "Choose a running local server.",
            segmented_control(
                look,
                "ai-local-server",
                &labels,
                selected_idx,
                move |this, idx, cx| on_pick_server(this, idx, cx),
                cx,
            ),
        ));
    }

    if let Some(server) = active_server
        && let Some(shown) = resolve_local_model(server, selected_model)
    {
        let title: SharedString = format_model_display_name(shown, MODEL_TRIGGER_MAX_CHARS).into();
        let items: Vec<SelectItem<SettingsWindow>> = server
            .models
            .iter()
            .map(|name| {
                let picked = name.clone();
                let on_pick_model = on_pick_model.clone();
                let display = format_model_display_name(name, MODEL_MENU_MAX_CHARS);
                let tip = model_tooltip_text(name, MODEL_MENU_MAX_CHARS).map(SharedString::from);
                SelectItem::choice_with_tooltip(display, tip, name == shown, move |this, _, cx| {
                    on_pick_model(this, picked.clone(), cx)
                })
            })
            .collect();
        let note = auto_note.map(str::to_string).unwrap_or_else(|| {
            format!(
                "Installed on {} ({}).",
                server.kind.name(),
                server.models.len()
            )
        });
        rows.push(setting_row(
            look,
            "Model",
            note,
            select(
                look,
                "ai-local-model",
                title,
                menu == Menu::LocalModel,
                items,
                |this, open, _| {
                    this.ai.menu = if open { Menu::LocalModel } else { Menu::Closed };
                },
                cx,
            ),
        ));
    }

    rows
}

/// Renders the structured Connection test status banner (green OK, amber Model 404 with one-click
/// fix CTA, or red 401/URL error).
pub(super) fn render_connection_banner(
    look: Look,
    connection: &Connection,
    cx: &mut Context<SettingsWindow>,
    on_apply_suggested: impl Fn(&mut SettingsWindow, String, &mut Window, &mut Context<SettingsWindow>)
    + 'static,
) -> Option<Stateful<Div>> {
    match connection {
        Connection::Idle => None,
        Connection::Testing { headline, detail } => Some(
            div()
                .id("ai-connection-banner")
                .debug_selector(|| "ai-connection-banner".to_string())
                .mx(px(14.0))
                .mb(px(12.0))
                .px(px(11.0))
                .py(px(9.0))
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(look.edge)
                .bg(look.hover_surface)
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(look.text)
                        .child(headline.clone()),
                )
                .when_some(detail.clone(), |d, note| {
                    d.child(
                        div()
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(look.note)
                            .child(note),
                    )
                }),
        ),
        Connection::Report(diag) => Some(render_diagnostic_box(look, diag, cx, on_apply_suggested)),
    }
}

fn render_diagnostic_box(
    look: Look,
    diag: &ConnectionDiagnostic,
    cx: &mut Context<SettingsWindow>,
    on_apply_suggested: impl Fn(&mut SettingsWindow, String, &mut Window, &mut Context<SettingsWindow>)
    + 'static,
) -> Stateful<Div> {
    let (bg, edge, fg) = match diag.tone {
        DiagnosticTone::Ok => (look.success_bg, look.success_edge, look.success),
        DiagnosticTone::Warning => (look.warning_bg, look.warning_edge, look.warning),
        DiagnosticTone::Error => (look.danger_bg, look.danger_edge, look.danger),
    };
    let suggested = diag.suggested_model.clone();
    div()
        .id("ai-connection-banner")
        .debug_selector(|| "ai-connection-banner".to_string())
        .mx(px(14.0))
        .mb(px(12.0))
        .px(px(11.0))
        .py(px(9.0))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(edge)
        .bg(bg)
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .when(diag.tone == DiagnosticTone::Ok, |d| {
                            d.child(
                                div()
                                    .mt(px(4.5))
                                    .size(px(7.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(fg),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(diag.headline.clone())),
                )
                .when_some(diag.detail.clone(), |d, detail| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(look.note)
                            .child(detail),
                    )
                }),
        )
        .when_some(suggested, |d, model_id| {
            let label = format!(
                "Use {}",
                format_model_display_name(&model_id, MODEL_TRIGGER_MAX_CHARS)
            );
            d.child(
                div().flex_none().child(
                    action_button(
                        look,
                        "ai-use-suggested-model",
                        ButtonVariant::Primary,
                        true,
                        label,
                        cx.listener(move |this, _: &ClickEvent, w, cx| {
                            on_apply_suggested(this, model_id.clone(), w, cx);
                        }),
                    )
                    .debug_selector(|| "ai-use-suggested-model".to_string()),
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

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
        assert_eq!(format_model_display_name("models/", 25), "models/");
    }

    #[test]
    fn format_model_display_name_leaves_exact_fit_untouched() {
        let exact = "nano-banana-pro-preview";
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
        assert!(formatted.contains('\u{2026}'));
        assert!(formatted.starts_with("gemini-roboti"));
        assert!(formatted.ends_with("2.5-preview"));

        let claude = format_model_display_name("claude-sonnet-4-5-20250929", 23);
        assert_eq!(claude.chars().count(), 23);
        assert!(claude.contains('\u{2026}'));
        assert!(claude.starts_with("claude-sonne"));
        assert!(claude.ends_with("5-20250929"));
    }

    #[test]
    fn format_model_display_name_is_unicode_safe_and_handles_tiny_budgets() {
        let utf8 = "models/mod\u{00e8}le-\u{65e5}\u{672c}\u{8a9e}-\u{1f680}-v2-preview-long";
        let truncated = format_model_display_name(utf8, 12);
        assert_eq!(truncated.chars().count(), 12);
        assert!(truncated.starts_with("mod\u{00e8}le"));
        assert!(truncated.contains('\u{2026}'));
        assert!(truncated.ends_with("long"));

        assert_eq!(format_model_display_name(utf8, 0), "");
        assert_eq!(format_model_display_name(utf8, 1), "\u{2026}");
        assert_eq!(format_model_display_name(utf8, 2), "m\u{2026}");
        assert_eq!(format_model_display_name(utf8, 3), "m\u{2026}g");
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

    #[test]
    fn active_engine_local_model_fallback_and_testing_copy_stay_accurate() {
        use crate::ai_client::LocalServerKind;

        let ollama = DetectedLocalServer {
            kind: LocalServerKind::Ollama,
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            models: vec!["qwen3.5:27b".to_string()],
        };
        let detected = LocalDetection {
            servers: vec![ollama.clone()],
        };

        // Local picker never leaks a Cloud model name when switching from Cloud.
        assert_eq!(
            resolve_local_model(&ollama, "gemini-4-hydrogen"),
            Some("qwen3.5:27b")
        );
        assert_eq!(resolve_local_model(&ollama, ""), Some("qwen3.5:27b"));

        // Dynamic `Use` subtitle for Cloud without/with key and Local without/with server.
        let mut prefs = Prefs::default();
        let mut report = KeyReport::pending(CloudPreset::Gemini);
        assert_eq!(
            active_engine_subtitle(&prefs, &report, &LocalDetection::default(), false),
            "Using Google Gemini · add an API key"
        );
        report.saved_here = true;
        assert_eq!(
            active_engine_subtitle(&prefs, &report, &LocalDetection::default(), false),
            "Using Google Gemini · gemini-4-hydrogen"
        );
        prefs.ai_model = "models/gemini-4-neon".to_string();
        assert_eq!(
            active_engine_subtitle(&prefs, &report, &LocalDetection::default(), false),
            "Using Google Gemini · gemini-4-neon"
        );

        prefs.ai_provider = "local".to_string();
        prefs.ai_endpoint = "http://127.0.0.1:11434/v1".to_string();
        prefs.ai_model = "gemini-4-hydrogen".to_string();
        assert_eq!(
            active_engine_subtitle(&prefs, &report, &detected, false),
            "Using Ollama · qwen3.5:27b on this Mac"
        );
        assert_eq!(
            active_engine_subtitle(&prefs, &report, &LocalDetection::default(), false),
            "No local server running"
        );

        // Dynamic Local fallback subtitle in Cloud mode.
        assert_eq!(
            local_fallback_subtitle(&detected),
            "Use Ollama (qwen3.5:27b) if Cloud is unavailable."
        );
        assert_eq!(
            local_fallback_subtitle(&LocalDetection::default()),
            "Use Ollama or LM Studio if Cloud is unavailable."
        );

        // Local Test banner copy mentions model & server, never "credentials".
        let (headline, detail) = local_testing_status(Some(&ollama), "gemini-4-hydrogen");
        assert_eq!(headline, "Testing qwen3.5:27b on Ollama…");
        assert!(!headline.to_lowercase().contains("credential"));
        assert_eq!(
            detail.as_deref(),
            Some("First run may take a moment while loading the model.")
        );

        assert_eq!(plural_model(1), "model");
        assert_eq!(plural_model(2), "models");

        // OpenRouter Use subtitle for disconnected and connected states.
        let mut or_prefs = Prefs {
            ai_provider: "openrouter".to_string(),
            ai_model: String::new(),
            ..Prefs::default()
        };
        let mut or_report = KeyReport::pending(CloudPreset::OpenRouter);
        assert_eq!(
            active_engine_subtitle(&or_prefs, &or_report, &LocalDetection::default(), false),
            "Using OpenRouter. Connect to get started."
        );
        or_report.saved_here = true;
        assert_eq!(
            active_engine_subtitle(&or_prefs, &or_report, &LocalDetection::default(), false),
            "Using OpenRouter (z-ai/glm-5.3:free)"
        );
        or_prefs.ai_model = "google/gemini-helium".to_string();
        assert_eq!(
            active_engine_subtitle(&or_prefs, &or_report, &LocalDetection::default(), false),
            "Using OpenRouter (google/gemini-helium)"
        );
    }
}
