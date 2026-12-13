//! Inline link editor anchored to the shaped text, not the mouse or caret.

use gpui::{prelude::*, *};

use super::overlay::{Frame, backdrop_scrim, deep_shadow, on_click, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::keycap;
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use crate::state::LinkPopoverState;
use crate::text_field::TextField;

actions!(link_popover, [RemoveLink]);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "cmd-backspace",
        RemoveLink,
        Some("Link > TextField"),
    )]);
}

#[cfg(feature = "test-support")]
use std::{cell::RefCell, rc::Rc};

#[cfg(feature = "test-support")]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkPopoverGeometry {
    pub popover: Bounds<Pixels>,
    pub input: Bounds<Pixels>,
    pub save_btn: Bounds<Pixels>,
    pub anchor: Bounds<Pixels>,
}

pub(crate) struct LinkProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub state: LinkPopoverState,
    pub anchor: Bounds<Pixels>,
    pub field: Entity<TextField>,
    pub on_action: PanelCallback,
}

#[cfg(feature = "test-support")]
pub(crate) type ControlBounds = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub(crate) struct Link {
    pub frame: Frame,
    pub props: Option<LinkProps>,
    #[cfg(feature = "test-support")]
    pub geometry: Rc<RefCell<LinkPopoverGeometry>>,
    #[cfg(feature = "test-support")]
    pub controls: ControlBounds,
}

impl Link {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("Link", cx),
            props: None,
            #[cfg(feature = "test-support")]
            geometry: Rc::default(),
            #[cfg(feature = "test-support")]
            controls: Rc::default(),
        }
    }
}

impl Render for Link {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = &self.props else {
            return div();
        };
        let LinkProps {
            palette,
            prefs,
            state,
            anchor,
            field,
            on_action,
        } = p;
        let scale = ui_scale(prefs);
        let viewport = w.viewport_size();
        let gutter = px(12.0);
        let gap = px(8.0);
        let width = px(412.0 * scale.max(1.0)).min((viewport.width - gutter * 2.0).max(px(0.0)));
        let height = px(if state.error.is_some() { 60.0 } else { 44.0 } * scale);
        let x = (anchor.left() + (anchor.size.width - width) / 2.0)
            .clamp(gutter, (viewport.width - width - gutter).max(gutter));
        let below = anchor.bottom() + gap;
        let placed_above = below + height > viewport.height - gutter;
        let y = if !placed_above {
            below
        } else {
            (anchor.top() - gap - height).max(gutter)
        };
        let input = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(30.0 * scale))
            .px(px(8.0))
            .rounded(px(7.0))
            .bg(hsla_hex_alpha(palette.text, 0.055))
            .border_1()
            .border_color(if state.error.is_some() {
                palette.lab_hsla()
            } else {
                hsla_hex_alpha(palette.accent, 0.65)
            })
            .flex()
            .items_center()
            .overflow_hidden()
            .child(field.clone());
        let button = |label: &'static str,
                      chord: &'static str,
                      color: Hsla,
                      bg: Hsla,
                      hover: Hsla,
                      key_style: keycap::PillStyle| {
            div()
                .relative()
                .flex_shrink_0()
                .h(px(30.0 * scale))
                .pl(px(10.0))
                .pr(px(6.0))
                .rounded(px(7.0))
                .bg(bg)
                .hover(move |d| d.bg(hover))
                .flex()
                .items_center()
                .gap(px(6.0))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.0 * scale))
                .text_color(color)
                .child(label)
                .child(keycap::pill_styled(chord, key_style))
        };
        let save_key_style = keycap::PillStyle::embedded(
            hsla_hex_alpha(palette.text, 0.86),
            hsla_hex_alpha(palette.text, 0.08),
            hsla_hex_alpha(palette.text, 0.16),
            scale,
        );
        let save = on_click(
            button(
                if state.has_existing_link {
                    "Save"
                } else {
                    "Add"
                },
                "Cmd+Return",
                palette.text_hsla(),
                hsla_hex_alpha(palette.accent, 0.22),
                hsla_hex_alpha(palette.accent, 0.34),
                save_key_style,
            ),
            PanelAction::SetLink(state.url.clone()),
            on_action,
        );
        #[cfg(feature = "test-support")]
        let (input, save) = {
            self.geometry.borrow_mut().anchor = *anchor;
            self.controls.borrow_mut().clear();
            (
                input.child(measure(self.geometry.clone(), |g| &mut g.input)),
                save.child(measure(self.geometry.clone(), |g| &mut g.save_btn))
                    .child(measure_control(self.controls.clone(), "link.save")),
            )
        };
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(input)
            .child(save);
        if state.has_existing_link {
            let remove_key_style = keycap::PillStyle::embedded(
                palette.lab_hsla(),
                hsla_hex_alpha(palette.lab, 0.14),
                hsla_hex_alpha(palette.lab, 0.28),
                scale,
            );
            let remove = on_click(
                button(
                    "Remove",
                    "Cmd+Backspace",
                    palette.lab_hsla(),
                    hsla_hex_alpha(palette.lab, 0.14),
                    hsla_hex_alpha(palette.lab, 0.26),
                    remove_key_style,
                ),
                PanelAction::RemoveLink,
                on_action,
            );
            #[cfg(feature = "test-support")]
            let remove = remove.child(measure_control(self.controls.clone(), "link.remove"));
            row = row.child(remove);
        }
        // Entrance/exit: `translateY(-4px)` when below anchor, `+4px` when above
        // (`popovers.css #linkpop` / `[data-side="top"]`), zeroed under reduced motion.
        let slide = self.frame.offset(if placed_above { 4.0 } else { -4.0 }, cx);
        let mut pop = div()
            .absolute()
            .left(x)
            .top(y + px(slide))
            .w(width)
            .p(px(6.0))
            .rounded(px(11.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(deep_shadow(palette))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(row);
        #[cfg(feature = "test-support")]
        {
            pop = pop.child(measure(self.geometry.clone(), |g| &mut g.popover));
        }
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
        let layer = if self.frame.exiting {
            div().absolute().inset_0().child(pop)
        } else {
            backdrop_scrim(on_action).child(stop_clicks(pop))
        };
        let close = on_action.clone();
        let has_existing = state.has_existing_link && !self.frame.exiting;
        self.frame
            .wrap(layer, w, cx)
            .on_action(move |_: &RemoveLink, w, cx| {
                if has_existing {
                    close(PanelAction::RemoveLink, w, cx);
                }
            })
    }
}

#[cfg(feature = "test-support")]
fn measure(
    geometry: Rc<RefCell<LinkPopoverGeometry>>,
    field: fn(&mut LinkPopoverGeometry) -> &mut Bounds<Pixels>,
) -> impl IntoElement {
    canvas(
        move |bounds, _, _| *field(&mut geometry.borrow_mut()) = bounds,
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

#[cfg(feature = "test-support")]
fn measure_control(controls: ControlBounds, id: &'static str) -> impl IntoElement {
    canvas(
        move |bounds, _, _| controls.borrow_mut().push((id.into(), bounds)),
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}
