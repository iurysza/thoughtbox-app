//! Right-click menu for the selected range or the word at the caret.

use std::cell::Cell;
#[cfg(feature = "test-support")]
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{prelude::*, *};

use super::overlay::{Frame, deep_shadow, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::{keycap, menu};
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use crate::state::{ContextMenuState, MenuRow};

pub(crate) const COMMANDS: [&str; 4] = ["alternatives", "ai-alternatives", "ghost", "stash"];

/// Maximum characters shown inside the curly quotes of `"Alternatives for “…”"`.
/// Collapses whitespace and truncates long variant groups (e.g. a multi-word heading or
/// paragraph) with an ellipsis before the closing quote so every row fits strictly on one
/// line inside the 376 px menu alongside its compact shortcut badge.
pub(crate) const MAX_TARGET_LABEL_CHARS: usize = 15;

pub(crate) fn truncate_target(raw: &str, max_chars: usize) -> String {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = normalized.chars().take(keep).collect();
    format!("{}…", prefix.trim_end())
}

pub(crate) fn rows(state: &ContextMenuState, prefs: &Prefs) -> Vec<MenuRow> {
    let suffix = match &state.target_label {
        Some(label) => {
            let shown = truncate_target(label, MAX_TARGET_LABEL_CHARS);
            format!(" for “{shown}”")
        }
        None if state.has_target => " for selection".into(),
        None => String::new(),
    };
    [
        (format!("Alternatives{suffix}"), state.has_target),
        (format!("AI Alternatives{suffix}"), state.has_target),
        (
            if state.is_ghosted { "Revive" } else { "Ghost" }.into(),
            state.can_ghost,
        ),
        ("Stash in Overflow".into(), state.can_stash),
    ]
    .into_iter()
    .zip(COMMANDS)
    .map(|((label, enabled), command)| MenuRow {
        label,
        enabled,
        keys: prefs
            .keybindings
            .keys_for(command)
            .into_iter()
            .next()
            .map(|k| keycap::format_chord(&k))
            .unwrap_or_default(),
    })
    .collect()
}

pub(crate) struct ContextMenuProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub state: ContextMenuState,
    pub selected: usize,
    pub on_action: PanelCallback,
}

#[cfg(feature = "test-support")]
pub(crate) type ControlBounds = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub(crate) struct ContextMenu {
    pub frame: Frame,
    pub props: Option<ContextMenuProps>,
    pointer: Rc<Cell<Option<Point<Pixels>>>>,
    last_anchor: Option<(f32, f32)>,
    #[cfg(feature = "test-support")]
    pub controls: ControlBounds,
}

impl ContextMenu {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("ContextMenu", cx),
            props: None,
            pointer: Rc::default(),
            last_anchor: None,
            #[cfg(feature = "test-support")]
            controls: Rc::default(),
        }
    }
}

#[cfg(feature = "test-support")]
fn measure_row(controls: ControlBounds, id: String) -> impl IntoElement {
    canvas(
        move |bounds, _, _| controls.borrow_mut().push((id.clone(), bounds)),
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

impl Render for ContextMenu {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "test-support")]
        self.controls.borrow_mut().clear();
        let Some(p) = &self.props else {
            self.pointer.set(None);
            self.last_anchor = None;
            return div();
        };
        let anchor = (p.state.x, p.state.y);
        if self.last_anchor != Some(anchor) {
            self.pointer.set(None);
            self.last_anchor = Some(anchor);
        }
        let ContextMenuProps {
            palette,
            prefs,
            state,
            selected,
            on_action,
        } = p;
        let current_selected = *selected;
        let scale = ui_scale(prefs);
        let full_w =
            px(376.0 * scale.max(1.0)).min((w.viewport_size().width - px(16.0)).max(px(0.0)));
        let row_height = px(31.0 * scale);
        let full_h = row_height * 4.0 + px(15.0);
        let origin = menu::at_pointer(
            point(px(state.x), px(state.y)),
            size(full_w, full_h),
            w.viewport_size(),
        );
        // Subtle pop-in (`popovers.css #menu`: `scale(0.96)` from pointer corner),
        // automatically zeroed when reduced motion is enabled.
        let grow = self.frame.scale(0.96, cx);
        let width = full_w * grow;
        let flip_x = f32::from(origin.x) < state.x - 1.0;
        let flip_y = f32::from(origin.y) < state.y - 1.0;
        let left = if flip_x {
            origin.x + (full_w - width)
        } else {
            origin.x
        };
        let top = origin.y + px(self.frame.offset(if flip_y { 4.0 } else { -4.0 }, cx));

        let hover_bg = palette.row_lit_hsla();
        let off_text = hsla_hex_alpha(palette.text, 0.30);
        let off_keys = hsla_hex_alpha(palette.text, 0.18);
        let mut panel = div()
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .p(px(5.0))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .flex()
            .flex_col()
            .gap(px(1.0));
        for (index, (item, command)) in rows(state, prefs).into_iter().zip(COMMANDS).enumerate() {
            let is_current = item.enabled && index == current_selected;
            let row = div()
                .id(("context-menu-row", index))
                .relative()
                .h(row_height)
                .px(px(10.0))
                .rounded(px(8.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .font_family(MONO_FONT)
                .text_size(px(13.0 * scale))
                .line_height(row_height)
                .whitespace_nowrap()
                .when(is_current, |d| d.bg(hover_bg))
                .text_color(if item.enabled {
                    palette.text_hsla()
                } else {
                    off_text
                })
                .child(div().flex_1().min_w_0().truncate().child(item.label))
                .when(!item.keys.is_empty(), |d| {
                    d.child(keycap::inline(
                        &item.keys,
                        if item.enabled {
                            palette.dim_text_hsla()
                        } else {
                            off_keys
                        },
                        12.0 * scale,
                    ))
                });
            #[cfg(feature = "test-support")]
            let row = row.child(measure_row(
                self.controls.clone(),
                format!("context.{command}"),
            ));
            panel = panel.child(if item.enabled {
                let hover_cb = Arc::clone(on_action);
                let move_cb = Arc::clone(on_action);
                let click_cb = Arc::clone(on_action);
                let pointer = self.pointer.clone();
                row.cursor_pointer()
                    .on_hover(move |&hovered, window, cx| {
                        if hovered && index != current_selected {
                            hover_cb(PanelAction::HoverContextMenuRow(index), window, cx);
                        }
                    })
                    .on_mouse_move(move |ev, window, cx| {
                        if pointer.replace(Some(ev.position)) == Some(ev.position)
                            || index == current_selected
                        {
                            return;
                        }
                        move_cb(PanelAction::HoverContextMenuRow(index), window, cx);
                    })
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        click_cb(PanelAction::RunCommand(command.into()), window, cx);
                    })
            } else {
                row.cursor_default()
            });
        }
        // Match `web/src/features/contextmenu.ts:146-152`: left-clicking outside closes
        // the menu, while right-clicking outside passes straight through to the editor
        // so a second right-click immediately re-opens at the new word without being
        // swallowed by a full-window scrim.
        let close_out = on_action.clone();
        let close_scroll = on_action.clone();
        let panel = stop_clicks(panel).on_mouse_down_out(move |event, window, cx| {
            let is_secondary = event.button == MouseButton::Right
                || (event.button == MouseButton::Left
                    && event.modifiers.control
                    && !event.modifiers.platform);
            if !is_secondary {
                close_out(PanelAction::CloseOverlays, window, cx);
            }
        });
        self.frame.wrap_passive(
            div()
                .absolute()
                .inset_0()
                .on_scroll(move |_, window, cx| {
                    close_scroll(PanelAction::CloseOverlays, window, cx);
                })
                .child(panel),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn truncate_target_collapses_whitespace_and_adds_ellipsis() {
        assert_eq!(
            truncate_target("sunlight", MAX_TARGET_LABEL_CHARS),
            "sunlight"
        );
        let long = truncate_target("Say it more than one way", MAX_TARGET_LABEL_CHARS);
        assert!(long.ends_with('…'));
        assert!(long.chars().count() <= MAX_TARGET_LABEL_CHARS);
        assert_eq!(long, "Say it more th…");

        let multiline = truncate_target("First line\n\tsecond   line here", MAX_TARGET_LABEL_CHARS);
        assert!(!multiline.contains('\n'));
        assert!(!multiline.contains('\t'));
        assert!(multiline.ends_with('…'));
        assert!(multiline.chars().count() <= MAX_TARGET_LABEL_CHARS);
    }

    #[test]
    fn rows_use_compact_shortcut_glyphs_and_truncated_long_targets() {
        let state = ContextMenuState {
            x: 100.0,
            y: 100.0,
            target_label: Some("Say it more than one way".into()),
            has_target: true,
            is_ghosted: false,
            can_ghost: true,
            can_stash: true,
        };
        let items = rows(&state, &Prefs::default());
        assert_eq!(items[0].label, "Alternatives for “Say it more th…”");
        assert_eq!(items[1].label, "AI Alternatives for “Say it more th…”");
        assert_eq!(items[2].keys, "⌃/");
        assert!(!items[0].keys.contains('+'));
        assert!(!items[1].keys.contains('+'));
    }
}
