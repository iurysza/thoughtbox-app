//! Searchable `Choose Font` modal sheet for Settings > Appearance.

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    Subscription, UniformListScrollHandle, Window, div, px, uniform_list,
};

use super::SettingsWindow;
use super::widgets::{
    ButtonVariant, Look, RADIUS_CARD, RADIUS_CONTROL, RADIUS_INNER, action_button, text_input_shell,
};
use crate::chrome::palette_from_theme;
use crate::prefs::Prefs;
use crate::text_field::{TextField, TextFieldEvent};

const CHOOSER_WIDTH: f32 = 440.0;
const CHOOSER_LIST_HEIGHT: f32 = 300.0;
const CHOOSER_ROW: f32 = 28.0;

/// The `Choose Font` sheet state.
pub(super) enum Chooser {
    Closed,
    Open(FontSearch),
}

pub(super) struct FontSearch {
    field: Entity<TextField>,
    theme_id: &'static str,
    all: Rc<[SharedString]>,
    listed: Rc<[SharedString]>,
    picked: Option<usize>,
    scroll: UniformListScrollHandle,
    _events: Subscription,
}

pub(super) fn sync_theme(
    chooser: &mut Chooser,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) {
    let Chooser::Open(search) = chooser else {
        return;
    };
    let theme = prefs.current_theme();
    if search.theme_id == theme.id {
        return;
    }
    search.theme_id = theme.id;
    let palette = palette_from_theme(theme);
    search.field.update(cx, |f, cx| {
        f.apply_palette(&palette, ".SystemUIFont", 13.0, 16.0, look.text, look.note);
        cx.notify();
    });
}

impl FontSearch {
    fn filter(&mut self, typed: &str) {
        let typed = typed.trim().to_lowercase();
        self.listed = if typed.is_empty() {
            self.all.clone()
        } else {
            self.all
                .iter()
                .filter(|name| name.to_lowercase().contains(&typed))
                .cloned()
                .collect()
        };
        self.picked = if !typed.is_empty() && !self.listed.is_empty() {
            Some(0)
        } else {
            None
        };
        if let Some(at) = self.picked {
            self.scroll.scroll_to_item(at, ScrollStrategy::Top);
        }
    }

    fn step(&mut self, by: isize) {
        if self.listed.is_empty() {
            return;
        }
        let last = self.listed.len() as isize - 1;
        let at = self.picked.map_or(if by > 0 { 0 } else { last }, |at| {
            (at as isize + by).clamp(0, last)
        });
        self.picked = Some(at as usize);
        self.scroll
            .scroll_to_item(at as usize, ScrollStrategy::Center);
    }

    fn chosen(&self) -> Option<SharedString> {
        self.picked.and_then(|at| self.listed.get(at).cloned())
    }
}

pub(super) fn installed_fonts(cx: &App) -> Rc<[SharedString]> {
    let mut names: Vec<String> = cx
        .text_system()
        .all_font_names()
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

pub(super) fn open_chooser(
    this: &mut SettingsWindow,
    chosen: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    let installed = installed_fonts(cx);
    this.appearance.set_installed(installed.clone());
    let field = cx.new(|cx| {
        let mut f = TextField::new(&crate::design::palette(), cx);
        f.set_placeholder("Search installed fonts");
        f.set_wrap(false);
        f
    });
    let events = cx.subscribe_in(
        &field,
        window,
        |this: &mut SettingsWindow, _, ev: &TextFieldEvent, window, cx| {
            let Chooser::Open(search) = this.appearance.chooser_mut() else {
                return;
            };
            match ev {
                TextFieldEvent::Changed(typed) => search.filter(typed),
                TextFieldEvent::Down => search.step(1),
                TextFieldEvent::Up => search.step(-1),
                TextFieldEvent::Submit => {
                    if let Some(name) = search.chosen() {
                        choose_font(this, name, window, cx);
                        return;
                    }
                }
                TextFieldEvent::Cancel => {
                    *this.appearance.chooser_mut() = Chooser::Closed;
                    this.sidebar.read(cx).focus.clone().focus(window, cx);
                }
                _ => return,
            }
            cx.notify();
        },
    );
    let scroll = UniformListScrollHandle::new();
    let picked = installed
        .iter()
        .position(|name| name.eq_ignore_ascii_case(&chosen));
    if let Some(at) = picked {
        scroll.scroll_to_item(at, ScrollStrategy::Center);
    }
    field.update(cx, |f, cx| f.focus_end(window, cx));
    *this.appearance.chooser_mut() = Chooser::Open(FontSearch {
        field,
        theme_id: "",
        listed: installed.clone(),
        all: installed,
        picked,
        scroll,
        _events: events,
    });
    cx.notify();
}

fn choose_font(
    this: &mut SettingsWindow,
    name: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    *this.appearance.chooser_mut() = Chooser::Closed;
    this.change(cx, |p| p.set_font(&name));
    this.sidebar.read(cx).focus.clone().focus(window, cx);
    cx.notify();
}

pub(super) fn sheet(
    view: &SettingsWindow,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Option<AnyElement> {
    let Chooser::Open(search) = view.appearance.chooser() else {
        return None;
    };
    let entity = cx.entity();
    let listed = search.listed.clone();
    let picked = search.picked;
    let count = listed.len();
    let list = uniform_list("font-chooser-list", count, move |range, _, _| {
        range
            .map(|at| {
                let name = listed[at].clone();
                let entity = entity.clone();
                let here = Some(at) == picked;
                div()
                    .id(("font", at))
                    .h(px(CHOOSER_ROW))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .rounded(px(RADIUS_INNER))
                    .when(here, |d| d.bg(look.selected))
                    .when(!here, |d| d.hover(move |s| s.bg(look.hover_surface)))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(look.text)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .max_w(px(150.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(name.clone())
                            .text_size(px(14.0))
                            .text_color(look.note)
                            .child("Thoughtbox"),
                    )
                    .on_click(move |e: &ClickEvent, window, cx: &mut App| {
                        let name = name.clone();
                        entity.update(cx, |this, cx| {
                            if e.click_count() >= 2 {
                                choose_font(this, name, window, cx);
                            } else if let Chooser::Open(search) = this.appearance.chooser_mut() {
                                search.picked = Some(at);
                                cx.notify();
                            }
                        });
                    })
            })
            .collect()
    })
    .track_scroll(&search.scroll)
    .size_full();

    let can_choose = search.picked.is_some();
    let field_focused = search.field.read(cx).focus_handle().is_focused(w);
    let field = search.field.clone();
    let panel = div()
        .id("font-chooser")
        .occlude()
        .w(px(CHOOSER_WIDTH))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .px(px(20.0))
        .pt(px(18.0))
        .pb(px(18.0))
        .rounded(px(RADIUS_CARD))
        .border_1()
        .border_color(look.popover_edge)
        .bg(look.popover_bg)
        .shadow_lg()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.text)
                .child("Choose Font"),
        )
        .child(text_input_shell(look, field_focused, field))
        .child(
            div()
                .relative()
                .h(px(CHOOSER_LIST_HEIGHT))
                .p(px(4.0))
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(look.edge)
                .bg(look.card)
                .child(list)
                .when(count == 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(look.note)
                            .child("No matching fonts."),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(action_button(
                    look,
                    "font-chooser-cancel",
                    ButtonVariant::Secondary,
                    true,
                    "Cancel",
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        *this.appearance.chooser_mut() = Chooser::Closed;
                        this.sidebar.read(cx).focus.clone().focus(window, cx);
                        cx.notify();
                    }),
                ))
                .child(action_button(
                    look,
                    "font-chooser-choose",
                    ButtonVariant::Primary,
                    can_choose,
                    "Choose",
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        let Chooser::Open(search) = this.appearance.chooser() else {
                            return;
                        };
                        if let Some(name) = search.chosen() {
                            choose_font(this, name, window, cx);
                        }
                    }),
                )),
        );

    Some(
        div()
            .id("font-chooser-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(28.0))
            .child(panel)
            .into_any_element(),
    )
}
