use gpui::{prelude::*, *};

use crate::prefs::{self, Theme, ThemeKind};

#[derive(Clone, Copy)]
pub(super) struct Look {
    pub dark: bool,
    pub ground: Hsla,
    pub sidebar: Hsla,
    pub card: Hsla,
    pub edge: Hsla,
    pub selected: Hsla,
    pub control_well: Hsla,
    pub pill_bg: Hsla,
    pub pill_edge: Hsla,
    pub knob: Hsla,
    pub knob_edge: Hsla,
    pub text: Hsla,
    pub note: Hsla,
    pub accent: Hsla,
}

impl Look {
    pub(super) fn new(theme: &Theme) -> Self {
        let mix = |amount| rgb(prefs::mix(theme.bg, theme.text, amount)).into();
        let dark = theme.kind == ThemeKind::Dark;
        Self {
            dark,
            ground: mix(0.),
            sidebar: mix(0.035),
            card: mix(0.05),
            edge: mix(0.12),
            selected: mix(0.11),
            control_well: if dark {
                rgba(0x0000004d).into()
            } else {
                mix(0.09)
            },
            pill_bg: if dark {
                mix(0.24)
            } else {
                rgb(0xffffff).into()
            },
            pill_edge: if dark { mix(0.36) } else { mix(0.22) },
            knob: if dark {
                rgb(0xf4f4f6).into()
            } else {
                rgb(0xffffff).into()
            },
            knob_edge: if dark {
                rgba(0x00000048).into()
            } else {
                rgba(0x00000028).into()
            },
            text: rgb(if dark { 0xf6f6f7 } else { 0x202021 }).into(),
            note: rgb(if dark { 0xc2c2c9 } else { 0x56545a }).into(),
            accent: rgb(theme.accent).into(),
        }
    }
}

pub(super) fn card(look: Look, title: &str, rows: Vec<Div>) -> Div {
    let mut body = div()
        .flex()
        .flex_col()
        .w_full()
        .relative()
        .rounded(px(11.))
        .bg(look.card)
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(11.))
                .border_1()
                .border_color(look.edge),
        );
    for (index, row) in rows.into_iter().enumerate() {
        if index != 0 {
            body = body.child(div().mx(px(14.)).h(px(1.)).bg(look.edge));
        }
        body = body.child(row);
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w_full()
        .child(
            div()
                .pl(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(16.))
                .child(title.to_owned()),
        )
        .child(body)
}

pub(super) fn row(
    look: Look,
    title: &str,
    note: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    let note = note.into();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(14.))
        .py(px(11.))
        .child(
            div()
                .flex()
                .items_center()
                .min_h(px(22.))
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(title.to_owned())
                        .when(!note.is_empty(), |d| {
                            d.child(
                                div()
                                    .line_height(px(14.))
                                    .text_size(px(11.))
                                    .text_color(look.note)
                                    .child(note),
                            )
                        }),
                )
                .child(div().flex_none().child(control)),
        )
}

pub(super) fn button(
    look: Look,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px(px(9.))
        .rounded(px(5.))
        .bg(look.selected)
        .text_color(look.text)
        .border_1()
        .border_color(look.edge)
        .hover(move |d| d.border_color(look.accent))
        .cursor_pointer()
        .child(text.into())
        .on_click(action)
}

pub(super) fn toggle(
    look: Look,
    id: impl Into<ElementId>,
    value: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    // Crisp native macOS NSSwitch proportions (36 x 20 pt track, 16 x 16 pt circular thumb,
    // matching the 16 pt slider knob diameter).
    let track_bg = if value {
        look.accent
    } else if look.dark {
        look.note.opacity(0.24)
    } else {
        look.note.opacity(0.22)
    };
    let track_edge = if value { look.accent } else { look.edge };
    let thumb_shadow = vec![BoxShadow {
        color: rgba(if look.dark { 0x00000055 } else { 0x00000028 }).into(),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.5),
        spread_radius: px(0.),
        inset: false,
    }];
    div()
        .id(id)
        .flex()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(1.))
        .rounded_full()
        .border_1()
        .border_color(track_edge)
        .bg(track_bg)
        .when(value, |d| d.justify_end())
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(look.knob)
                .border_1()
                .border_color(look.knob_edge)
                .shadow(thumb_shadow),
        )
        .on_click(action)
}

pub(super) fn segmented<V: 'static>(
    look: Look,
    id: &'static str,
    labels: &[&str],
    selected: usize,
    on: impl Fn(&mut V, usize, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let pill_shadow = vec![BoxShadow {
        color: rgba(if look.dark { 0x00000060 } else { 0x0000001e }).into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.5),
        spread_radius: px(0.0),
        inset: false,
    }];
    let mut control = div()
        .id(id)
        .flex()
        .items_center()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(if look.dark { look.edge } else { look.pill_edge })
        .bg(look.control_well);
    for (i, label) in labels.iter().enumerate() {
        let on = on.clone();
        let chosen = i == selected;
        let hover_bg = look.selected.opacity(0.55);
        control = control.child(
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .px(px(10.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .border_1()
                .border_color(if chosen {
                    look.pill_edge
                } else {
                    transparent_black()
                })
                .text_size(px(12.5))
                .line_height(px(15.0))
                .whitespace_nowrap()
                .text_color(if chosen { look.text } else { look.note })
                .cursor_pointer()
                .when(chosen, |d| {
                    d.bg(look.pill_bg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(pill_shadow.clone())
                })
                .when(!chosen, |d| {
                    d.hover(move |s| s.text_color(look.text).bg(hover_bg))
                })
                .child(SharedString::from(label.to_string()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !chosen {
                        on(this, i, cx);
                    }
                })),
        );
    }
    control
}
