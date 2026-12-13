//! Native GPUI sidebars, floating bars, popovers, and modals for Thought Box RS.
//!
//! Matches the original Thought Box (`refs/original/web/styles/*.css` and
//! `visual/baselines/*.png`) using the active [`ThemePalette`] and typography
//! constants in [`crate::chrome`]: `Caveat` (20.2px / 28px) for panel headers
//! and `IBM Plex Mono` for controls, cards, and shortcuts.

use std::sync::Arc;

use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::prefs::Prefs;
use gpui::{
    App, BoxShadow, Div, FontWeight, MouseButton, Styled, Window, div, point, prelude::*, px,
    relative,
};

// ---------------------------------------------------------------------------
// Public action, tab, callback & state types
// ---------------------------------------------------------------------------

pub use crate::state::LabState;

/// Shared callback invoked when a user interacts with any panel or overlay control.
pub type PanelCallback = Arc<dyn Fn(PanelAction, &mut Window, &mut App)>;

/// Every interactive action emitted by native GPUI panels, popovers, and modals.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    CloseOverlays,
    CheckUpdatesNow,
    AddVariantText(String),
    SelectLabMode(String),
    SelectTrimPercent(u32),
    ApplyLabAll,
    WalkLabNext,
    AcceptLabWalk,
    SkipLabWalk,
    FocusReview(String),
    ApplyReview(String),
    ResolveReview(String),
    RunCommand(String),
    HoverPaletteRow(usize),
    ShareTo(String),
    ExportCopy,
    ExportSave,
    SetLink(String),
    RemoveLink,
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn ui_scale(prefs: &Prefs) -> f32 {
    if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
        prefs.ui_scale
    } else {
        1.0
    }
}

fn card_shadow(palette: &ThemePalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: palette.shadow_hsla(),
        offset: point(px(0.0), px(10.0)),
        blur_radius: px(24.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

fn on_click(el: Div, action: PanelAction, cb: &PanelCallback) -> Div {
    let cb = Arc::clone(cb);
    el.cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb(action.clone(), window, cx);
        })
}

fn stop_clicks(el: Div) -> Div {
    crate::design::dialog::surface(el)
}

/// Maps any command id in `DEFAULT_COMMANDS` to its category group matching `keys/catalog.ts`.
pub fn command_group(command: &str) -> &'static str {
    match command {
        "bold" | "italic" | "underline" | "code" | "link" | "heading.1" | "heading.2"
        | "heading.3" | "codeblock" | "quote" | "list.bullet" | "list.number" | "ghost"
        | "undo" | "redo" | "text.tab" | "text.tabBack" => "Writing",
        "alternatives"
        | "ai-alternatives"
        | "alternatives.next"
        | "alternatives.previous"
        | "alternates" => "Alternatives",
        "review" | "review.next" | "review.previous" | "review.apply" | "review.resolve"
        | "review.copySkill" => "Review",
        "stash" | "overflow" | "use" | "lab" | "lab.apply" | "lab.walk" => "Overflow & Lab",
        "read" | "source" | "palette" | "view.fontLarger" | "view.fontSmaller"
        | "view.fontReset" | "shortcuts" => "View",
        "new" | "open" | "save" | "save-as" | "post" | "post.threads" | "post.linkedin"
        | "export.obsidian" | "share" => "File",
        "settings" | "close" | "minimize" | "quit" | "vim.toggle" => "Window & App",
        _ => "Other",
    }
}

// ---------------------------------------------------------------------------
// 4. The Lab Floating Bar, Walk-Through Card, and Scan Beam (19/20/21/22/25a)
// ---------------------------------------------------------------------------

fn lab_mode_title(mode: &str, trim_percent: u32) -> &'static str {
    match mode {
        "trim" => match trim_percent {
            10 => "Slight trim",
            20 => "Tighten more",
            30 => "Even sharper",
            50 => "Cut in half",
            _ => "Trim",
        },
        "typos" => "Fix punctuation and typos",
        "weak" => "Mark the weakest sentences",
        "long" => "Mark sentences that run long",
        "convoluted" => "Mark convoluted sentences",
        "tone" => "Mark words that don't fit the tone",
        "filler" => "Mark hedges and filler",
        _ => "The Lab",
    }
}

fn lab_mode_hint(mode: &str) -> &'static str {
    match mode {
        "trim" => "Faded words will be ghosted. Click a passage to revive it.",
        "typos" => "Hover a mark to see the fix. Click to keep the original.",
        _ => "Hover a mark to see why. Click to dismiss.",
    }
}

fn lab_action_btn(
    palette: &ThemePalette,
    scale: f32,
    label: &str,
    key: &str,
    action: PanelAction,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();
    on_click(
        div()
            .h(px(24.0 * scale))
            .px(px(8.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .flex()
            .items_center()
            .gap(px(6.0))
            .font_family(MONO_FONT)
            .text_size(px(11.5 * scale))
            .text_color(palette.text_hsla())
            .hover(move |s| s.bg(hover_bg))
            .child(label.to_string())
            .child(
                div()
                    .text_size(px(10.5 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child(key.to_string()),
            ),
        action,
        cb,
    )
}

/// Full interactive Lab floating bar + walk-through card matching `19-lab-marks.png`,
/// `20-lab-trim.png`, `21-lab-walk-through.png`, `22-lab-typos.png`, and `lab.css`.
pub fn lab_bar_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &LabState,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = (560.0 * scale.max(1.0)).min(660.0);

    let modes = [
        ("trim", "Trim"),
        ("typos", "Typos"),
        ("weak", "Weak"),
        ("long", "Long"),
        ("convoluted", "Convoluted"),
        ("tone", "Tone"),
        ("filler", "Filler"),
    ];

    let row_hover = palette.row_lit_hsla();
    let mut mode_chips = div().flex().flex_wrap().items_center().gap(px(5.0));
    for (id, label) in modes {
        let active = state.mode == id;
        mode_chips = mode_chips.child(on_click(
            div()
                .rounded(px(5.0))
                .px(px(8.0))
                .py(px(3.0))
                .bg(if active {
                    hsla_hex_alpha(palette.lab, 0.22)
                } else {
                    hsla_hex_alpha(palette.text, 0.04)
                })
                .border_1()
                .border_color(if active {
                    palette.lab_hsla()
                } else {
                    palette.popover_edge_hsla()
                })
                .font_family(MONO_FONT)
                .text_size(px(10.5 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.bg(row_hover))
                .child(label),
            PanelAction::SelectLabMode(id.to_string()),
            &on_action,
        ));
    }

    let show_picker = !state.scanning && state.suggestions.is_empty();
    let mut root = stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .bottom(px(55.0))
            .w(px(width))
            .rounded(px(10.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(card_shadow(palette))
            .px(px(14.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(show_picker, |d| d.child(mode_chips)),
    );

    // 4 trim level cards when choosing a trim pass (`lab.css .levels`)
    if show_picker && state.mode == "trim" {
        let levels = [
            (10_u32, "Slight trim", "~10%"),
            (20_u32, "Tighten more", "~20%"),
            (30_u32, "Even sharper", "~30%"),
            (50_u32, "Cut in half", "~50%"),
        ];
        let mut level_row = div().flex().items_center().gap(px(5.0));
        for (pct, name, amount) in levels {
            let active = state.trim_percent == pct;
            level_row = level_row.child(on_click(
                div()
                    .flex_1()
                    .py(px(5.0))
                    .px(px(6.0))
                    .rounded(px(5.0))
                    .bg(if active {
                        hsla_hex_alpha(palette.text, 0.12)
                    } else {
                        hsla_hex_alpha(palette.text, 0.0)
                    })
                    .border_1()
                    .border_color(if active {
                        hsla_hex_alpha(palette.text, 0.55)
                    } else {
                        palette.popover_edge_hsla()
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .hover(move |s| s.bg(row_hover))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5 * scale))
                            .line_height(px(15.0 * scale))
                            .text_color(palette.text_hsla())
                            .child(name),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(10.0 * scale))
                            .line_height(px(13.0 * scale))
                            .text_color(palette.dim_text_hsla())
                            .child(amount),
                    ),
                PanelAction::SelectTrimPercent(pct),
                &on_action,
            ));
        }
        root = root.child(level_row);
    }

    // Status + walk-through controls (`#labcard`)
    let pass_name = lab_mode_title(&state.mode, state.trim_percent);
    let status_text = if state.scanning {
        "Reading…".to_string()
    } else if let Some(idx) = state.walk_index
        && !state.suggestions.is_empty()
    {
        format!(
            "{} of {}",
            idx.min(state.suggestions.len() - 1) + 1,
            state.suggestions.len()
        )
    } else if state.suggestions.is_empty() {
        "No marks".to_string()
    } else if state.mode == "trim" && state.total_words > 0 {
        format!(
            "-{}% · {} cuts",
            state.trim_percent,
            state.suggestions.len()
        )
    } else {
        format!("{} found", state.suggestions.len())
    };

    let hint_text = if let Some(idx) = state.walk_index
        && let Some(sug) = state.suggestions.get(idx)
    {
        if !sug.replacement.is_empty() && state.mode == "typos" {
            format!("{} → \"{}\"", sug.reason, sug.replacement)
        } else {
            sug.reason.clone()
        }
    } else {
        lab_mode_hint(&state.mode).to_string()
    };

    let mut title_row = div().flex().items_center().gap(px(8.0)).child(
        div()
            .font_family(MONO_FONT)
            .font_weight(FontWeight::BOLD)
            .text_size(px(12.0 * scale))
            .text_color(palette.text_hsla())
            .child(pass_name),
    );
    if let Some(words) = state.scope_words {
        title_row = title_row.child(
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(9.0))
                .bg(palette.keycap_bg_hsla())
                .border_1()
                .border_color(palette.popover_edge_hsla())
                .font_family(MONO_FONT)
                .text_size(px(10.0 * scale))
                .text_color(palette.dim_text_hsla())
                .child(format!("{words} words")),
        );
    }
    title_row = title_row.child(
        div()
            .font_family(MONO_FONT)
            .text_size(px(12.0 * scale))
            .text_color(palette.accent_hsla())
            .child(status_text),
    );

    let mut actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .pt(px(2.0));
    if state.scanning {
        actions = actions.child(lab_action_btn(
            palette,
            scale,
            "Done",
            "Esc",
            PanelAction::CloseOverlays,
            &on_action,
        ));
    } else if state.walk_index.is_some() && !state.suggestions.is_empty() {
        let accept_label = match state.mode.as_str() {
            "trim" => "Ghost",
            "typos" => "Fix",
            _ => "Accept",
        };
        let skip_label = if state.mode == "trim" {
            "Revive"
        } else {
            "Skip"
        };
        actions = actions
            .child(lab_action_btn(
                palette,
                scale,
                accept_label,
                "g",
                PanelAction::AcceptLabWalk,
                &on_action,
            ))
            .child(lab_action_btn(
                palette,
                scale,
                skip_label,
                "r",
                PanelAction::SkipLabWalk,
                &on_action,
            ))
            .child(lab_action_btn(
                palette,
                scale,
                "Next",
                "n",
                PanelAction::WalkLabNext,
                &on_action,
            ))
            .child(lab_action_btn(
                palette,
                scale,
                "Apply All",
                "⌘↩",
                PanelAction::ApplyLabAll,
                &on_action,
            ))
            .child(lab_action_btn(
                palette,
                scale,
                "Cancel",
                "Esc",
                PanelAction::CloseOverlays,
                &on_action,
            ));
    } else {
        if !state.suggestions.is_empty() {
            let apply_label = match state.mode.as_str() {
                "trim" => "Ghost all",
                "typos" => "Fix all",
                _ => "Apply all",
            };
            actions = actions
                .child(lab_action_btn(
                    palette,
                    scale,
                    apply_label,
                    "⌘↩",
                    PanelAction::ApplyLabAll,
                    &on_action,
                ))
                .child(lab_action_btn(
                    palette,
                    scale,
                    "Walk through",
                    "⌘⇧↩",
                    PanelAction::WalkLabNext,
                    &on_action,
                ));
        }
        actions = actions.child(lab_action_btn(
            palette,
            scale,
            "Done",
            "Esc",
            PanelAction::CloseOverlays,
            &on_action,
        ));
    }

    root.child(
        div()
            .pt(px(4.0))
            .border_t_1()
            .border_color(palette.card_divider_hsla())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(title_row)
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(11.5 * scale))
                    .line_height(px(17.5 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child(hint_text),
            )
            .child(actions),
    )
}

/// Compact floating Lab walk-through card matching `21-lab-walk-through.png` (`#labcard`).
pub fn lab_walk_card_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &LabState,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = 500.0 * scale.max(1.0);
    let pass_name = lab_mode_title(&state.mode, state.trim_percent);
    let idx = state.walk_index.unwrap_or(0);
    let step_label = if state.suggestions.is_empty() {
        "Done".to_string()
    } else {
        format!(
            "{} of {}",
            idx.min(state.suggestions.len() - 1) + 1,
            state.suggestions.len()
        )
    };
    let reason = state
        .suggestions
        .get(idx)
        .map(|s| s.reason.as_str())
        .unwrap_or_else(|| lab_mode_hint(&state.mode));

    stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .bottom(px(55.0))
            .w(px(width))
            .rounded(px(8.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(card_shadow(palette))
            .px(px(14.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(12.0 * scale))
                            .text_color(palette.text_hsla())
                            .child(pass_name),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0 * scale))
                            .text_color(palette.accent_hsla())
                            .child(step_label),
                    ),
            )
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(11.5 * scale))
                    .line_height(px(18.0 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child(reason.to_string()),
            )
            .child(
                div()
                    .mt(px(3.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(lab_action_btn(
                        palette,
                        scale,
                        "Accept",
                        "g",
                        PanelAction::AcceptLabWalk,
                        &on_action,
                    ))
                    .child(lab_action_btn(
                        palette,
                        scale,
                        "Skip",
                        "r",
                        PanelAction::SkipLabWalk,
                        &on_action,
                    ))
                    .child(lab_action_btn(
                        palette,
                        scale,
                        "Next",
                        "n",
                        PanelAction::WalkLabNext,
                        &on_action,
                    ))
                    .child(lab_action_btn(
                        palette,
                        scale,
                        "Apply All",
                        "⌘↩",
                        PanelAction::ApplyLabAll,
                        &on_action,
                    )),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::palette_from_theme;

    #[test]
    fn lab_views_construct_in_dark_and_light() {
        let prefs = Prefs::default();
        let cb: PanelCallback = Arc::new(|_, _, _| {});
        for theme_id in ["write-on", "write-on-light"] {
            let p = &palette_from_theme(crate::prefs::theme_by_id(theme_id));
            let _ = lab_bar_view(p, &prefs, &LabState::default(), Arc::clone(&cb));
            let _ = lab_walk_card_view(p, &prefs, &LabState::default(), Arc::clone(&cb));
        }
    }
}
