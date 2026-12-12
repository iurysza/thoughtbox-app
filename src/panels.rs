//! Native GPUI sidebars and modal overlays for Thought Box RS.
//!
//! Styled directly from the active [`ThemePalette`] and typography constants in
//! [`crate::chrome`]: `Caveat` (20.2px / 28px) for panel headers and `IBM Plex Mono`
//! for controls, cards, and shortcuts.

use crate::chrome::{HAND_FONT, MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::control::review::{Kind, ReviewItem, Status};
use crate::prefs::{DEFAULT_COMMANDS, FONTS, Prefs, THEMES, WIDTH_LABELS, WIDTHS};
use crate::studio::Suggestion;
use editor::{Editor, Scope};
use gpui::{Div, FontWeight, Styled, div, prelude::*, px, relative};

fn panel_frame(palette: &ThemePalette, width: f32, title: &str, subtitle: &str) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(width))
        .bg(hsla_hex(palette.panel))
        .border_l_1()
        .border_color(hsla_hex(palette.edge))
        .pt(px(44.0))
        .px(px(18.0))
        .pb(px(56.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .child(
                    div()
                        .font_family(HAND_FONT)
                        .text_size(px(20.2))
                        .line_height(px(28.0))
                        .text_color(palette.text_hsla())
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(hsla_hex(palette.dim_text))
                        .child(subtitle.to_string()),
                ),
        )
}

fn modal_card(palette: &ThemePalette, width: f32, top: f32, title: &str, hint: &str) -> Div {
    div()
        .absolute()
        .left(relative(0.5))
        .ml(px(-width * 0.5))
        .top(px(top))
        .w(px(width))
        .rounded(px(10.0))
        .bg(hsla_hex(palette.popover))
        .border_1()
        .border_color(hsla_hex(palette.popover_edge))
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .pb(px(6.0))
                .border_b_1()
                .border_color(hsla_hex(palette.edge))
                .child(
                    div()
                        .font_family(HAND_FONT)
                        .text_size(px(20.2))
                        .line_height(px(28.0))
                        .text_color(palette.text_hsla())
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(hsla_hex(palette.dim_text))
                        .child(hint.to_string()),
                ),
        )
}

pub fn alternatives_panel(palette: &ThemePalette, prefs: &Prefs, doc: &Editor) -> Div {
    let groups = doc.alternatives();
    let sel = doc.selection();
    let active_group = groups
        .iter()
        .find(|g| g.range.start <= sel.start && sel.start <= g.range.end)
        .or_else(|| groups.first());

    let (title, subtitle) = match active_group {
        Some(g) => (
            match g.scope {
                Scope::Word => "Word",
                Scope::Sentence => "Sentence",
                Scope::Paragraph => "Paragraph",
            },
            format!("{}/{}", g.active + 1, g.variants),
        ),
        None => ("Alternatives", "none".to_string()),
    };

    let mut root = panel_frame(palette, prefs.sidebar_width, title, &subtitle);

    if let Some(span) = active_group
        && let Some(group) = doc.groups().get(&span.id)
    {
        for (idx, variant) in group.variants.iter().enumerate() {
            let is_active = idx == group.active;
            let is_ai = group.is_ai(idx);
            let bg = if is_active {
                hsla_hex_alpha(palette.accent, 0.16)
            } else {
                hsla_hex(palette.popover)
            };
            let border = if is_active {
                palette.accent_hsla()
            } else {
                hsla_hex(palette.popover_edge)
            };
            let mut card = div()
                .rounded(px(6.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .px(px(10.0))
                .py(px(8.0))
                .font_family(MONO_FONT)
                .text_size(px(12.5 * prefs.ui_scale))
                .line_height(px(19.0 * prefs.ui_scale))
                .text_color(palette.text_hsla())
                .child(variant.clone());

            if is_ai {
                card = card.child(
                    div()
                        .mt(px(4.0))
                        .font_family(MONO_FONT)
                        .text_size(px(9.5))
                        .text_color(palette.accent_hsla())
                        .child("AI"),
                );
            }
            root = root.child(card);
        }
    } else {
        root = root.child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .text_color(hsla_hex(palette.dim_text))
                .child("Select a word or sentence and press Ctrl+Shift+A or Ctrl+Shift+G."),
        );
    }

    root.child(
        div()
            .mt(px(6.0))
            .font_family(MONO_FONT)
            .text_size(px(10.0))
            .text_color(hsla_hex(palette.tip))
            .child("Ctrl+N / Ctrl+P cycle · Ctrl+Shift+G AI"),
    )
}

pub fn overflow_panel(palette: &ThemePalette, prefs: &Prefs, doc: &Editor) -> Div {
    let overflow = doc.overflow().trim();
    let count = if overflow.is_empty() {
        0
    } else {
        overflow.split("\n\n").count()
    };
    let mut root = panel_frame(
        palette,
        prefs.sidebar_width,
        "Overflow",
        &format!("{count} {}", if count == 1 { "clip" } else { "clips" }),
    );

    if overflow.is_empty() {
        root = root.child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .text_color(hsla_hex(palette.dim_text))
                .child("Spare lines wait here. Select text and press Ctrl+Shift+X to stash."),
        );
    } else {
        for chunk in overflow.split("\n\n") {
            let trimmed = chunk.trim();
            if trimmed.is_empty() {
                continue;
            }
            root = root.child(
                div()
                    .rounded(px(6.0))
                    .bg(hsla_hex(palette.popover))
                    .border_1()
                    .border_color(hsla_hex(palette.popover_edge))
                    .px(px(10.0))
                    .py(px(8.0))
                    .font_family(MONO_FONT)
                    .text_size(px(12.0 * prefs.ui_scale))
                    .line_height(px(18.0 * prefs.ui_scale))
                    .text_color(palette.text_hsla())
                    .child(trimmed.to_string()),
            );
        }
    }

    root.child(
        div()
            .mt(px(4.0))
            .font_family(MONO_FONT)
            .text_size(px(10.0))
            .text_color(hsla_hex(palette.tip))
            .child("Ctrl+Shift+X stash · Ctrl+Return insert"),
    )
}

pub fn review_panel(
    palette: &ThemePalette,
    prefs: &Prefs,
    reviews: &[ReviewItem],
    active_id: Option<&str>,
) -> Div {
    let open_count = reviews.iter().filter(|r| r.status == Status::Open).count();
    let subtitle = format!("{open_count} open / {}", reviews.len());
    let mut root = panel_frame(palette, prefs.review_width(), "Review", &subtitle);

    if reviews.is_empty() {
        root = root.child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .text_color(hsla_hex(palette.dim_text))
                .child("No review notes yet. Use `writeon comment` or `writeon suggest`."),
        );
    } else {
        for item in reviews {
            let is_active = active_id == Some(item.id.as_str());
            let is_open = item.status == Status::Open;
            let border = if is_active {
                palette.review_hsla()
            } else {
                hsla_hex(palette.popover_edge)
            };
            let mut card = div()
                .rounded(px(6.0))
                .bg(hsla_hex(palette.popover))
                .border_1()
                .border_color(border)
                .px(px(10.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(5.0));

            let badge = match item.kind {
                Kind::Suggestion => "SUGGESTION",
                Kind::Comment => "COMMENT",
                Kind::General => "NOTE",
            };
            let status_label = item.status.tag();
            card = card.child(
                div()
                    .flex()
                    .justify_between()
                    .font_family(MONO_FONT)
                    .text_size(px(9.5))
                    .child(
                        div()
                            .text_color(if is_open {
                                palette.review_hsla()
                            } else {
                                hsla_hex(palette.dim_text)
                            })
                            .child(format!("{badge} · {}", item.id)),
                    )
                    .child(
                        div()
                            .text_color(hsla_hex(palette.dim_text))
                            .child(status_label.to_string()),
                    ),
            );

            if let Some(anchor) = &item.anchor
                && !anchor.quote.is_empty()
            {
                card = card.child(
                    div()
                        .pl(px(6.0))
                        .border_l_2()
                        .border_color(palette.review_hsla())
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(hsla_hex(palette.dim_text))
                        .child(format!("\"{}\"", anchor.quote)),
                );
            }

            if !item.body.is_empty() {
                card = card.child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.5 * prefs.ui_scale))
                        .line_height(px(17.0 * prefs.ui_scale))
                        .text_color(palette.text_hsla())
                        .child(item.body.clone()),
                );
            }

            if let Some(sug) = &item.suggestion {
                card = card.child(
                    div()
                        .rounded(px(4.0))
                        .bg(hsla_hex_alpha(palette.review_ins, 0.14))
                        .px(px(6.0))
                        .py(px(4.0))
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(hsla_hex(palette.review_ins))
                        .child(format!("→ {sug}")),
                );
            }

            root = root.child(card);
        }
    }

    root.child(
        div()
            .mt(px(4.0))
            .font_family(MONO_FONT)
            .text_size(px(10.0))
            .text_color(hsla_hex(palette.tip))
            .child("Ctrl+Shift+[/] step · Ctrl+Shift+Return apply · E resolve"),
    )
}

pub fn lab_bar(
    palette: &ThemePalette,
    mode: &str,
    trim_percent: u32,
    suggestions: &[Suggestion],
    walk_index: Option<usize>,
) -> Div {
    let modes = [
        ("trim", format!("Trim {trim_percent}%")),
        ("typos", "Typos".to_string()),
        ("weak", "Weak".to_string()),
        ("long", "Long".to_string()),
        ("tone", "Tone".to_string()),
        ("filler", "Filler".to_string()),
    ];

    let mut chips = div().flex().items_center().gap(px(6.0));
    for (id, label) in modes {
        let active = mode == id;
        chips = chips.child(
            div()
                .rounded(px(4.0))
                .px(px(7.0))
                .py(px(3.0))
                .bg(if active {
                    hsla_hex_alpha(palette.lab, 0.25)
                } else {
                    hsla_hex(palette.panel)
                })
                .border_1()
                .border_color(if active {
                    hsla_hex(palette.lab)
                } else {
                    hsla_hex(palette.edge)
                })
                .font_family(MONO_FONT)
                .text_size(px(10.5))
                .text_color(if active {
                    palette.text_hsla()
                } else {
                    hsla_hex(palette.dim_text)
                })
                .child(label),
        );
    }

    let summary = match walk_index {
        Some(i) if !suggestions.is_empty() => {
            let reason = &suggestions[i.min(suggestions.len() - 1)].reason;
            format!("{}/{} · {reason}", i + 1, suggestions.len())
        }
        _ => format!(
            "{} {} · ⌘↩ Apply · ⌘⇧↩ Walk",
            suggestions.len(),
            if suggestions.len() == 1 {
                "mark"
            } else {
                "marks"
            }
        ),
    };

    div()
        .absolute()
        .left(relative(0.5))
        .ml(px(-270.0))
        .bottom(px(50.0))
        .w(px(540.0))
        .rounded(px(8.0))
        .bg(hsla_hex(palette.popover))
        .border_1()
        .border_color(hsla_hex(palette.popover_edge))
        .px(px(12.0))
        .py(px(8.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(chips)
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(10.5))
                .text_color(hsla_hex(palette.dim_text))
                .child(summary),
        )
}

pub fn command_palette(palette: &ThemePalette, prefs: &Prefs) -> Div {
    let mut card = modal_card(palette, 500.0, 96.0, "Commands", "Esc to close");
    for def in DEFAULT_COMMANDS.iter().take(14) {
        let keys = prefs.keybindings.keys_for(def.command).join(" / ");
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.0))
                        .text_color(palette.text_hsla())
                        .child(def.label),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.5))
                        .text_color(hsla_hex(palette.dim_text))
                        .child(keys),
                ),
        );
    }
    card
}

pub fn shortcuts_card(palette: &ThemePalette, prefs: &Prefs) -> Div {
    let mut card = modal_card(palette, 540.0, 96.0, "Shortcuts", "Esc to close");
    let featured = [
        "read",
        "alternatives",
        "ai-alternatives",
        "alternatives.next",
        "ghost",
        "stash",
        "overflow",
        "review",
        "lab",
        "palette",
        "view.fontLarger",
        "view.fontSmaller",
        "save",
        "settings",
    ];
    for id in featured {
        let Some(def) = crate::prefs::command_def(id) else {
            continue;
        };
        let keys = prefs.keybindings.keys_for(def.command).join(" · ");
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .py(px(2.5))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.5))
                        .text_color(palette.text_hsla())
                        .child(def.label),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(palette.accent_hsla())
                        .child(keys),
                ),
        );
    }
    card
}

pub fn settings_panel(palette: &ThemePalette, prefs: &Prefs) -> Div {
    let mut card = modal_card(palette, 560.0, 90.0, "Settings", "Esc to close");

    let mut themes_row = div().flex().flex_wrap().gap(px(6.0));
    for t in THEMES {
        let active = t.id == prefs.theme;
        themes_row = themes_row.child(
            div()
                .rounded(px(5.0))
                .px(px(8.0))
                .py(px(4.0))
                .bg(hsla_hex(t.bg))
                .border_1()
                .border_color(if active {
                    palette.accent_hsla()
                } else {
                    hsla_hex(palette.edge)
                })
                .font_family(MONO_FONT)
                .text_size(px(10.0))
                .text_color(hsla_hex(t.text))
                .child(t.name),
        );
    }

    let width_idx = WIDTHS
        .iter()
        .position(|w| (*w - prefs.width).abs() < 0.01)
        .unwrap_or(2);
    let width_label = WIDTH_LABELS[width_idx];

    card = card
        .child(section_label(palette, "Theme (12 bundled)"))
        .child(themes_row)
        .child(section_label(palette, "Typography & Layout"))
        .child(setting_row(
            palette,
            "Font",
            &format!("{} ({} curated)", prefs.font, FONTS.len()),
        ))
        .child(setting_row(
            palette,
            "Text Size",
            &format!("{} px (line {} px)", prefs.font_size, prefs.line_height()),
        ))
        .child(setting_row(palette, "Column Width", width_label))
        .child(setting_row(
            palette,
            "UI Scale",
            &format!("{:.2}x", prefs.ui_scale),
        ))
        .child(setting_row(
            palette,
            "Sidebar Width",
            &format!("{} px", prefs.sidebar_width),
        ))
        .child(setting_row(
            palette,
            "Vim Mode",
            if prefs.vim_mode { "On" } else { "Off" },
        ));
    card
}

fn section_label(palette: &ThemePalette, text: &str) -> Div {
    div()
        .font_family(MONO_FONT)
        .font_weight(FontWeight::BOLD)
        .text_size(px(10.5))
        .text_color(hsla_hex(palette.dim_text))
        .child(text.to_string())
}

fn setting_row(palette: &ThemePalette, key: &str, value: &str) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .py(px(3.0))
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .text_color(palette.text_hsla())
                .child(key.to_string()),
        )
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .text_color(palette.accent_hsla())
                .child(value.to_string()),
        )
}

pub fn source_overlay(palette: &ThemePalette, doc: &Editor) -> Div {
    let mut card = modal_card(palette, 640.0, 90.0, "Export Markdown", "Esc to close");
    let preview: String = doc
        .markdown()
        .lines()
        .take(24)
        .collect::<Vec<_>>()
        .join("\n");
    card = card.child(
        div()
            .rounded(px(6.0))
            .bg(hsla_hex(palette.bg))
            .border_1()
            .border_color(hsla_hex(palette.edge))
            .p(px(12.0))
            .font_family(MONO_FONT)
            .text_size(px(11.5))
            .line_height(px(18.0))
            .text_color(palette.text_hsla())
            .child(preview),
    );
    card
}

pub fn share_popover(palette: &ThemePalette) -> Div {
    div()
        .absolute()
        .left(px(74.0))
        .bottom(px(50.0))
        .w(px(180.0))
        .rounded(px(8.0))
        .bg(hsla_hex(palette.popover))
        .border_1()
        .border_color(hsla_hex(palette.popover_edge))
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(share_item(palette, "Post to Twitter"))
        .child(share_item(palette, "Post to Threads"))
        .child(share_item(palette, "Post to LinkedIn"))
        .child(share_item(palette, "Export to Obsidian"))
}

fn share_item(palette: &ThemePalette, label: &str) -> Div {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .font_family(MONO_FONT)
        .text_size(px(11.0))
        .text_color(palette.text_hsla())
        .child(label.to_string())
}
