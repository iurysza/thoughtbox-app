//! Cohesive, reusable Settings UI component kit shared by every Settings page.
//!
//! All interactive controls share one canonical metric scale (`CONTROL_HEIGHT = 28px`,
//! `RADIUS_CONTROL = 6px`, `RADIUS_INNER = 4.5px`, `RADIUS_POPOVER = 8px`, `RADIUS_CARD = 10px`),
//! consistent `FontWeight::MEDIUM` control typography, crisp vector icons, and disciplined
//! hover/focus styling with zero stuck mouse-click focus outlines.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{prelude::*, *};

use crate::prefs::{self, Theme, ThemeKind};

/// Canonical height for interactive controls: triggers, segmented wells, buttons, text inputs.
pub(super) const CONTROL_HEIGHT: f32 = 28.0;
/// Canonical width for right-aligned form fields, dropdowns, and sliders.
pub(super) const FIELD_WIDTH: f32 = 230.0;
/// Inner corner radius for segmented active pills and floating menu rows.
pub(super) const RADIUS_INNER: f32 = 4.5;
/// Outer corner radius for controls (triggers, buttons, inputs, segmented wells, nav items).
pub(super) const RADIUS_CONTROL: f32 = 6.0;
/// Outer corner radius for floating dropdown popovers and theme tiles.
pub(super) const RADIUS_POPOVER: f32 = 8.0;
/// Outer corner radius for Settings section cards and modal panels.
pub(super) const RADIUS_CARD: f32 = 10.0;
/// Diameter of the slider thumb knob (matches the 16px toggle thumb).
pub(super) const SLIDER_KNOB: f32 = 16.0;

#[derive(Clone, Copy)]
pub(super) struct Look {
    pub dark: bool,
    pub ground: Hsla,
    pub sidebar: Hsla,
    pub card: Hsla,
    pub edge: Hsla,
    pub divider: Hsla,
    pub selected: Hsla,
    pub hover_surface: Hsla,
    pub control_bg: Hsla,
    pub control_hover_bg: Hsla,
    pub control_active_bg: Hsla,
    pub control_edge: Hsla,
    pub control_hover_edge: Hsla,
    pub control_well: Hsla,
    pub input_bg: Hsla,
    pub pill_bg: Hsla,
    pub pill_edge: Hsla,
    pub popover_bg: Hsla,
    pub popover_edge: Hsla,
    pub menu_hover_bg: Hsla,
    pub knob: Hsla,
    pub knob_edge: Hsla,
    pub text: Hsla,
    pub note: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub danger_edge: Hsla,
    pub success: Hsla,
    pub success_bg: Hsla,
    pub success_edge: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub warning_edge: Hsla,
}

impl Look {
    pub(super) fn new(theme: &Theme) -> Self {
        let mix = |amount| rgb(prefs::mix(theme.bg, theme.text, amount)).into();
        let dark = theme.kind == ThemeKind::Dark;
        let accent: Hsla = rgb(theme.accent).into();
        let accent_r = ((theme.accent >> 16) & 0xff) as f32 / 255.0;
        let accent_g = ((theme.accent >> 8) & 0xff) as f32 / 255.0;
        let accent_b = (theme.accent & 0xff) as f32 / 255.0;
        let accent_luma = 0.2126 * accent_r + 0.7152 * accent_g + 0.0722 * accent_b;
        let accent_fg = rgb(if accent_luma > 0.56 {
            0x18181b
        } else {
            0xffffff
        })
        .into();
        let danger: Hsla = rgb(if dark { 0xf87171 } else { 0xc82333 }).into();
        let success: Hsla = rgb(if dark { 0x4ade80 } else { 0x15803d }).into();
        let warning: Hsla = rgb(if dark { 0xfbbf24 } else { 0xb45309 }).into();
        Self {
            dark,
            ground: mix(0.0),
            sidebar: mix(0.035),
            card: mix(0.05),
            edge: if dark { mix(0.115) } else { mix(0.12) },
            divider: if dark { mix(0.09) } else { mix(0.10) },
            selected: if dark { mix(0.12) } else { mix(0.095) },
            hover_surface: if dark { mix(0.08) } else { mix(0.06) },
            control_bg: if dark {
                mix(0.105)
            } else {
                rgb(0xffffff).into()
            },
            control_hover_bg: if dark { mix(0.145) } else { mix(0.035) },
            control_active_bg: if dark { mix(0.165) } else { mix(0.06) },
            control_edge: if dark { mix(0.175) } else { mix(0.17) },
            control_hover_edge: if dark { mix(0.28) } else { mix(0.29) },
            control_well: if dark {
                rgba(0x00000048).into()
            } else {
                mix(0.075)
            },
            input_bg: if dark {
                rgba(0x00000038).into()
            } else {
                rgb(0xffffff).into()
            },
            pill_bg: if dark {
                mix(0.22)
            } else {
                rgb(0xffffff).into()
            },
            pill_edge: if dark { mix(0.32) } else { mix(0.16) },
            popover_bg: if dark {
                mix(0.095)
            } else {
                rgb(0xffffff).into()
            },
            popover_edge: if dark { mix(0.20) } else { mix(0.18) },
            menu_hover_bg: if dark { mix(0.17) } else { mix(0.09) },
            knob: if dark {
                rgb(0xf4f4f6).into()
            } else {
                rgb(0xffffff).into()
            },
            knob_edge: if dark {
                rgba(0x00000048).into()
            } else {
                rgba(0x00000024).into()
            },
            text: rgb(if dark { 0xf5f5f7 } else { 0x1e1e20 }).into(),
            note: rgb(if dark { 0xa8a8b2 } else { 0x5c5a62 }).into(),
            accent,
            accent_fg,
            danger,
            danger_bg: danger.opacity(if dark { 0.14 } else { 0.08 }),
            danger_edge: danger.opacity(if dark { 0.36 } else { 0.32 }),
            success,
            success_bg: success.opacity(if dark { 0.14 } else { 0.09 }),
            success_edge: success.opacity(if dark { 0.36 } else { 0.30 }),
            warning,
            warning_bg: warning.opacity(if dark { 0.14 } else { 0.10 }),
            warning_edge: warning.opacity(if dark { 0.38 } else { 0.32 }),
        }
    }
}

fn knob_shadow(look: Look) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(if look.dark { 0x00000055 } else { 0x00000026 }).into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.5),
        spread_radius: px(0.0),
        inset: false,
    }]
}

fn control_shadow(look: Look) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(if look.dark { 0x00000038 } else { 0x00000014 }).into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(1.5),
        spread_radius: px(0.0),
        inset: false,
    }]
}

fn pill_shadow(look: Look) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(if look.dark { 0x00000058 } else { 0x0000001c }).into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

fn popover_shadow(look: Look) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: rgba(if look.dark { 0x00000072 } else { 0x00000024 }).into(),
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(20.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(if look.dark { 0x00000038 } else { 0x00000010 }).into(),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(5.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

// ---------------------------------------------------------------------------
// Crisp vector icons (chevron & checkmark)
// ---------------------------------------------------------------------------

fn round_stroke(width: f32) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

/// Vertically-centered vector down chevron for dropdown triggers and combo buttons.
pub(super) fn chevron_down_icon(color: Hsla) -> Div {
    div().size(px(14.0)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x, y| bounds.origin + point(px(x), px(y));
                let mut pb = round_stroke(1.5);
                pb.move_to(pt(3.5, 5.25));
                pb.line_to(pt(7.0, 8.75));
                pb.line_to(pt(10.5, 5.25));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw chevron icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Vertically-centered vector right chevron for collapsed disclosure rows.
pub(super) fn chevron_right_icon(color: Hsla) -> Div {
    div().size(px(14.0)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x, y| bounds.origin + point(px(x), px(y));
                let mut pb = round_stroke(1.5);
                pb.move_to(pt(5.25, 3.5));
                pb.line_to(pt(8.75, 7.0));
                pb.line_to(pt(5.25, 10.5));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw chevron icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Crisp vector checkmark for selected dropdown menu items and theme tiles.
pub(super) fn check_icon(color: Hsla) -> Div {
    div().size(px(14.0)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x, y| bounds.origin + point(px(x), px(y));
                let mut pb = round_stroke(1.6);
                pb.move_to(pt(3.0, 7.25));
                pb.line_to(pt(5.75, 10.0));
                pb.line_to(pt(11.0, 4.25));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw check icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Crisp 14px vector keyboard icon for shortcut reverse-search controls.
pub(super) fn keyboard_icon(color: Hsla) -> Div {
    div().size(px(14.0)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x, y| bounds.origin + point(px(x), px(y));
                window.paint_quad(quad(
                    Bounds::new(pt(1.0, 3.0), size(px(12.0), px(8.0))),
                    px(2.0),
                    transparent_black(),
                    px(1.2),
                    color,
                    BorderStyle::Solid,
                ));
                for x in [3.4, 5.4, 7.4, 9.4] {
                    window.paint_quad(
                        fill(Bounds::new(pt(x, 5.2), size(px(1.2), px(1.2))), color)
                            .corner_radii(px(0.4)),
                    );
                }
                window.paint_quad(
                    fill(Bounds::new(pt(4.4, 7.6), size(px(5.2), px(1.2))), color)
                        .corner_radii(px(0.4)),
                );
            },
        )
        .size_full(),
    )
}

/// Crisp 10px vector `×` icon for inline search clear controls.
pub(super) fn close_icon(color: Hsla) -> Div {
    div().size(px(10.0)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x, y| bounds.origin + point(px(x), px(y));
                let mut pb = round_stroke(1.45);
                pb.move_to(pt(2.25, 2.25));
                pb.line_to(pt(7.75, 7.75));
                pb.move_to(pt(7.75, 2.25));
                pb.line_to(pt(2.25, 7.75));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw close icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

// ---------------------------------------------------------------------------
// Structure: section headings, cards, dividers, setting rows, nav items
// ---------------------------------------------------------------------------

pub(super) fn section_heading(look: Look, title: impl Into<SharedString>) -> Div {
    div()
        .pl(px(10.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(16.0))
        .text_color(look.text)
        .child(title.into())
}

pub(super) fn card_surface(look: Look) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(RADIUS_CARD))
        .bg(look.card)
        .border_1()
        .border_color(look.edge)
}

pub(super) fn card_divider(look: Look) -> Div {
    div().mx(px(14.0)).h(px(1.0)).bg(look.divider)
}

pub(super) fn card(look: Look, title: impl Into<SharedString>, rows: Vec<Div>) -> Div {
    let mut body = card_surface(look);
    for (index, row) in rows.into_iter().enumerate() {
        if index != 0 {
            body = body.child(card_divider(look));
        }
        body = body.child(row);
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(section_heading(look, title))
        .child(body)
}

pub(super) fn setting_row(
    look: Look,
    title: impl Into<SharedString>,
    note: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    let note = note.into();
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
                .min_h(px(CONTROL_HEIGHT))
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
                                .child(title.into()),
                        )
                        .when(!note.is_empty(), |d| {
                            d.child(
                                div()
                                    .line_height(px(14.0))
                                    .text_size(px(11.0))
                                    .text_color(look.note)
                                    .child(note),
                            )
                        }),
                )
                .child(div().flex_none().child(control)),
        )
}

/// Settings sidebar navigation item. Consistent active pill across focus & blur;
/// never draws a thick purple ring on mouse click (only a subtle hairline on keyboard nav).
pub(super) fn nav_item(
    look: Look,
    id: impl Into<ElementId>,
    icon: Div,
    label: &'static str,
    selected: bool,
    keyboard_focus: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let border = if selected && keyboard_focus {
        look.accent.opacity(0.65)
    } else if selected {
        look.edge.opacity(0.65)
    } else {
        transparent_black()
    };
    div()
        .id(id)
        .h(px(30.0))
        .flex()
        .items_center()
        .gap(px(9.0))
        .px(px(8.0))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(border)
        .text_size(px(13.0))
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if selected {
            look.text
        } else {
            look.text.opacity(0.88)
        })
        .when(selected, |d| d.bg(look.selected))
        .when(!selected, |d| {
            d.hover(move |s| s.bg(look.hover_surface).text_color(look.text))
        })
        .cursor_pointer()
        .child(icon)
        .child(label)
        .on_click(action)
}

// ---------------------------------------------------------------------------
// Controls: toggle, segmented control, dropdown select, buttons, text input, slider
// ---------------------------------------------------------------------------

/// Native macOS-proportioned toggle switch (36x20 track, 16px circular thumb).
pub(super) fn toggle_switch(
    look: Look,
    id: impl Into<ElementId>,
    value: bool,
    enabled: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track_bg = if !enabled {
        look.note.opacity(0.12)
    } else if value {
        look.accent
    } else if look.dark {
        look.note.opacity(0.24)
    } else {
        look.note.opacity(0.22)
    };
    let track_edge = if enabled && value {
        look.accent
    } else {
        look.edge
    };
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .w(px(36.0))
        .h(px(20.0))
        .p(px(1.0))
        .rounded_full()
        .border_1()
        .border_color(track_edge)
        .bg(track_bg)
        .when(value, |d| d.justify_end())
        .child(
            div()
                .size(px(SLIDER_KNOB))
                .rounded_full()
                .bg(look.knob)
                .border_1()
                .border_color(look.knob_edge)
                .shadow(knob_shadow(look)),
        );
    if enabled {
        base.cursor_pointer().on_click(action)
    } else {
        base.opacity(0.55).cursor_default()
    }
}

/// Unified segmented control (28px outer height, 6px outer radius, 4.5px inner pill,
/// consistent Medium font weight across active and inactive segments).
pub(super) fn segmented_control<V: 'static>(
    look: Look,
    id: &'static str,
    labels: &[&str],
    selected: usize,
    on: impl Fn(&mut V, usize, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let shadow = pill_shadow(look);
    let mut control = div()
        .id(id)
        .h(px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(look.control_edge)
        .bg(look.control_well);
    for (i, label) in labels.iter().enumerate() {
        let on = on.clone();
        let chosen = i == selected;
        control = control.child(
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .px(px(10.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_INNER))
                .border_1()
                .border_color(if chosen {
                    look.pill_edge
                } else {
                    transparent_black()
                })
                .text_size(px(12.5))
                .line_height(px(15.0))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .text_color(if chosen { look.text } else { look.note })
                .cursor_pointer()
                .when(chosen, |d| d.bg(look.pill_bg).shadow(shadow.clone()))
                .when(!chosen, |d| {
                    d.hover(move |s| s.text_color(look.text).bg(look.hover_surface))
                })
                .child(SharedString::from((*label).to_owned()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !chosen {
                        on(this, i, cx);
                    }
                })),
        );
    }
    control
}

type SelectPick<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;

/// One row inside a floating [`select_menu`].
pub(super) enum SelectItem<V> {
    Choice {
        label: SharedString,
        tooltip: Option<SharedString>,
        selected: bool,
        font_family: Option<SharedString>,
        pick: SelectPick<V>,
    },
    Separator,
}

impl<V> SelectItem<V> {
    pub(super) fn choice(
        label: impl Into<SharedString>,
        selected: bool,
        pick: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self::choice_with_tooltip(label, None, selected, pick)
    }

    pub(super) fn choice_with_tooltip(
        label: impl Into<SharedString>,
        tooltip: Option<SharedString>,
        selected: bool,
        pick: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self::Choice {
            label: label.into(),
            tooltip,
            selected,
            font_family: None,
            pick: Rc::new(pick),
        }
    }

    pub(super) fn font_choice(
        label: impl Into<SharedString>,
        selected: bool,
        font_family: Option<SharedString>,
        pick: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self::Choice {
            label: label.into(),
            tooltip: None,
            selected,
            font_family,
            pick: Rc::new(pick),
        }
    }
}

/// Canonical 28px dropdown trigger with crisp vertically-centered vector chevron and neutral hover.
pub(super) fn select_trigger(
    look: Look,
    id: impl Into<SharedString>,
    width: f32,
    title: SharedString,
    open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.clone();
    div()
        .id(id)
        .debug_selector(move || selector.to_string())
        .w(px(width))
        .h(px(CONTROL_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(if open {
            look.control_hover_edge
        } else {
            look.control_edge
        })
        .bg(if open {
            look.control_active_bg
        } else {
            look.control_bg
        })
        .shadow(control_shadow(look))
        .when(!open, |d| {
            d.hover(move |s| {
                s.bg(look.control_hover_bg)
                    .border_color(look.control_hover_edge)
            })
        })
        .cursor_pointer()
        .text_size(px(12.5))
        .line_height(px(16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(look.text)
        .child(div().flex_1().min_w_0().truncate().child(title))
        .child(chevron_down_icon(look.note))
        .on_click(on_click)
}

/// Floating anchored dropdown popover with clean 1px border, opaque elevated surface,
/// zero corner bleed, crisp hover rows, and aligned vector checkmarks.
pub(super) fn select_menu<V: 'static>(
    look: Look,
    id: impl Into<SharedString>,
    width: f32,
    items: Vec<SelectItem<V>>,
    on_close: impl Fn(&mut V, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = id.into();
    let closer = on_close.clone();
    let mut scroll = div()
        .id(SharedString::from(format!("{id}-menu")))
        .w_full()
        .max_h(px(300.0))
        .overflow_y_scroll()
        .py(px(4.0));
    for (i, item) in items.into_iter().enumerate() {
        scroll = scroll.child(match item {
            SelectItem::Separator => div()
                .id(("sep", i))
                .mx(px(8.0))
                .my(px(4.0))
                .h(px(1.0))
                .bg(look.divider),
            SelectItem::Choice {
                label,
                tooltip,
                selected,
                font_family,
                pick,
            } => {
                let closer = on_close.clone();
                let item_id = SharedString::from(format!("{id}-item-{i}"));
                let selector = item_id.clone();
                div()
                    .id(item_id)
                    .debug_selector(move || selector.to_string())
                    .mx(px(4.0))
                    .px(px(8.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(RADIUS_INNER))
                    .text_size(px(12.5))
                    .line_height(px(16.0))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(look.text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(look.menu_hover_bg))
                    .when_some(tooltip, crate::design::motion::with_tooltip)
                    .child(
                        div()
                            .w(px(14.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |d| d.child(check_icon(look.text))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when_some(font_family, |d, family| d.font_family(family))
                            .child(label),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                        closer(this, cx);
                        pick(this, w, cx);
                        cx.notify();
                    }))
            }
        });
    }
    let panel = div()
        .occlude()
        .w(px(width))
        .rounded(px(RADIUS_POPOVER))
        .border_1()
        .border_color(look.popover_edge)
        .bg(look.popover_bg)
        .shadow(popover_shadow(look))
        .overflow_hidden()
        .on_mouse_down_out(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            closer(this, cx);
            cx.notify();
        }))
        .child(scroll);
    div()
        .relative()
        .h_0()
        .w_full()
        .child(
            deferred(
                anchored()
                    .offset(point(px(0.0), px(4.0)))
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(1),
        )
        .into_any_element()
}

/// Complete dropdown control combining [`select_trigger`] and [`select_menu`].
pub(super) fn select<V: 'static>(
    look: Look,
    id: impl Into<SharedString>,
    title: SharedString,
    open: bool,
    items: Vec<SelectItem<V>>,
    set_open: impl Fn(&mut V, bool, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let id = id.into();
    let opener = set_open.clone();
    let trigger = select_trigger(
        look,
        id.clone(),
        FIELD_WIDTH,
        title,
        open,
        cx.listener(move |this, _: &ClickEvent, _, cx| {
            opener(this, true, cx);
            cx.notify();
        }),
    );
    let mut wrap = div().flex().flex_col().child(trigger);
    if open {
        let closer = set_open;
        wrap = wrap.child(select_menu(
            look,
            id,
            FIELD_WIDTH,
            items,
            move |this, cx| closer(this, false, cx),
            cx,
        ));
    }
    wrap
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonVariant {
    Secondary,
    Primary,
    Destructive,
    IconSquare,
}

/// Canonical 28px action button with Secondary, Primary, Destructive, and IconSquare variants.
pub(super) fn action_button(
    look: Look,
    id: impl Into<ElementId>,
    variant: ButtonVariant,
    enabled: bool,
    content: impl IntoElement,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, edge, fg, hover_bg, hover_edge) = match variant {
        ButtonVariant::Secondary | ButtonVariant::IconSquare => (
            look.control_bg,
            look.control_edge,
            look.text,
            look.control_hover_bg,
            look.control_hover_edge,
        ),
        ButtonVariant::Primary => (
            look.accent,
            look.accent,
            look.accent_fg,
            look.accent.opacity(0.88),
            look.accent,
        ),
        ButtonVariant::Destructive => (
            look.danger_bg,
            look.danger_edge,
            look.danger,
            look.danger.opacity(if look.dark { 0.22 } else { 0.14 }),
            look.danger,
        ),
    };
    let mut base = div()
        .id(id)
        .h(px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(edge)
        .bg(bg)
        .text_size(px(12.5))
        .line_height(px(16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .shadow(control_shadow(look))
        .child(content);
    base = match variant {
        ButtonVariant::IconSquare => base.w(px(CONTROL_HEIGHT)),
        ButtonVariant::Secondary | ButtonVariant::Primary | ButtonVariant::Destructive => {
            base.px(px(11.0))
        }
    };
    if enabled {
        base.hover(move |s| s.bg(hover_bg).border_color(hover_edge))
            .cursor_pointer()
            .on_click(action)
    } else {
        base.opacity(0.45).cursor_default()
    }
}

/// Canonical 28px toggle button: Secondary surface when inactive, Primary accent fill when active.
pub(super) fn toggle_button(
    look: Look,
    id: impl Into<ElementId>,
    active: bool,
    content: impl IntoElement,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let variant = if active {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Secondary
    };
    action_button(look, id, variant, true, content, action)
}

/// Canonical 28px text input shell; shows a clean accent focus border ONLY while editing.
pub(super) fn text_input_shell(look: Look, focused: bool, child: impl IntoElement) -> Div {
    div()
        .h(px(CONTROL_HEIGHT))
        .px(px(9.0))
        .flex()
        .items_center()
        .overflow_hidden()
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(if focused {
            look.accent.opacity(0.85)
        } else {
            look.control_edge
        })
        .bg(look.input_bg)
        .child(div().flex_1().min_w_0().child(child))
}

struct SliderDrag;
struct SliderDragGhost;

impl Render for SliderDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn slider_value_at(x: Pixels, track: Bounds<Pixels>) -> f32 {
    let travel = f32::from(track.size.width) - SLIDER_KNOB;
    if travel <= 0.0 {
        return 0.0;
    }
    let rel = f32::from(x - track.origin.x) - SLIDER_KNOB * 0.5;
    ((rel / travel).clamp(0.0, 1.0) * 100.0).round()
}

/// Canonical 28px-tall slider row control with 4px track and 16px shadowed circular knob.
#[allow(clippy::too_many_arguments)]
pub(super) fn slider<V: 'static>(
    look: Look,
    id: &'static str,
    value: f32,
    enabled: bool,
    track: Rc<Cell<Bounds<Pixels>>>,
    shown: Rc<Cell<f32>>,
    on_change: impl Fn(&mut V, f32, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let fraction = value.clamp(0.0, 100.0) / 100.0;
    shown.set(value);
    let track_capture = track.clone();
    let knob_top = (CONTROL_HEIGHT - SLIDER_KNOB) * 0.5;
    let base = div()
        .id(id)
        .relative()
        .w(px(FIELD_WIDTH))
        .h(px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .when(!enabled, |d| d.opacity(0.45))
        .child(
            canvas(
                move |bounds, _, _| track_capture.set(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(if look.dark {
                    look.note.opacity(0.24)
                } else {
                    look.edge
                })
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction))
                        .rounded_full()
                        .bg(if enabled {
                            look.accent
                        } else {
                            look.note.opacity(0.45)
                        }),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(knob_top))
                .left(px((FIELD_WIDTH - SLIDER_KNOB) * fraction))
                .size(px(SLIDER_KNOB))
                .rounded_full()
                .bg(look.knob)
                .border_1()
                .border_color(look.knob_edge)
                .shadow(knob_shadow(look)),
        );
    if !enabled {
        return base;
    }
    let on_down = on_change.clone();
    base.cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                let next = slider_value_at(e.position.x, track.get());
                on_down(this, next, cx);
            }),
        )
        .on_drag(SliderDrag, |_, _, _, cx| cx.new(|_| SliderDragGhost))
        .on_drag_move(
            cx.listener(move |this, e: &DragMoveEvent<SliderDrag>, _, cx| {
                let next = slider_value_at(e.event.position.x, e.bounds);
                if (next - shown.get()).abs() >= 1.0 {
                    shown.set(next);
                    on_change(this, next, cx);
                }
            }),
        )
}
