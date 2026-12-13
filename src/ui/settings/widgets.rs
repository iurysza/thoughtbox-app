use gpui::{prelude::*, *};

use crate::prefs::{self, Theme, ThemeKind};

#[derive(Clone, Copy)]
pub(super) struct Look {
    pub ground: Hsla,
    pub sidebar: Hsla,
    pub card: Hsla,
    pub edge: Hsla,
    pub selected: Hsla,
    pub text: Hsla,
    pub note: Hsla,
    pub accent: Hsla,
}

impl Look {
    pub(super) fn new(theme: &Theme) -> Self {
        let mix = |amount| rgb(prefs::mix(theme.bg, theme.text, amount)).into();
        let dark = theme.kind == ThemeKind::Dark;
        Self {
            ground: mix(0.),
            sidebar: mix(0.035),
            card: mix(0.05),
            edge: mix(0.12),
            selected: mix(0.11),
            text: rgb(if dark { 0xf6f6f7 } else { 0x202021 }).into(),
            note: rgb(if dark { 0xd5d5d9 } else { 0x56545a }).into(),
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
    div()
        .id(id)
        .flex()
        .items_center()
        .w(px(54.))
        .h(px(24.))
        .p(px(2.))
        .rounded_full()
        .bg(if value {
            look.accent
        } else {
            look.note.opacity(0.16)
        })
        .when(value, |d| d.justify_end())
        .cursor_pointer()
        .child(div().w(px(32.)).h(px(20.)).rounded_full().bg(rgb(0xe4e4e6)))
        .on_click(action)
}
