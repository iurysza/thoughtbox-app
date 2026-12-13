//! Keyboard Shortcuts card entity (`web/src/features/cards.ts`, `web/styles/popovers.css #card`).
//!
//! Read-only reference card: rows are not clickable in the original, so they are not here.

use std::sync::Arc;

use gpui::{prelude::*, *};

use super::overlay::{Frame, backdrop_scrim, stop_clicks, ui_scale};
use super::palette::GROUP_ORDER;
use crate::chrome::{MONO_FONT, ThemePalette};
use crate::panels::{PanelAction, PanelCallback, command_group};
use crate::prefs::{DEFAULT_COMMANDS, Prefs};

/// The system sans the original uses for `--ui` (`-apple-system`).
pub(crate) const UI_FONT: &str = ".AppleSystemUIFont";

/// Commands marked `card: false` in `keys/defaults.ts`; `vim.toggle` is not in `DEFAULTS` at all.
const CARD_EXCLUDED: &[&str] = &[
    "text.tab",
    "text.tabBack",
    "review.next",
    "review.previous",
    "review.apply",
    "review.resolve",
    "review.copySkill",
    "post.threads",
    "post.linkedin",
    "share",
    "lab.apply",
    "lab.walk",
    "save-as",
    "undo",
    "redo",
    "new",
    "close",
    "settings",
    "minimize",
    "quit",
    "vim.toggle",
];

const NOTE: &str = "Point at underlined text and use arrow keys to cycle alternatives, or Delete to remove. In Vim Normal or Visual mode, use Tab and Shift+Tab.";

pub(crate) struct ShortcutsProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub on_action: PanelCallback,
}

pub(crate) struct Shortcuts {
    pub(crate) frame: Frame,
    pub(crate) scroll: ScrollHandle,
    pub(crate) props: Option<ShortcutsProps>,
}

impl Shortcuts {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("Shortcuts", cx),
            scroll: ScrollHandle::new(),
            props: None,
        }
    }
}

/// `(group, label, keys)` in rendered order (`keys.listed()` bucketed by `GLOBAL_GROUP_ORDER`),
/// using the single primary chord per command.
pub(crate) fn rows(prefs: &Prefs) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for group in GROUP_ORDER {
        for def in DEFAULT_COMMANDS {
            if CARD_EXCLUDED.contains(&def.command) || command_group(def.command) != *group {
                continue;
            }
            let Some(key) = prefs.keybindings.keys_for(def.command).into_iter().next() else {
                continue;
            };
            out.push(((*group).to_string(), def.label.to_string(), key));
        }
    }
    out
}

impl Render for Shortcuts {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = &self.props else { return div() };
        let pal = &p.palette;
        let scale = ui_scale(&p.prefs);
        let viewport = w.viewport_size();
        let width = (500.0 * scale.max(1.0))
            .min(f32::from(viewport.width) - 48.0)
            .max(0.0);
        let max_h = (f32::from(viewport.height) - 88.0).max(0.0);

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(18.0))
            .pt(px(13.0))
            .pb(px(16.0));
        let all = rows(&p.prefs);
        for group in GROUP_ORDER {
            let items: Vec<_> = all.iter().filter(|(g, _, _)| g == group).collect();
            if items.is_empty() {
                continue;
            }
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(px(10.0))
                .bg(pal.card_surface_hsla())
                .border_1()
                .border_color(pal.card_divider_hsla())
                .overflow_hidden();
            for (i, (_, label, keys)) in items.into_iter().enumerate() {
                list = list.child(shortcut_row(pal, label, keys, scale, i > 0));
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.5))
                    .child(
                        div()
                            .pl(px(4.0))
                            .font_family(UI_FONT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(10.5 * scale))
                            .line_height(px(13.0 * scale))
                            .text_color(pal.dim_text_hsla())
                            .child(group.to_uppercase()),
                    )
                    .child(list),
            );
        }
        body = body.child(
            div()
                .px(px(2.0))
                .font_family(UI_FONT)
                .text_size(px(11.5 * scale))
                .line_height(px(11.5 * scale * 1.45))
                .text_color(pal.dim_text_hsla())
                .child(NOTE),
        );

        card_shell(
            CardShell {
                frame: &self.frame,
                scroll: &self.scroll,
                ids: ["shortcuts-card", "shortcuts-close", "shortcuts-scroll"],
                title: "Keyboard Shortcuts",
                width,
                max_h,
                scale,
                palette: pal,
                on_action: &p.on_action,
            },
            body,
            w,
            cx,
        )
    }
}

/// Everything the shared `#card` shell needs besides its body.
pub(crate) struct CardShell<'a> {
    pub frame: &'a Frame,
    pub scroll: &'a ScrollHandle,
    /// Element ids: `[card, close, scroll]`.
    pub ids: [&'static str; 3],
    pub title: &'static str,
    pub width: f32,
    pub max_h: f32,
    pub scale: f32,
    pub palette: &'a ThemePalette,
    pub on_action: &'a PanelCallback,
}

/// `#card`: scrim, centred card, `.card-head` (title + `Esc` keycap), scrolling body,
/// scale-in entrance and the overlay focus trap. Shared by Keyboard Shortcuts and The Lab guide.
pub(crate) fn card_shell(s: CardShell<'_>, body: Div, w: &mut Window, cx: &mut App) -> Div {
    let pal = s.palette;
    let scale = s.scale;
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(18.0))
        .pt(px(13.0))
        .pb(px(11.0))
        .border_b_1()
        .border_color(pal.card_divider_hsla())
        .child(
            div()
                .font_family(UI_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.0 * scale))
                .line_height(px(15.0 * scale * 1.3))
                .text_color(pal.text_hsla())
                .child(s.title),
        )
        .child(close_button(pal, scale, s.ids[1], s.on_action));

    // Entrance: `scale(0.96)` -> 1 (`popovers.css #card`), zeroed under reduced motion.
    let grow = s.frame.scale(0.96, cx);
    let rise = s.frame.offset(4.0, cx);
    let card = div()
        .relative()
        .mt(px(rise))
        .w(px(s.width * grow))
        .max_h(px(s.max_h))
        .rounded(px(14.0))
        .bg(pal.popover_hsla())
        .border_1()
        .border_color(pal.popover_edge_hsla())
        .shadow(card_shadow(pal))
        .overflow_hidden()
        .text_color(pal.text_hsla())
        .child(
            div()
                .id(s.ids[0])
                .max_h(px((s.max_h - 2.0).max(0.0)))
                .overflow_y_scroll()
                .track_scroll(s.scroll)
                .child(head)
                .child(body),
        )
        .child(crate::design::scroll::bar(s.ids[2], s.scroll, 14.0));

    let layer = backdrop_scrim(s.on_action)
        .flex()
        .items_center()
        .justify_center()
        .child(stop_clicks(card));
    s.frame.wrap(layer, w, cx)
}

fn shortcut_row(pal: &ThemePalette, label: &str, keys: &str, scale: f32, divided: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .min_h(px(23.0 * scale))
        .px(px(12.0))
        .py(px(1.0))
        .when(divided, |d| {
            d.border_t_1().border_color(pal.card_divider_hsla())
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(UI_FONT)
                .text_size(px(13.0 * scale))
                .line_height(px(13.0 * scale * 1.3))
                .text_color(pal.text_hsla())
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_none()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(pal.keycap_edge_hsla())
                .bg(pal.keycap_bg_hsla())
                .font_family(MONO_FONT)
                .text_size(px(11.5 * scale))
                .line_height(px(11.5 * scale * 1.35))
                .text_color(pal.dim_text_hsla())
                .whitespace_nowrap()
                .child(keys.to_string()),
        )
}

/// `#card .card-close .kbd`: `Esc` keycap that lights on hover and closes the card.
fn close_button(
    pal: &ThemePalette,
    scale: f32,
    id: &'static str,
    cb: &PanelCallback,
) -> Stateful<Div> {
    let (hover_bg, hover_text) = (pal.row_lit_hsla(), pal.text_hsla());
    let cb = Arc::clone(cb);
    div()
        .id(id)
        .flex_none()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(pal.keycap_edge_hsla())
        .bg(pal.keycap_bg_hsla())
        .font_family(MONO_FONT)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.0 * scale))
        .line_height(px(11.0 * scale * 1.4))
        .text_color(pal.dim_text_hsla())
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .child("Esc")
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb(PanelAction::CloseOverlays, window, cx);
        })
}

/// `#card { box-shadow: 0 20px 56px var(--shadow-deep) }`.
fn card_shadow(pal: &ThemePalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: pal.shadow_deep_hsla(),
        offset: point(px(0.0), px(20.0)),
        blur_radius: px(56.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    #[test]
    fn writing_starts_at_ghost_without_tab_or_undo_and_uses_single_chords() {
        let rows = rows(&Prefs::default());
        let writing: Vec<_> = rows.iter().filter(|(g, _, _)| g == "Writing").collect();
        assert_eq!(writing[0].1, "Ghost or Revive");
        assert!(
            writing
                .iter()
                .all(|(_, l, _)| !matches!(l.as_str(), "Insert Tab" | "Undo" | "Redo"))
        );
        assert!(rows.iter().all(|(_, _, k)| !k.contains(' ')));
        let bold = rows
            .iter()
            .find(|(_, l, _)| l == "Bold")
            .map(|(_, _, k)| k.as_str());
        assert_eq!(bold, Some("Ctrl+B"));
        let groups: Vec<&str> = rows.iter().map(|(g, _, _)| g.as_str()).collect();
        let mut order = groups.clone();
        order.dedup();
        assert_eq!(
            order,
            [
                "Writing",
                "Alternatives",
                "Review",
                "Overflow & Lab",
                "View",
                "File"
            ]
        );
    }
}
