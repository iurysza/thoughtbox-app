//! Right-click menu for the selected range or the word at the caret.

use gpui::{prelude::*, *};

use super::overlay::{Frame, backdrop_scrim, deep_shadow, on_click, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::menu;
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use crate::state::{ContextMenuState, MenuRow};

pub(crate) const COMMANDS: [&str; 4] = ["alternatives", "ai-alternatives", "ghost", "stash"];

pub(crate) fn rows(state: &ContextMenuState, prefs: &Prefs) -> Vec<MenuRow> {
    let suffix = match &state.target_label {
        Some(label) => format!(" for “{label}”"),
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

pub(crate) struct ContextMenu {
    pub frame: Frame,
    pub props: Option<ContextMenuProps>,
}

impl ContextMenu {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("ContextMenu", cx),
            props: None,
        }
    }
}

impl Render for ContextMenu {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = &self.props else {
            return div();
        };
        let ContextMenuProps {
            palette,
            prefs,
            state,
            selected,
            on_action,
        } = p;
        let scale = ui_scale(prefs);
        let width = px(376.0 * scale.max(1.0)).min(w.viewport_size().width - px(16.0));
        let row_height = px(31.0 * scale);
        let origin = menu::at_pointer(
            point(px(state.x), px(state.y)),
            size(width, row_height * 4.0 + px(15.0)),
            w.viewport_size(),
        );
        let hover_bg = palette.row_lit_hsla();
        let mut panel = div()
            .absolute()
            .left(origin.x)
            .top(origin.y)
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
            let row = div()
                .h(row_height)
                .px(px(10.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .font_family(MONO_FONT)
                .text_size(px(13.0 * scale))
                .when(item.enabled && index == *selected, |d| d.bg(hover_bg))
                .text_color(if item.enabled {
                    palette.text_hsla()
                } else {
                    hsla_hex_alpha(palette.text, 0.30)
                })
                .child(div().flex_1().min_w_0().overflow_hidden().child(item.label))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(palette.dim_text_hsla())
                        .whitespace_nowrap()
                        .child(item.keys),
                );
            panel = panel.child(if item.enabled {
                on_click(
                    row.hover(move |s| s.bg(hover_bg)),
                    PanelAction::RunCommand(command.into()),
                    on_action,
                )
            } else {
                row
            });
        }
        self.frame
            .wrap(backdrop_scrim(on_action).child(stop_clicks(panel)), w, cx)
    }
}
