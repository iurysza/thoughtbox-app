//! Native GPUI sidebars, floating bars, popovers, and modals for Thought Box RS.
//!
//! Matches the original Thought Box (`refs/original/web/styles/*.css` and
//! `visual/baselines/*.png`) using the active [`ThemePalette`] and typography
//! constants in [`crate::chrome`]: `Caveat` (20.2px / 28px) for panel headers
//! and `IBM Plex Mono` for controls, cards, and shortcuts.

use std::sync::Arc;

use crate::chrome::{HAND_FONT, MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::prefs::{
    Appearance, CommandDef, DEFAULT_COMMANDS, FONTS, Prefs, SIDEBAR_WIDTHS, THEMES, Theme,
    ThemeKind, UI_SCALE_LABELS, UI_SCALES, WIDTH_LABELS, WIDTHS,
};
use editor::{BlockKind, Editor};
use gpui::{
    App, BoxShadow, Div, FontWeight, MouseButton, Styled, Window, div, point, prelude::*, px,
    relative,
};

// ---------------------------------------------------------------------------
// Public action, tab, callback & state types
// ---------------------------------------------------------------------------

pub use crate::state::{
    CommandPaletteState, ContextMenuState, ExportFormat, LabState, LinkPopoverState, PaletteRow,
    SettingsState, SettingsTab, SourceOverlayState,
};

/// Shared callback invoked when a user interacts with any panel or overlay control.
pub type PanelCallback = Arc<dyn Fn(PanelAction, &mut Window, &mut App)>;

/// Every interactive action emitted by native GPUI panels, popovers, and modals.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    CloseOverlays,
    SelectTheme(String),
    SelectAppearance(Appearance),
    SelectFont(String),
    FontLarger,
    FontSmaller,
    FontReset,
    SelectWidth(f32),
    SelectUiScale(f32),
    SelectSidebarWidth(f32),
    ToggleVim,
    ToggleVimWrapped,
    ToggleTranslucent,
    SetTranslucentStrength(f32),
    ToggleSound,
    ToggleCheckUpdates,
    CheckUpdatesNow,
    SelectSettingsTab(SettingsTab),
    TriggerAiAlternatives,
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
    ShareTo(String),
    ExportCopy,
    ExportSave,
    SetLink(String),
    RemoveLink,
    StartRecordKey(String),
    ResetKey(String),
    ResetAllKeys,
    SetAiProvider(String),
    SetAiModel(String),
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

const COMMAND_GROUPS: &[&str] = &[
    "Writing",
    "Alternatives",
    "Review",
    "Overflow & Lab",
    "View",
    "File",
    "Window & App",
    "Other",
];

fn ui_scale(prefs: &Prefs) -> f32 {
    if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
        prefs.ui_scale
    } else {
        1.0
    }
}

fn deep_shadow(palette: &ThemePalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: palette.shadow_deep_hsla(),
        offset: point(px(0.0), px(18.0)),
        blur_radius: px(48.0),
        spread_radius: px(0.0),
        inset: false,
    }]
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

fn backdrop_scrim(cb: &PanelCallback) -> Div {
    let cb_left = Arc::clone(cb);
    let cb_right = Arc::clone(cb);
    crate::design::dialog::scrim()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb_left(PanelAction::CloseOverlays, window, cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            cx.stop_propagation();
            cb_right(PanelAction::CloseOverlays, window, cx);
        })
}

fn keycap_pill(palette: &ThemePalette, text: &str, scale: f32) -> Div {
    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(5.0))
        .bg(palette.keycap_bg_hsla())
        .border_1()
        .border_color(palette.keycap_edge_hsla())
        .font_family(MONO_FONT)
        .text_size(px(11.0 * scale))
        .line_height(px(15.0 * scale))
        .text_color(palette.dim_text_hsla())
        .whitespace_nowrap()
        .child(text.to_string())
}

fn esc_close_button(palette: &ThemePalette, scale: f32, cb: &PanelCallback) -> Div {
    let hover_bg = palette.row_lit_hsla();
    let text_color = palette.text_hsla();
    on_click(
        keycap_pill(palette, "Esc", scale).hover(move |s| s.bg(hover_bg).text_color(text_color)),
        PanelAction::CloseOverlays,
        cb,
    )
}

fn toggle_switch(palette: &ThemePalette, on: bool, action: PanelAction, cb: &PanelCallback) -> Div {
    let track_bg = if on {
        palette.accent_hsla()
    } else {
        hsla_hex_alpha(palette.text, 0.16)
    };
    let thumb_color = if on {
        hsla_hex(0xffffff)
    } else {
        hsla_hex_alpha(0xffffff, 0.88)
    };
    on_click(
        div()
            .w(px(36.0))
            .h(px(20.0))
            .rounded(px(10.0))
            .bg(track_bg)
            .p(px(2.0))
            .flex()
            .items_center()
            .when(on, |d| d.justify_end())
            .when(!on, |d| d.justify_start())
            .child(
                div()
                    .w(px(16.0))
                    .h(px(16.0))
                    .rounded(px(8.0))
                    .bg(thumb_color),
            ),
        action,
        cb,
    )
}

fn truncate_chars(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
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

/// Commands excluded from the Command Palette (`web/src/keys/palette.ts:32`).
const PALETTE_EXCLUDED_COMMANDS: &[&str] = &["palette", "text.tab", "text.tabBack"];

fn highlighted_label(palette: &ThemePalette, label: &str, query: &str) -> Div {
    let q = query.trim();
    if q.is_empty() {
        return div().child(label.to_string());
    }
    let lower = label.to_ascii_lowercase();
    let q_lower = q.to_ascii_lowercase();
    if let Some(pos) = lower.find(&q_lower)
        && label.is_char_boundary(pos)
        && label.is_char_boundary(pos + q_lower.len())
    {
        let before = &label[..pos];
        let matched = &label[pos..pos + q_lower.len()];
        let after = &label[pos + q_lower.len()..];
        let mut row = div().flex().items_center().whitespace_nowrap();
        if !before.is_empty() {
            row = row.child(before.to_string());
        }
        row = row.child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(palette.accent_hsla())
                .child(matched.to_string()),
        );
        if !after.is_empty() {
            row = row.child(after.to_string());
        }
        return row;
    }
    div().child(label.to_string())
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

// ---------------------------------------------------------------------------
// 5. Command Palette (11-command-palette.png)
// ---------------------------------------------------------------------------

/// Evaluates whether a command is currently enabled in the Command Palette, matching
/// `web/src/features/*.ts` + `web/src/keys/palette.ts:64-88`.
pub fn palette_command_enabled(
    command: &str,
    doc: &Editor,
    review_count: usize,
    lab: &crate::state::LabPhase,
    overflow_focused: bool,
) -> bool {
    let has_sel = !doc.selection().is_empty();
    match command {
        "bold" | "italic" | "underline" | "code" | "link" | "heading.1" | "heading.2"
        | "heading.3" | "codeblock" | "quote" | "list.bullet" | "list.number" | "ghost"
        | "stash" => has_sel,
        "alternatives.next" | "alternatives.previous" => !doc.alternatives().is_empty() && has_sel,
        "review.next" | "review.previous" | "review.apply" | "review.resolve" => review_count > 0,
        "use" => overflow_focused,
        "lab.apply" | "lab.walk" => lab.is_open(),
        _ => true,
    }
}

/// Builds the ordered, filtered Command Palette rows matching `web/src/keys/palette.ts:32,64-88,341-355`:
/// excludes `palette`/`text.tab`/`text.tabBack`, hides inactive `lab.*` commands, sorts enabled
/// rows strictly before disabled rows, and uses the single primary chord per command.
pub fn build_palette_rows(
    query: &str,
    prefs: &Prefs,
    doc: &Editor,
    review_count: usize,
    lab: &crate::state::LabPhase,
    overflow_focused: bool,
) -> Vec<PaletteRow> {
    let q = query.trim().to_ascii_lowercase();
    let mut rows: Vec<(u8, usize, PaletteRow)> = Vec::new();
    let mut order = 0usize;
    for group in COMMAND_GROUPS {
        for def in DEFAULT_COMMANDS {
            if PALETTE_EXCLUDED_COMMANDS.contains(&def.command) {
                continue;
            }
            if command_group(def.command) != *group {
                continue;
            }
            let enabled =
                palette_command_enabled(def.command, doc, review_count, lab, overflow_focused);
            if def.command.starts_with("lab.") && !enabled {
                continue;
            }
            let primary_key = prefs
                .keybindings
                .keys_for(def.command)
                .into_iter()
                .next()
                .unwrap_or_default();
            let rank = if q.is_empty() {
                0
            } else {
                let label_l = def.label.to_ascii_lowercase();
                let cmd_l = def.command.to_ascii_lowercase();
                let group_l = group.to_ascii_lowercase();
                let keys_l = primary_key.to_ascii_lowercase();
                if label_l == q {
                    0
                } else if label_l.starts_with(&q) {
                    1
                } else if label_l.contains(&q) {
                    2
                } else if cmd_l.contains(&q) || group_l.contains(&q) || keys_l.contains(&q) {
                    3
                } else {
                    continue;
                }
            };
            rows.push((
                rank,
                order,
                PaletteRow {
                    command: def.command.to_string(),
                    label: def.label.to_string(),
                    group: (*group).to_string(),
                    keys: primary_key,
                    enabled,
                },
            ));
            order += 1;
        }
    }
    rows.sort_by(|a, b| {
        b.2.enabled
            .cmp(&a.2.enabled)
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    rows.into_iter().map(|(_, _, r)| r).collect()
}

/// Interactive Command Palette with optional persistent [`gpui::ScrollHandle`] tracking.
pub fn command_palette_view_scrolled(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &CommandPaletteState,
    rows: &[PaletteRow],
    scroll: Option<&gpui::ScrollHandle>,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = 560.0_f32;
    let selected = if rows.is_empty() {
        0
    } else {
        state.selected_index.min(rows.len() - 1)
    };

    let query_display = if state.query.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(1.5))
                    .h(px(17.0 * scale))
                    .bg(palette.accent_hsla()),
            )
            .child(
                div()
                    .pl(px(1.0))
                    .font_family(MONO_FONT)
                    .text_size(px(14.0 * scale))
                    .line_height(px(22.0 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child("Search commands…"),
            )
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .font_family(MONO_FONT)
            .text_size(px(14.0 * scale))
            .line_height(px(22.0 * scale))
            .text_color(palette.text_hsla())
            .child(state.query.clone())
            .child(
                div()
                    .w(px(1.5))
                    .h(px(17.0 * scale))
                    .bg(palette.accent_hsla()),
            )
    };

    let search_bar = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(palette.edge_hsla())
        .child(query_display)
        .child(esc_close_button(palette, scale, &on_action));

    let row_lit = palette.row_lit_hsla();
    let mut list = div()
        .id("palette-list")
        .max_h(px(360.0))
        .overflow_y_scroll()
        .when_some(scroll, |d, s| d.track_scroll(s))
        .p(px(6.0))
        .flex()
        .flex_col()
        .gap(px(1.0));

    if rows.is_empty() {
        list = list.child(
            div()
                .py(px(26.0))
                .px(px(14.0))
                .flex()
                .justify_center()
                .font_family(MONO_FONT)
                .text_size(px(13.0 * scale))
                .text_color(palette.dim_text_hsla())
                .child("No matching commands"),
        );
    } else {
        for (idx, item) in rows.iter().enumerate() {
            let is_current = idx == selected;
            let row = div()
                .min_h(px(34.0 * scale))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .when(is_current, |d| d.bg(row_lit))
                .when(!item.enabled, |d| d.opacity(0.42))
                .hover(move |s| s.bg(row_lit))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    highlighted_label(palette, &item.label, &state.query)
                        .flex_1()
                        .min_w_0()
                        .font_family(MONO_FONT)
                        .text_size(px(13.0 * scale))
                        .line_height(px(20.0 * scale))
                        .text_color(palette.text_hsla()),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.keycap_bg_hsla())
                        .font_family(MONO_FONT)
                        .text_size(px(11.0 * scale))
                        .line_height(px(17.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .whitespace_nowrap()
                        .child(item.group.clone()),
                )
                .when(!item.keys.is_empty(), |d| {
                    d.child(
                        div()
                            .min_w(px(64.0))
                            .flex()
                            .justify_end()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0 * scale))
                            .line_height(px(18.0 * scale))
                            .text_color(palette.dim_text_hsla())
                            .whitespace_nowrap()
                            .child(item.keys.clone()),
                    )
                });

            list = list.child(if item.enabled {
                on_click(
                    row,
                    PanelAction::RunCommand(item.command.clone()),
                    &on_action,
                )
            } else {
                row
            });
        }
    }

    let list_wrap = div().relative().child(list).when_some(scroll, |d, s| {
        d.child(crate::design::scroll::bar("palette-scroll", s, 4.0))
    });

    backdrop_scrim(&on_action).child(stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .top(px(140.0))
            .w(px(width))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(search_bar)
            .child(list_wrap),
    ))
}

// ---------------------------------------------------------------------------
// 6. Full Shortcuts Card grouped by category (12-shortcuts-card.png)
// ---------------------------------------------------------------------------

/// Full Shortcuts Card grouped by category matching `12-shortcuts-card.png` and `popovers.css #card`.
pub fn shortcuts_card_view(palette: &ThemePalette, prefs: &Prefs, on_action: PanelCallback) -> Div {
    let scale = ui_scale(prefs);
    let width = (500.0 * scale.max(1.0)).min(600.0);
    let row_hover = palette.row_lit_hsla();

    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(18.0))
        .py(px(13.0))
        .border_b_1()
        .border_color(palette.card_divider_hsla())
        .child(
            div()
                .font_family(HAND_FONT)
                .text_size(px(20.2 * scale))
                .line_height(px(28.0 * scale))
                .text_color(palette.text_hsla())
                .child("Keyboard Shortcuts"),
        )
        .child(esc_close_button(palette, scale, &on_action));

    let mut body = div()
        .id("shortcuts-card-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(18.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0));

    for group in COMMAND_GROUPS {
        let items: Vec<&CommandDef> = DEFAULT_COMMANDS
            .iter()
            .filter(|def| {
                command_group(def.command) == *group
                    && !prefs.keybindings.keys_for(def.command).is_empty()
            })
            .collect();
        if items.is_empty() {
            continue;
        }

        let mut group_box = div()
            .rounded(px(10.0))
            .bg(palette.card_surface_hsla())
            .border_1()
            .border_color(palette.card_divider_hsla())
            .overflow_hidden()
            .flex()
            .flex_col();

        for (i, def) in items.iter().enumerate() {
            let keys = prefs.keybindings.keys_for(def.command).join(" · ");
            let mut row = on_click(
                div()
                    .min_h(px(28.0 * scale))
                    .px(px(12.0))
                    .py(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .hover(move |s| s.bg(row_hover))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0 * scale))
                            .text_color(palette.text_hsla())
                            .child(def.label),
                    )
                    .child(keycap_pill(palette, &keys, scale)),
                PanelAction::RunCommand(def.command.to_string()),
                &on_action,
            );
            if i > 0 {
                row = row.border_t_1().border_color(palette.card_divider_hsla());
            }
            group_box = group_box.child(row);
        }

        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .pl(px(4.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .child(group.to_ascii_uppercase()),
                )
                .child(group_box),
        );
    }

    body = body.child(
        div()
            .px(px(2.0))
            .pt(px(2.0))
            .font_family(MONO_FONT)
            .text_size(px(11.0 * scale))
            .line_height(px(16.5 * scale))
            .text_color(palette.dim_text_hsla())
            .child("Point at underlined text and use arrow keys to cycle alternatives, or Delete to remove. In Vim Normal or Visual mode, use Tab and Shift+Tab."),
    );

    backdrop_scrim(&on_action).child(stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .top(px(44.0))
            .bottom(px(44.0))
            .w(px(width))
            .rounded(px(14.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(head)
            .child(body),
    ))
}

// ---------------------------------------------------------------------------
// 7. Tabbed Settings Modal (32-settings-general through 35-settings-appearance)
// ---------------------------------------------------------------------------

/// Full interactive 4-tab Settings modal matching `32-settings-general.png`,
/// `33-settings-ai.png`, `34-settings-shortcuts.png`, and `35-settings-appearance.png`.
pub fn settings_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &SettingsState,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let modal_w = (760.0 * scale.max(1.0)).min(880.0);

    // Left navigation sidebar
    let mut nav = div()
        .w(px(176.0))
        .flex_shrink_0()
        .bg(palette.panel_hsla())
        .border_r_1()
        .border_color(palette.edge_hsla())
        .px(px(12.0))
        .py(px(20.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .px(px(8.0))
                .pb(px(10.0))
                .font_family(HAND_FONT)
                .text_size(px(20.2 * scale))
                .line_height(px(28.0 * scale))
                .text_color(palette.text_hsla())
                .child("Settings"),
        );

    let row_lit = palette.row_lit_hsla();
    for tab in SettingsTab::ALL {
        let active = state.tab == tab;
        let (badge_hex, glyph) = match tab {
            SettingsTab::General => (0x7a7e8a, "⚙"),
            SettingsTab::Appearance => (0x3686f7, "◐"),
            SettingsTab::Ai => (0xa84cf0, "✦"),
            SettingsTab::Shortcuts => (0xe8862e, "⌘"),
        };
        nav = nav.child(on_click(
            div()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .when(active, |d| d.bg(row_lit))
                .hover(move |s| s.bg(row_lit))
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(5.0))
                        .bg(hsla_hex(badge_hex))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .text_color(hsla_hex(0xffffff))
                        .child(glyph),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_size(px(12.0 * scale))
                        .text_color(if active {
                            palette.text_hsla()
                        } else {
                            palette.dim_text_hsla()
                        })
                        .child(tab.label()),
                ),
            PanelAction::SelectSettingsTab(tab),
            &on_action,
        ));
    }

    // Right scrollable content pane
    let pane_header = div()
        .px(px(24.0))
        .py(px(14.0))
        .border_b_1()
        .border_color(palette.card_divider_hsla())
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .font_family(HAND_FONT)
                .text_size(px(20.2 * scale))
                .line_height(px(28.0 * scale))
                .text_color(palette.text_hsla())
                .child(state.tab.label()),
        )
        .child(esc_close_button(palette, scale, &on_action));

    let tab_body = match state.tab {
        SettingsTab::General => settings_general_tab(palette, prefs, state, scale, &on_action),
        SettingsTab::Appearance => settings_appearance_tab(palette, prefs, scale, &on_action),
        SettingsTab::Ai => settings_ai_tab(palette, state, scale, &on_action),
        SettingsTab::Shortcuts => settings_shortcuts_tab(palette, prefs, state, scale, &on_action),
    };

    let content = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(pane_header)
        .child(
            div()
                .id("settings-pane-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(24.0))
                .py(px(18.0))
                .child(tab_body),
        );

    backdrop_scrim(&on_action).child(stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-modal_w * 0.5))
            .top(px(54.0))
            .bottom(px(54.0))
            .w(px(modal_w))
            .rounded(px(14.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .overflow_hidden()
            .flex()
            .child(nav)
            .child(content),
    ))
}

fn settings_section(palette: &ThemePalette, title: &str, scale: f32, rows: Vec<Div>) -> Div {
    let mut box_el = div()
        .rounded(px(10.0))
        .bg(palette.card_surface_hsla())
        .border_1()
        .border_color(palette.card_divider_hsla())
        .overflow_hidden()
        .flex()
        .flex_col();

    for (idx, mut row) in rows.into_iter().enumerate() {
        if idx > 0 {
            row = row.border_t_1().border_color(palette.card_divider_hsla());
        }
        box_el = box_el.child(row);
    }

    div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .child(
            div()
                .pl(px(4.0))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(11.0 * scale))
                .text_color(palette.text_hsla())
                .child(title.to_string()),
        )
        .child(box_el)
}

fn settings_row(
    palette: &ThemePalette,
    title: &str,
    subtitle: &str,
    scale: f32,
    control: Div,
) -> Div {
    div()
        .px(px(14.0))
        .py(px(10.0))
        .flex()
        .items_center()
        .justify_between()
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
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.0 * scale))
                        .text_color(palette.text_hsla())
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.5 * scale))
                        .line_height(px(15.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .child(subtitle.to_string()),
                ),
        )
        .child(control)
}

fn segmented_control(
    palette: &ThemePalette,
    scale: f32,
    items: Vec<(&str, bool, PanelAction)>,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();
    let mut group = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(7.0))
        .bg(palette.keycap_bg_hsla())
        .border_1()
        .border_color(palette.card_divider_hsla());

    for (label, active, action) in items {
        group = group.child(on_click(
            div()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .when(active, |d| d.bg(hsla_hex_alpha(palette.accent, 0.28)))
                .hover(move |s| s.bg(hover_bg))
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .whitespace_nowrap()
                .child(label.to_string()),
            action,
            cb,
        ));
    }
    group
}

fn settings_general_tab(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &SettingsState,
    scale: f32,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();
    let update_note = state
        .update_status
        .as_deref()
        .unwrap_or("Check GitHub releases for newer native builds.");

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(settings_section(
            palette,
            "Sound",
            scale,
            vec![settings_row(
                palette,
                "Play sounds",
                "Sound effects for cycling alternatives, undo, and other actions.",
                scale,
                toggle_switch(palette, state.sound_enabled, PanelAction::ToggleSound, cb),
            )],
        ))
        .child(settings_section(
            palette,
            "Writing",
            scale,
            vec![
                settings_row(
                    palette,
                    "Spell check",
                    "Underline misspelled words while you write.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.spell_check,
                        PanelAction::RunCommand("pref.spellCheck".to_string()),
                        cb,
                    ),
                ),
                settings_row(
                    palette,
                    "Autocorrect",
                    "Automatically fix common spelling slips.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.autocorrect,
                        PanelAction::RunCommand("pref.autocorrect".to_string()),
                        cb,
                    ),
                ),
                settings_row(
                    palette,
                    "Smart quotes",
                    "Use typographic curly quotes as you type.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.smart_quotes,
                        PanelAction::RunCommand("pref.smartQuotes".to_string()),
                        cb,
                    ),
                ),
            ],
        ))
        .child(settings_section(
            palette,
            "Vim",
            scale,
            vec![
                settings_row(
                    palette,
                    "Vim mode",
                    "Modal editing with Normal, Insert, and Visual modes.",
                    scale,
                    toggle_switch(palette, prefs.vim_mode, PanelAction::ToggleVim, cb),
                ),
                settings_row(
                    palette,
                    "Move by wrapped lines",
                    "Move with j and k by visual line instead of paragraph.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.vim_wrapped_lines,
                        PanelAction::ToggleVimWrapped,
                        cb,
                    ),
                ),
            ],
        ))
        .child(settings_section(
            palette,
            "Updates",
            scale,
            vec![
                settings_row(
                    palette,
                    "Check for updates automatically",
                    update_note,
                    scale,
                    toggle_switch(
                        palette,
                        prefs.check_updates,
                        PanelAction::ToggleCheckUpdates,
                        cb,
                    ),
                ),
                settings_row(
                    palette,
                    "Manual check",
                    "Verify if a newer Thought Box release is available now.",
                    scale,
                    on_click(
                        div()
                            .px(px(11.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(palette.keycap_bg_hsla())
                            .border_1()
                            .border_color(palette.keycap_edge_hsla())
                            .font_family(MONO_FONT)
                            .text_size(px(11.0 * scale))
                            .text_color(palette.text_hsla())
                            .hover(move |s| s.bg(hover_bg))
                            .child("Check Now"),
                        PanelAction::CheckUpdatesNow,
                        cb,
                    ),
                ),
            ],
        ))
}

fn theme_swatch_card(
    palette: &ThemePalette,
    theme: &Theme,
    active: bool,
    scale: f32,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();
    let dots = [
        theme.bg,
        theme.accent,
        theme.sentence_dot,
        theme.paragraph_dot,
        theme.text,
    ];
    let mut circles = div().flex().items_center();
    for (idx, hex) in dots.iter().enumerate() {
        let mut dot = div()
            .w(px(12.0))
            .h(px(12.0))
            .rounded(px(6.0))
            .bg(hsla_hex(*hex))
            .border_1()
            .border_color(hsla_hex_alpha(0xffffff, 0.24));
        if idx > 0 {
            dot = dot.ml(px(-3.0));
        }
        circles = circles.child(dot);
    }

    on_click(
        div()
            .w(px(244.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(if active {
                hsla_hex_alpha(palette.accent, 0.14)
            } else {
                hsla_hex_alpha(palette.text, 0.025)
            })
            .border_1()
            .border_color(if active {
                palette.accent_hsla()
            } else {
                palette.card_divider_hsla()
            })
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(circles)
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0 * scale))
                            .text_color(palette.text_hsla())
                            .whitespace_nowrap()
                            .child(theme.name),
                    ),
            )
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(10.0 * scale))
                    .text_color(if active {
                        palette.accent_hsla()
                    } else {
                        palette.dim_text_hsla()
                    })
                    .child(if active {
                        "✓"
                    } else if theme.kind == ThemeKind::Light {
                        "L"
                    } else {
                        "D"
                    }),
            ),
        PanelAction::SelectTheme(theme.id.to_string()),
        cb,
    )
}

fn settings_appearance_tab(
    palette: &ThemePalette,
    prefs: &Prefs,
    scale: f32,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();

    // 12 bundled theme swatches grid
    let mut swatches = div().flex().flex_wrap().gap(px(7.0));
    for t in THEMES {
        swatches = swatches.child(theme_swatch_card(
            palette,
            t,
            t.id == prefs.theme,
            scale,
            cb,
        ));
    }

    let colors_row = div()
        .px(px(14.0))
        .py(px(11.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.0 * scale))
                        .text_color(palette.text_hsla())
                        .child("Colors (12 bundled)"),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .child(format!(
                            "Light: {} · Dark: {}",
                            prefs.light_theme, prefs.dark_theme
                        )),
                ),
        )
        .child(swatches);

    // Translucency strength steps
    let mut strength_steps = div().flex().items_center().gap(px(4.0));
    for pct in [0_u32, 25, 50, 75, 100] {
        let active = (prefs.translucent_strength - pct as f32).abs() < 12.5;
        strength_steps = strength_steps.child(on_click(
            div()
                .px(px(7.0))
                .py(px(3.5))
                .rounded(px(5.0))
                .bg(if active && prefs.translucent {
                    hsla_hex_alpha(palette.accent, 0.28)
                } else {
                    palette.keycap_bg_hsla()
                })
                .border_1()
                .border_color(if active && prefs.translucent {
                    palette.accent_hsla()
                } else {
                    palette.card_divider_hsla()
                })
                .font_family(MONO_FONT)
                .text_size(px(10.5 * scale))
                .text_color(if prefs.translucent {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.bg(hover_bg))
                .child(format!("{pct}%")),
            PanelAction::SetTranslucentStrength(pct as f32),
            cb,
        ));
    }

    // 7 curated fonts
    let mut font_chips = div().flex().flex_wrap().gap(px(6.0));
    for font in FONTS {
        let active = prefs.font == *font;
        font_chips = font_chips.child(on_click(
            div()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(if active {
                    hsla_hex_alpha(palette.accent, 0.24)
                } else {
                    palette.keycap_bg_hsla()
                })
                .border_1()
                .border_color(if active {
                    palette.accent_hsla()
                } else {
                    palette.card_divider_hsla()
                })
                .font_family((*font).to_string())
                .text_size(px(11.5 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.bg(hover_bg))
                .child(*font),
            PanelAction::SelectFont((*font).to_string()),
            cb,
        ));
    }

    // 6 text widths
    let mut width_chips = div().flex().flex_wrap().gap(px(5.0));
    for (idx, w) in WIDTHS.iter().enumerate() {
        let active = (prefs.width - *w).abs() < 0.01;
        width_chips = width_chips.child(on_click(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(if active {
                    hsla_hex_alpha(palette.accent, 0.24)
                } else {
                    palette.keycap_bg_hsla()
                })
                .border_1()
                .border_color(if active {
                    palette.accent_hsla()
                } else {
                    palette.card_divider_hsla()
                })
                .font_family(MONO_FONT)
                .text_size(px(10.5 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.bg(hover_bg))
                .child(WIDTH_LABELS[idx]),
            PanelAction::SelectWidth(*w),
            cb,
        ));
    }

    // Text size stepper (- / 20px / +)
    let size_controls = div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(on_click(
            div()
                .w(px(26.0))
                .h(px(24.0))
                .rounded(px(5.0))
                .bg(palette.keycap_bg_hsla())
                .border_1()
                .border_color(palette.keycap_edge_hsla())
                .flex()
                .items_center()
                .justify_center()
                .font_family(MONO_FONT)
                .text_size(px(13.0))
                .text_color(palette.text_hsla())
                .hover(move |s| s.bg(hover_bg))
                .child("−"),
            PanelAction::FontSmaller,
            cb,
        ))
        .child(on_click(
            div()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(px(5.0))
                .bg(palette.keycap_bg_hsla())
                .border_1()
                .border_color(palette.keycap_edge_hsla())
                .flex()
                .items_center()
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
                .text_color(palette.text_hsla())
                .hover(move |s| s.bg(hover_bg))
                .child(format!("{} px", prefs.font_size as u32)),
            PanelAction::FontReset,
            cb,
        ))
        .child(on_click(
            div()
                .w(px(26.0))
                .h(px(24.0))
                .rounded(px(5.0))
                .bg(palette.keycap_bg_hsla())
                .border_1()
                .border_color(palette.keycap_edge_hsla())
                .flex()
                .items_center()
                .justify_center()
                .font_family(MONO_FONT)
                .text_size(px(13.0))
                .text_color(palette.text_hsla())
                .hover(move |s| s.bg(hover_bg))
                .child("+"),
            PanelAction::FontLarger,
            cb,
        ));

    let ui_scale_items: Vec<(&str, bool, PanelAction)> = UI_SCALES
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                UI_SCALE_LABELS[i],
                (prefs.ui_scale - *s).abs() < 0.01,
                PanelAction::SelectUiScale(*s),
            )
        })
        .collect();

    let sidebar_items = vec![
        (
            "Default",
            (prefs.sidebar_width - SIDEBAR_WIDTHS[0]).abs() < 0.5,
            PanelAction::SelectSidebarWidth(SIDEBAR_WIDTHS[0]),
        ),
        (
            "Wide",
            (prefs.sidebar_width - SIDEBAR_WIDTHS[1]).abs() < 0.5,
            PanelAction::SelectSidebarWidth(SIDEBAR_WIDTHS[1]),
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(settings_section(
            palette,
            "Theme",
            scale,
            vec![
                settings_row(
                    palette,
                    "Appearance",
                    "Choose Light, Dark, or follow macOS.",
                    scale,
                    segmented_control(
                        palette,
                        scale,
                        vec![
                            (
                                "Light",
                                prefs.appearance == Appearance::Light,
                                PanelAction::SelectAppearance(Appearance::Light),
                            ),
                            (
                                "Dark",
                                prefs.appearance == Appearance::Dark,
                                PanelAction::SelectAppearance(Appearance::Dark),
                            ),
                            (
                                "System",
                                prefs.appearance == Appearance::System,
                                PanelAction::SelectAppearance(Appearance::System),
                            ),
                        ],
                        cb,
                    ),
                ),
                colors_row,
            ],
        ))
        .child(settings_section(
            palette,
            "Window",
            scale,
            vec![
                settings_row(
                    palette,
                    "Translucent background",
                    "Show blurred content behind the window.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.translucent,
                        PanelAction::ToggleTranslucent,
                        cb,
                    ),
                ),
                settings_row(
                    palette,
                    "Strength",
                    "Controls transparency while keeping text readable.",
                    scale,
                    strength_steps,
                ),
            ],
        ))
        .child(settings_section(
            palette,
            "Interface",
            scale,
            vec![
                settings_row(
                    palette,
                    "UI font size",
                    "Scales cards, menus, sidebars, and tooltips.",
                    scale,
                    segmented_control(palette, scale, ui_scale_items, cb),
                ),
                settings_row(
                    palette,
                    "Sidebar width",
                    "Width of the Alternatives, Overflow, and Review sidebars.",
                    scale,
                    segmented_control(palette, scale, sidebar_items, cb),
                ),
            ],
        ))
        .child(settings_section(
            palette,
            "Text",
            scale,
            vec![
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.0 * scale))
                            .text_color(palette.text_hsla())
                            .child("Font (7 curated)"),
                    )
                    .child(font_chips),
                settings_row(
                    palette,
                    "Text size",
                    &format!(
                        "Document font size (line height {} px). Click value to reset.",
                        prefs.line_height() as u32
                    ),
                    scale,
                    size_controls,
                ),
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.0 * scale))
                            .text_color(palette.text_hsla())
                            .child("Text width"),
                    )
                    .child(width_chips),
            ],
        ))
}

fn settings_ai_tab(
    palette: &ThemePalette,
    state: &SettingsState,
    scale: f32,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();

    let providers = [
        ("offline", "Offline"),
        ("openai", "OpenAI"),
        ("anthropic", "Anthropic"),
        ("ollama", "Ollama"),
    ];
    let provider_items: Vec<(&str, bool, PanelAction)> = providers
        .iter()
        .map(|(id, label)| {
            (
                *label,
                state.ai_provider.eq_ignore_ascii_case(id),
                PanelAction::SetAiProvider((*id).to_string()),
            )
        })
        .collect();

    let preset_models = [
        "offline-studio",
        "gpt-4.1-mini",
        "claude-sonnet-4-5",
        "llama3.2",
    ];
    let mut model_chips = div().flex().flex_wrap().gap(px(5.0));
    for m in preset_models {
        let active = state.ai_model == m;
        model_chips = model_chips.child(on_click(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(if active {
                    hsla_hex_alpha(palette.accent, 0.24)
                } else {
                    palette.keycap_bg_hsla()
                })
                .border_1()
                .border_color(if active {
                    palette.accent_hsla()
                } else {
                    palette.card_divider_hsla()
                })
                .font_family(MONO_FONT)
                .text_size(px(10.5 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.bg(hover_bg))
                .child(m),
            PanelAction::SetAiModel(m.to_string()),
            cb,
        ));
    }

    let keychain_badge = div()
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .bg(if state.ai_key_configured {
            hsla_hex_alpha(palette.review_ins, 0.16)
        } else {
            hsla_hex_alpha(palette.review, 0.16)
        })
        .border_1()
        .border_color(if state.ai_key_configured {
            hsla_hex_alpha(palette.review_ins, 0.40)
        } else {
            hsla_hex_alpha(palette.review, 0.40)
        })
        .font_family(MONO_FONT)
        .text_size(px(10.5 * scale))
        .text_color(if state.ai_key_configured {
            palette.review_ins_hsla()
        } else {
            palette.review_hsla()
        })
        .child(if state.ai_key_configured {
            "Keychain · Configured"
        } else {
            "No key · Offline fallback"
        });

    let endpoint_box = div()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(palette.bg_hsla())
        .border_1()
        .border_color(palette.edge_hsla())
        .font_family(MONO_FONT)
        .text_size(px(11.0 * scale))
        .text_color(palette.dim_text_hsla())
        .child(state.ai_endpoint.clone());

    let status_note = state.ai_status.as_deref().unwrap_or(
        "Offline Studio runs locally when no API key is stored in Keychain or WRITEON_API_KEY. Lab trim, typos, marks, and alternatives stay functional offline.",
    );

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(settings_section(
            palette,
            "Service",
            scale,
            vec![
                settings_row(
                    palette,
                    "Provider",
                    "API protocol for AI alternatives and Lab passes.",
                    scale,
                    segmented_control(palette, scale, provider_items, cb),
                ),
                settings_row(
                    palette,
                    "API key",
                    "Stored in macOS Keychain and never displayed again. Or set WRITEON_API_KEY.",
                    scale,
                    keychain_badge,
                ),
                settings_row(
                    palette,
                    "Address",
                    "API base URL. Leave default for standard endpoints.",
                    scale,
                    endpoint_box,
                ),
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(12.0 * scale))
                                    .text_color(palette.text_hsla())
                                    .child("Model"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.5 * scale))
                                    .text_color(palette.accent_hsla())
                                    .child(state.ai_model.clone()),
                            ),
                    )
                    .child(model_chips),
            ],
        ))
        .child(
            div()
                .px(px(14.0))
                .py(px(11.0))
                .rounded(px(10.0))
                .bg(hsla_hex_alpha(palette.accent, 0.08))
                .border_1()
                .border_color(hsla_hex_alpha(palette.accent, 0.24))
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
                .line_height(px(17.0 * scale))
                .text_color(palette.text_hsla())
                .child(status_note.to_string()),
        )
}

fn settings_shortcuts_tab(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &SettingsState,
    scale: f32,
    cb: &PanelCallback,
) -> Div {
    let hover_bg = palette.row_lit_hsla();
    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(settings_section(
            palette,
            "Vim",
            scale,
            vec![
                settings_row(
                    palette,
                    "Vim mode",
                    "Modal editing with Normal, Insert, and Visual modes.",
                    scale,
                    toggle_switch(palette, prefs.vim_mode, PanelAction::ToggleVim, cb),
                ),
                settings_row(
                    palette,
                    "Move by wrapped lines",
                    "Move with j and k by visual line instead of paragraph.",
                    scale,
                    toggle_switch(
                        palette,
                        prefs.vim_wrapped_lines,
                        PanelAction::ToggleVimWrapped,
                        cb,
                    ),
                ),
            ],
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pt(px(2.0))
                .child(
                    div()
                        .pl(px(4.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.5 * scale))
                        .text_color(palette.text_hsla())
                        .child("App Shortcuts"),
                )
                .child(on_click(
                    div()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(palette.keycap_bg_hsla())
                        .border_1()
                        .border_color(palette.keycap_edge_hsla())
                        .font_family(MONO_FONT)
                        .text_size(px(10.5 * scale))
                        .text_color(palette.text_hsla())
                        .hover(move |s| s.bg(hover_bg))
                        .child("Reset All"),
                    PanelAction::ResetAllKeys,
                    cb,
                )),
        );

    for group in COMMAND_GROUPS {
        let defs: Vec<&CommandDef> = DEFAULT_COMMANDS
            .iter()
            .filter(|def| command_group(def.command) == *group)
            .collect();
        if defs.is_empty() {
            continue;
        }

        let mut rows = Vec::with_capacity(defs.len());
        for def in defs {
            let is_recording = state.recording_command.as_deref() == Some(def.command);
            let live_keys = prefs.keybindings.keys_for(def.command);
            let chord_label = if is_recording {
                "Press keys…".to_string()
            } else if live_keys.is_empty() {
                "Unbound".to_string()
            } else {
                live_keys.join(" · ")
            };
            let is_custom = live_keys.iter().map(String::as_str).collect::<Vec<_>>() != def.keys;

            let record_pill = on_click(
                div()
                    .min_w(px(116.0))
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded(px(6.0))
                    .bg(if is_recording {
                        hsla_hex_alpha(palette.accent, 0.24)
                    } else {
                        palette.keycap_bg_hsla()
                    })
                    .border_1()
                    .border_color(if is_recording {
                        palette.accent_hsla()
                    } else {
                        palette.keycap_edge_hsla()
                    })
                    .flex()
                    .justify_center()
                    .font_family(MONO_FONT)
                    .text_size(px(11.0 * scale))
                    .text_color(if is_recording {
                        palette.accent_hsla()
                    } else if live_keys.is_empty() {
                        palette.tip_hsla()
                    } else {
                        palette.text_hsla()
                    })
                    .hover(move |s| s.bg(hover_bg))
                    .child(chord_label),
                PanelAction::StartRecordKey(def.command.to_string()),
                cb,
            );

            let reset_btn = on_click(
                div()
                    .px(px(6.0))
                    .py(px(3.5))
                    .rounded(px(5.0))
                    .font_family(MONO_FONT)
                    .text_size(px(11.0 * scale))
                    .text_color(if is_custom {
                        palette.accent_hsla()
                    } else {
                        palette.dim_icon_hsla()
                    })
                    .hover(move |s| s.bg(hover_bg))
                    .child("↺"),
                PanelAction::ResetKey(def.command.to_string()),
                cb,
            );

            rows.push(
                div()
                    .px(px(12.0))
                    .py(px(7.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5 * scale))
                            .text_color(palette.text_hsla())
                            .child(def.label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(record_pill)
                            .child(reset_btn),
                    ),
            );
        }

        root = root.child(settings_section(
            palette,
            &group.to_ascii_uppercase(),
            scale,
            rows,
        ));
    }

    root
}

// ---------------------------------------------------------------------------
// 8. Export / Source Overlay (15-export.png)
// ---------------------------------------------------------------------------

/// Full interactive Export / Source modal matching `15-export.png` and `popovers.css #source`.
pub fn source_overlay_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    doc: &Editor,
    state: &SourceOverlayState,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = 760.0_f32;
    let text_color = palette.text_hsla();
    let row_hover = palette.row_lit_hsla();

    let mut tabs = div().flex().items_stretch().gap(px(22.0));
    for (fmt, label, cmd) in [
        (ExportFormat::Markdown, "Markdown", "source.format.markdown"),
        (ExportFormat::PlainText, "Plain Text", "source.format.plain"),
        (ExportFormat::RichText, "Rich Text", "source.format.rich"),
    ] {
        let active = state.format == fmt;
        tabs = tabs.child(on_click(
            div()
                .h_full()
                .flex()
                .flex_col()
                .justify_center()
                .relative()
                .font_family(".AppleSystemUIFont")
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.0 * scale))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .hover(move |s| s.text_color(text_color))
                .child(label)
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(1.5))
                            .rounded(px(1.0))
                            .bg(palette.accent_hsla()),
                    )
                }),
            PanelAction::RunCommand(cmd.to_string()),
            &on_action,
        ));
    }

    let mut head_right = div().flex().items_center().gap(px(10.0));
    if state.trimmed {
        head_right = head_right.child(
            div()
                .font_family(".AppleSystemUIFont")
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.5 * scale))
                .text_color(palette.lab_hsla())
                .child("Trimmed"),
        );
    }
    head_right = head_right.child(esc_close_button(palette, scale, &on_action));

    let head = div()
        .h(px(48.0 * scale))
        .pl(px(28.0))
        .pr(px(20.0))
        .border_b_1()
        .border_color(palette.card_divider_hsla())
        .flex()
        .items_stretch()
        .justify_between()
        .child(tabs)
        .child(head_right);

    let md = doc.markdown();
    let plain = editor::format::plain_text(doc.blocks(), true, false, false);
    let word_count = plain.split_whitespace().count();
    let byte_count = match state.format {
        ExportFormat::Markdown => md.len(),
        ExportFormat::PlainText | ExportFormat::RichText => plain.len(),
    };

    let preview: Div = match state.format {
        ExportFormat::Markdown => div()
            .font_family(MONO_FONT)
            .text_size(px(13.5 * scale))
            .line_height(px(23.0 * scale))
            .text_color(palette.text_hsla())
            .child(md),
        ExportFormat::PlainText => div()
            .font_family(prefs.font.clone())
            .text_size(px(15.0 * scale))
            .line_height(px(25.5 * scale))
            .text_color(palette.text_hsla())
            .child(plain),
        ExportFormat::RichText => {
            let mut rich = div().flex().flex_col().gap(px(10.0));
            for block in doc.blocks() {
                let text = block.text();
                match block.kind {
                    BlockKind::Blank => continue,
                    BlockKind::H(level) => {
                        let sz = match level {
                            1 => 22.0,
                            2 => 18.5,
                            _ => 16.0,
                        };
                        rich = rich.child(
                            div()
                                .font_family(prefs.font.clone())
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(sz * scale))
                                .line_height(px(sz * 1.3 * scale))
                                .text_color(palette.heading_hsla())
                                .child(text),
                        );
                    }
                    BlockKind::Quote => {
                        rich = rich.child(
                            div()
                                .pl(px(14.0))
                                .py(px(2.0))
                                .border_l_2()
                                .border_color(palette.accent_hsla())
                                .font_family(prefs.font.clone())
                                .text_size(px(14.5 * scale))
                                .line_height(px(23.0 * scale))
                                .text_color(palette.dim_text_hsla())
                                .child(text),
                        );
                    }
                    BlockKind::Code => {
                        rich = rich.child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(6.0))
                                .bg(palette.card_surface_hsla())
                                .border_1()
                                .border_color(palette.card_divider_hsla())
                                .font_family(MONO_FONT)
                                .text_size(px(12.5 * scale))
                                .line_height(px(20.0 * scale))
                                .text_color(palette.text_hsla())
                                .child(text),
                        );
                    }
                    BlockKind::Ul | BlockKind::Ol => {
                        let bullet = if block.kind == BlockKind::Ul {
                            "• "
                        } else {
                            "1. "
                        };
                        rich = rich.child(
                            div()
                                .pl(px(8.0))
                                .flex()
                                .gap(px(6.0))
                                .font_family(prefs.font.clone())
                                .text_size(px(15.0 * scale))
                                .line_height(px(24.0 * scale))
                                .child(div().text_color(palette.accent_hsla()).child(bullet))
                                .child(div().text_color(palette.text_hsla()).child(text)),
                        );
                    }
                    BlockKind::P => {
                        rich = rich.child(
                            div()
                                .font_family(prefs.font.clone())
                                .text_size(px(15.0 * scale))
                                .line_height(px(25.0 * scale))
                                .text_color(palette.text_hsla())
                                .child(text),
                        );
                    }
                }
            }
            rich
        }
    };

    let foot = div()
        .h(px(50.0 * scale))
        .pl(px(28.0))
        .pr(px(20.0))
        .border_t_1()
        .border_color(palette.card_divider_hsla())
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .font_family(".AppleSystemUIFont")
                .text_size(px(12.0 * scale))
                .text_color(palette.dim_text_hsla())
                .child(format!(
                    "{word_count} {}, {byte_count} bytes",
                    if word_count == 1 { "word" } else { "words" }
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(on_click(
                    div()
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .font_family(".AppleSystemUIFont")
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.0 * scale))
                        .text_color(if state.copied {
                            palette.accent_hsla()
                        } else {
                            palette.text_hsla()
                        })
                        .hover(move |s| s.bg(row_hover))
                        .child(if state.copied { "Copied" } else { "Copy" }),
                    PanelAction::ExportCopy,
                    &on_action,
                ))
                .child(on_click(
                    div()
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(palette.keycap_bg_hsla())
                        .border_1()
                        .border_color(palette.keycap_edge_hsla())
                        .font_family(".AppleSystemUIFont")
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.0 * scale))
                        .text_color(palette.text_hsla())
                        .hover(move |s| s.bg(row_hover))
                        .child("Export…"),
                    PanelAction::ExportSave,
                    &on_action,
                )),
        );

    backdrop_scrim(&on_action).child(stop_clicks(
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .top(px(70.0))
            .bottom(px(70.0))
            .w(px(width))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .id("source-preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(40.0))
                    .pt(px(28.0))
                    .pb(px(34.0))
                    .child(preview),
            )
            .child(foot),
    ))
}

// ---------------------------------------------------------------------------
// 9. Share Popover (16-share.png)
// ---------------------------------------------------------------------------

/// Full interactive Share popover matching `16-share.png` and `popovers.css #sharemenu`.
pub fn share_popover_view(palette: &ThemePalette, prefs: &Prefs, on_action: PanelCallback) -> Div {
    let scale = ui_scale(prefs);
    let hover_bg = palette.row_lit_hsla();

    let item = |glyph: &str, label: &str, keys: &str, action: PanelAction| {
        on_click(
            div()
                .h(px(32.0 * scale))
                .px(px(10.0))
                .rounded(px(8.0))
                .hover(move |s| s.bg(hover_bg))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            div()
                                .w(px(16.0))
                                .flex()
                                .justify_center()
                                .font_family(MONO_FONT)
                                .text_size(px(12.0 * scale))
                                .text_color(palette.lit_icon_hsla())
                                .child(glyph.to_string()),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(13.0 * scale))
                                .text_color(palette.text_hsla())
                                .whitespace_nowrap()
                                .child(label.to_string()),
                        ),
                )
                .when(!keys.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5 * scale))
                            .text_color(palette.dim_text_hsla())
                            .whitespace_nowrap()
                            .child(keys.to_string()),
                    )
                }),
            action,
            &on_action,
        )
    };

    let twitter_keys = prefs.keybindings.keys_for("post").join(" / ");
    let obsidian_keys = prefs.keybindings.keys_for("export.obsidian").join(" / ");
    let export_keys = prefs.keybindings.keys_for("source").join(" / ");

    stop_clicks(
        div()
            .absolute()
            .left(px(16.0))
            .bottom(px(52.0))
            .min_w(px(236.0 * scale.max(1.0)))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .p(px(5.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .child(item(
                "𝕏",
                "Twitter",
                &twitter_keys,
                PanelAction::ShareTo("twitter".to_string()),
            ))
            .child(item(
                "@",
                "Threads",
                "",
                PanelAction::ShareTo("threads".to_string()),
            ))
            .child(item(
                "in",
                "LinkedIn",
                "",
                PanelAction::ShareTo("linkedin".to_string()),
            ))
            .child(item(
                "◆",
                "Obsidian",
                &obsidian_keys,
                PanelAction::ShareTo("obsidian".to_string()),
            ))
            .child(
                div()
                    .my(px(4.0))
                    .mx(px(6.0))
                    .h(px(1.0))
                    .bg(palette.card_divider_hsla()),
            )
            .child(item(
                "↓",
                "Export…",
                &export_keys,
                PanelAction::RunCommand("source".to_string()),
            )),
    )
}

// ---------------------------------------------------------------------------
// 10. Inline Link Popover (10-links.png)
// ---------------------------------------------------------------------------

/// Interactive inline Link popover matching `10-links.png`, `index.html #linkpop`,
/// and `popovers.css #linkpop`.
pub fn link_popover_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &LinkPopoverState,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = 412.0 * scale.max(1.0);
    let has_error = state.error.is_some();
    let apply_hover = hsla_hex_alpha(palette.accent, 0.34);
    let remove_hover = hsla_hex_alpha(palette.lab, 0.26);

    let url_display = if state.url.is_empty() {
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(1.5))
                    .h(px(15.0 * scale))
                    .bg(palette.accent_hsla()),
            )
            .child(
                div()
                    .pl(px(2.0))
                    .font_family(MONO_FONT)
                    .text_size(px(12.5 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child("Paste or type a link…"),
            )
    } else {
        div()
            .flex()
            .items_center()
            .font_family(MONO_FONT)
            .text_size(px(12.5 * scale))
            .text_color(palette.text_hsla())
            .child(state.url.clone())
            .child(
                div()
                    .w(px(1.5))
                    .h(px(15.0 * scale))
                    .bg(palette.accent_hsla()),
            )
    };

    let mut row = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(30.0 * scale))
                .px(px(9.0))
                .rounded(px(7.0))
                .bg(hsla_hex_alpha(palette.text, 0.055))
                .border_1()
                .border_color(if has_error {
                    palette.lab_hsla()
                } else {
                    hsla_hex_alpha(palette.accent, 0.65)
                })
                .flex()
                .items_center()
                .overflow_hidden()
                .child(url_display),
        )
        .child(on_click(
            div()
                .h(px(30.0 * scale))
                .px(px(9.0))
                .rounded(px(7.0))
                .bg(hsla_hex_alpha(palette.accent, 0.22))
                .hover(move |s| s.bg(apply_hover))
                .flex()
                .items_center()
                .gap(px(5.0))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.0 * scale))
                .text_color(palette.text_hsla())
                .child(if state.has_existing_link {
                    "Save"
                } else {
                    "Add"
                })
                .child(
                    div()
                        .text_size(px(11.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .child("⌘↵"),
                ),
            PanelAction::SetLink(state.url.clone()),
            &on_action,
        ));

    if state.has_existing_link {
        row = row.child(on_click(
            div()
                .h(px(30.0 * scale))
                .px(px(9.0))
                .rounded(px(7.0))
                .bg(hsla_hex_alpha(palette.lab, 0.14))
                .hover(move |s| s.bg(remove_hover))
                .flex()
                .items_center()
                .gap(px(5.0))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.0 * scale))
                .text_color(palette.lab_hsla())
                .child("Remove")
                .child(
                    div()
                        .text_size(px(11.0 * scale))
                        .text_color(hsla_hex_alpha(palette.lab, 0.72))
                        .child("⌘⌫"),
                ),
            PanelAction::RemoveLink,
            &on_action,
        ));
    }

    let mut pop = stop_clicks(
        div()
            .absolute()
            .left(px(state.x.max(12.0)))
            .top(px(state.y.max(40.0)))
            .w(px(width))
            .p(px(6.0))
            .rounded(px(11.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(row),
    );

    if let Some(err) = &state.error {
        pop = pop.child(
            div()
                .px(px(3.0))
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
                .text_color(palette.lab_hsla())
                .child(err.clone()),
        );
    }

    pop
}

// ---------------------------------------------------------------------------
// 11. Right-Click Context Menu (`web/src/features/contextmenu.ts` & `#menu`)
// ---------------------------------------------------------------------------

/// Interactive right-click Context Menu matching `popovers.css #menu` and `contextmenu.ts`.
pub fn context_menu_view(
    palette: &ThemePalette,
    prefs: &Prefs,
    state: &ContextMenuState,
    selected: usize,
    on_action: PanelCallback,
) -> Div {
    let scale = ui_scale(prefs);
    let width = 376.0 * scale.max(1.0);
    let hover_bg = palette.row_lit_hsla();
    let suffix = match &state.target_label {
        Some(lbl) if !lbl.is_empty() => format!(" for “{}”", truncate_chars(lbl, 18)),
        _ if state.has_target => " for selection".to_string(),
        _ => String::new(),
    };

    let primary_key = |cmd: &str| {
        prefs
            .keybindings
            .keys_for(cmd)
            .into_iter()
            .next()
            .unwrap_or_default()
    };

    let entries = [
        (
            format!("Alternatives{suffix}"),
            primary_key("alternatives"),
            state.has_target,
            PanelAction::RunCommand("alternatives".to_string()),
        ),
        (
            format!("AI Alternatives{suffix}"),
            primary_key("ai-alternatives"),
            state.has_target,
            PanelAction::TriggerAiAlternatives,
        ),
        (
            if state.is_ghosted {
                "Revive".to_string()
            } else {
                "Ghost".to_string()
            },
            primary_key("ghost"),
            state.can_ghost,
            PanelAction::RunCommand("ghost".to_string()),
        ),
        (
            "Stash in Overflow".to_string(),
            primary_key("stash"),
            state.can_stash,
            PanelAction::RunCommand("stash".to_string()),
        ),
    ];

    let mut menu = stop_clicks(
        div()
            .absolute()
            .left(px(state.x.max(8.0)))
            .top(px(state.y.max(8.0)))
            .w(px(width))
            .p(px(5.0))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .flex()
            .flex_col()
            .gap(px(1.0)),
    );

    for (idx, (label, keys, enabled, action)) in entries.into_iter().enumerate() {
        let is_selected = enabled && idx == selected;
        let row = div()
            .h(px(31.0 * scale))
            .px(px(10.0))
            .rounded(px(8.0))
            .when(is_selected, |d| d.bg(hover_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .font_family(MONO_FONT)
            .text_size(px(13.0 * scale))
            .text_color(if enabled {
                palette.text_hsla()
            } else {
                hsla_hex_alpha(palette.text, 0.30)
            })
            .child(div().flex_1().min_w_0().overflow_hidden().child(label))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(if enabled {
                        palette.dim_text_hsla()
                    } else {
                        hsla_hex_alpha(palette.text, 0.18)
                    })
                    .whitespace_nowrap()
                    .child(keys),
            );

        menu = menu.child(if enabled {
            on_click(row.hover(move |s| s.bg(hover_bg)), action, &on_action)
        } else {
            row
        });
    }

    backdrop_scrim(&on_action).child(menu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::palette_from_theme;
    use crate::studio::Suggestion;

    #[test]
    fn command_filtering_matches_label_id_and_group() {
        let prefs = Prefs::default();
        let doc = Editor::new("Hello world.".to_string());
        let all = build_palette_rows("", &prefs, &doc, 0, &crate::state::LabPhase::Closed, false);
        assert!(
            all.iter()
                .all(|c| !PALETTE_EXCLUDED_COMMANDS.contains(&c.command.as_str()))
        );

        let lab = build_palette_rows(
            "lab",
            &prefs,
            &doc,
            0,
            &crate::state::LabPhase::Closed,
            false,
        );
        assert!(lab.iter().any(|c| c.command == "lab"));

        let writing = build_palette_rows(
            "Writing",
            &prefs,
            &doc,
            0,
            &crate::state::LabPhase::Closed,
            false,
        );
        assert!(writing.iter().any(|c| c.command == "bold"));
    }

    #[test]
    fn all_panel_views_construct_cleanly_in_dark_and_light() {
        let prefs = Prefs::default();
        let mut doc = Editor::new("The best ideas show up on long runs.".to_string());
        doc.select(9..14);
        let id = doc.create_group().unwrap();
        doc.add_variant(&id, "thoughts");
        doc.set_overflow("One spare line.\n\nSecond spare line.".to_string());

        let suggestions = vec![Suggestion {
            range: 0..3,
            replacement: "A".into(),
            reason: "Tighter opening".into(),
        }];

        let cb: PanelCallback = Arc::new(|_, _, _| {});
        for theme_id in ["write-on", "write-on-light"] {
            let p = &palette_from_theme(crate::prefs::theme_by_id(theme_id));
            let _ = lab_bar_view(
                p,
                &prefs,
                &LabState {
                    suggestions: suggestions.clone(),
                    walk_index: Some(0),
                    ..LabState::default()
                },
                Arc::clone(&cb),
            );
            let rows =
                build_palette_rows("", &prefs, &doc, 0, &crate::state::LabPhase::Closed, false);
            let _ = command_palette_view_scrolled(
                p,
                &prefs,
                &CommandPaletteState::default(),
                &rows,
                None,
                Arc::clone(&cb),
            );
            let _ = shortcuts_card_view(p, &prefs, Arc::clone(&cb));
            let _ = source_overlay_view(
                p,
                &prefs,
                &doc,
                &SourceOverlayState::default(),
                Arc::clone(&cb),
            );
            let _ = share_popover_view(p, &prefs, Arc::clone(&cb));

            for tab in SettingsTab::ALL {
                let st = SettingsState {
                    tab,
                    recording_command: Some("bold".into()),
                    ..SettingsState::default()
                };
                let _ = settings_view(p, &prefs, &st, Arc::clone(&cb));
            }
            let _ = lab_walk_card_view(
                p,
                &prefs,
                &LabState {
                    suggestions: suggestions.clone(),
                    walk_index: Some(0),
                    ..LabState::default()
                },
                Arc::clone(&cb),
            );
            let _ = link_popover_view(
                p,
                &prefs,
                &LinkPopoverState {
                    url: "https://example.com".into(),
                    has_existing_link: true,
                    ..LinkPopoverState::default()
                },
                Arc::clone(&cb),
            );
            let _ = context_menu_view(
                p,
                &prefs,
                &ContextMenuState {
                    target_label: Some("ideas".into()),
                    has_target: true,
                    can_ghost: true,
                    can_stash: true,
                    ..ContextMenuState::default()
                },
                0,
                Arc::clone(&cb),
            );
        }
    }
}
