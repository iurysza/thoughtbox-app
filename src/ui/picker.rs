//! Searchable Quick Picker overlay (`Pick Theme` and `Pick Font`).
//!
//! Shares Command Palette's calm popover visual language while providing live color
//! swatches for themes, authentic typeface previews for fonts, non-destructive arrow
//! navigation, and stay-open `Enter` apply so multiple themes or fonts can be tried
//! in sequence before closing with `Esc`.

use std::cell::Cell;
#[cfg(feature = "test-support")]
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{prelude::*, *};

use super::overlay::{Frame, backdrop_scrim, stop_clicks, ui_scale};
use super::palette::{byte_runs, popover_shadow};
use super::sidebar_fade::compute_fade_bands;
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::design::keycap;
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::{FONTS, Prefs, THEMES, ThemeKind, theme_by_id};
use crate::state::{PickerKind, PickerRow};
use crate::text_field::TextField;

/// Search placeholder for each picker mode.
pub(crate) fn placeholder(kind: PickerKind) -> &'static str {
    match kind {
        PickerKind::Theme => "Search themes…",
        PickerKind::Font => "Search fonts…",
    }
}

/// Curated typography category tag matching `ui/settings/appearance.rs`.
pub(crate) fn font_category(name: &str) -> &'static str {
    match name {
        "Paper Mono" | "Geist Mono" | "JetBrains Mono" => "Mono",
        "Newsreader" | "New York" | "Charter" => "Serif",
        "Geist" => "Sans",
        _ => "Custom",
    }
}

/// Render data pushed by the shell before each frame while the quick picker is open.
pub(crate) struct QuickPickerProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub kind: PickerKind,
    pub query: String,
    pub rows: Vec<PickerRow>,
    pub selected: usize,
    pub field: Entity<TextField>,
    pub on_action: PanelCallback,
}

#[cfg(feature = "test-support")]
pub(crate) type ControlBounds = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub(crate) struct QuickPicker {
    pub(crate) frame: Frame,
    pub(crate) scroll: ScrollHandle,
    pub(crate) props: Option<QuickPickerProps>,
    last_selected: Option<usize>,
    hover_pick: Rc<Cell<Option<usize>>>,
    pointer: Rc<Cell<Option<Point<Pixels>>>>,
    #[cfg(feature = "test-support")]
    pub(crate) controls: ControlBounds,
}

impl QuickPicker {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("QuickPicker", cx),
            scroll: ScrollHandle::new(),
            props: None,
            last_selected: None,
            hover_pick: Rc::default(),
            pointer: Rc::default(),
            #[cfg(feature = "test-support")]
            controls: Rc::default(),
        }
    }

    pub(crate) fn reset_scroll_tracking(&mut self) {
        self.last_selected = None;
        self.hover_pick.set(None);
        self.pointer.set(None);
    }

    fn sync_scroll(&mut self) {
        let Some(selected) = self.props.as_ref().map(|p| p.selected) else {
            self.reset_scroll_tracking();
            return;
        };
        if self.last_selected != Some(selected) {
            if self.hover_pick.get() != Some(selected) {
                self.scroll.scroll_to_item(selected);
            }
            self.last_selected = Some(selected);
        }
        self.hover_pick.set(None);
    }
}

impl Render for QuickPicker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_scroll();
        let Some(p) = &self.props else { return div() };
        #[cfg(feature = "test-support")]
        self.controls.borrow_mut().clear();

        let scale = ui_scale(&p.prefs);
        let pal = &p.palette;
        let viewport = w.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);

        let top = (vh * 0.18).min(140.0);
        let width = 520.0_f32.min(vw - 32.0).max(0.0);
        let list_max = 360.0_f32.min(vh - top - 116.0).max(0.0);
        let grow = self.frame.scale(0.97, cx);
        let width = width * grow;
        let rise = self.frame.offset(6.0, cx);

        let esc_cb = Arc::clone(&p.on_action);
        let search = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(pal.edge_hsla())
            .child(search_icon(pal.dim_text_hsla(), scale))
            .child(div().flex_1().min_w_0().child(p.field.clone()))
            .child(record_bounds(
                #[cfg(feature = "test-support")]
                self.controls.clone(),
                "picker-esc",
                keycap::esc_button("picker-esc", pal, scale).on_mouse_down(
                    MouseButton::Left,
                    move |_, window, cx| {
                        cx.stop_propagation();
                        esc_cb(PanelAction::CloseOverlays, window, cx);
                    },
                ),
            ));

        let mut list = div()
            .id("picker-list")
            .max_h(px(list_max))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(6.0))
            .flex()
            .flex_col();

        if p.rows.is_empty() {
            let empty_msg = match p.kind {
                PickerKind::Theme => "No matching themes",
                PickerKind::Font => "No matching fonts",
            };
            list = list.child(
                div()
                    .py(px(26.0))
                    .px(px(14.0))
                    .flex()
                    .justify_center()
                    .font_family(MONO_FONT)
                    .text_size(px(13.0 * scale))
                    .line_height(px(20.0 * scale))
                    .text_color(pal.dim_text_hsla())
                    .child(empty_msg),
            );
        } else {
            let selected = p.selected.min(p.rows.len() - 1);
            for (idx, item) in p.rows.iter().enumerate() {
                list = list.child(self.row(p, idx, item, idx == selected, scale));
            }
        }

        let active_chip = match p.kind {
            PickerKind::Theme => {
                let cur = p.prefs.current_theme();
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .size(px(10.0 * scale))
                            .flex_none()
                            .rounded(px(3.0))
                            .bg(hsla_hex(cur.bg))
                            .border_1()
                            .border_color(hsla_hex_alpha(pal.text, 0.22)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0 * scale))
                            .line_height(px(15.0 * scale))
                            .text_color(hsla_hex_alpha(pal.text, 0.50))
                            .child(cur.name),
                    )
            }
            PickerKind::Font => div()
                .min_w_0()
                .truncate()
                .font_family(crate::prefs::resolve_font_family(&p.prefs.font).to_string())
                .text_size(px(11.5 * scale))
                .line_height(px(15.0 * scale))
                .text_color(hsla_hex_alpha(pal.text, 0.50))
                .child(p.prefs.font.clone()),
        };
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(pal.edge_hsla())
            .bg(hsla_hex_alpha(pal.text, 0.02))
            .child(keycap::footer_hints(
                &[("↑↓", "navigate"), ("Return", "apply"), ("Escape", "close")],
                pal,
                scale,
            ))
            .child(active_chip);

        let card = div()
            .absolute()
            .left(px((vw - width) / 2.0))
            .top(px(top - rise))
            .w(px(width))
            .rounded(px(12.0))
            .bg(pal.popover_hsla())
            .border_1()
            .border_color(pal.popover_edge_hsla())
            .shadow(popover_shadow(pal))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(search)
            .child(
                div()
                    .relative()
                    .child(list)
                    .child(popover_scroll_fade(&self.scroll, pal.popover_hsla(), scale))
                    .child(crate::design::scroll::bar(
                        "picker-scroll",
                        &self.scroll,
                        4.0,
                    )),
            )
            .child(footer);

        self.frame
            .wrap(backdrop_scrim(&p.on_action).child(stop_clicks(card)), w, cx)
    }
}

impl QuickPicker {
    fn row(
        &self,
        p: &QuickPickerProps,
        idx: usize,
        item: &PickerRow,
        current: bool,
        scale: f32,
    ) -> Stateful<Div> {
        let pal = &p.palette;
        let highlights = byte_runs(&item.label, &label_indices(item, &p.query))
            .into_iter()
            .map(|r| {
                (
                    r,
                    HighlightStyle {
                        color: Some(pal.accent_hsla()),
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                )
            });
        let label = StyledText::new(item.label.clone()).with_highlights(highlights);

        let row_bg = hsla_hex_alpha(pal.accent, if pal.dark { 0.18 } else { 0.12 });
        let row_text = if current || item.active {
            pal.text_hsla()
        } else {
            hsla_hex_alpha(pal.text, 0.84)
        };
        let mut row = div()
            .id(("picker-row", idx))
            .flex()
            .items_center()
            .gap(px(12.0))
            .min_h(px(40.0 * scale))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .when(current, |d| d.bg(row_bg))
            .cursor_pointer();

        match p.kind {
            PickerKind::Theme => {
                let theme = theme_by_id(&item.id);
                row = row.child(theme_swatch_tile(theme, pal, scale)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(MONO_FONT)
                        .when(current || item.active, |d| {
                            d.font_weight(FontWeight::MEDIUM)
                        })
                        .text_size(px(13.0 * scale))
                        .line_height(px(20.0 * scale))
                        .text_color(row_text)
                        .child(label),
                );
            }
            PickerKind::Font => {
                let family = crate::prefs::resolve_font_family(&item.id).to_string();
                row = row
                    .child(font_swatch_tile(family.clone(), item.active, pal, scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(family)
                            .text_size(px(14.5 * scale))
                            .line_height(px(22.0 * scale))
                            .text_color(row_text)
                            .child(label),
                    );
            }
        }

        let category_pill = match p.kind {
            PickerKind::Theme => {
                let is_dark = theme_by_id(&item.id).kind == ThemeKind::Dark;
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.5))
                    .px(px(6.5))
                    .py(px(1.5))
                    .rounded(px(5.0))
                    .bg(hsla_hex_alpha(pal.text, 0.06))
                    .child(if is_dark {
                        moon_icon(pal.dim_text_hsla(), scale)
                    } else {
                        sun_icon(pal.dim_text_hsla(), scale)
                    })
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0 * scale))
                            .line_height(px(16.0 * scale))
                            .text_color(pal.dim_text_hsla())
                            .whitespace_nowrap()
                            .child(item.category.clone()),
                    )
            }
            PickerKind::Font => div()
                .flex_none()
                .px(px(6.5))
                .py(px(1.5))
                .rounded(px(5.0))
                .bg(hsla_hex_alpha(pal.text, 0.06))
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
                .line_height(px(16.0 * scale))
                .text_color(pal.dim_text_hsla())
                .whitespace_nowrap()
                .child(item.category.clone()),
        };

        row = row.child(category_pill).child(
            div()
                .w(px(16.0 * scale))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(item.active, |d| {
                    d.child(check_icon(pal.accent_hsla(), scale))
                }),
        );

        let (pointer, pick) = (self.pointer.clone(), self.hover_pick.clone());
        let hover_cb = Arc::clone(&p.on_action);
        let selected = p.selected;
        row = row.on_mouse_move(move |ev, window, cx| {
            if pointer.replace(Some(ev.position)) == Some(ev.position) || idx == selected {
                return;
            }
            pick.set(Some(idx));
            hover_cb(PanelAction::HoverPickerRow(idx), window, cx);
        });

        let apply_cb = Arc::clone(&p.on_action);
        let row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            apply_cb(PanelAction::ApplyPickerItem(idx), window, cx);
        });

        record_bounds(
            #[cfg(feature = "test-support")]
            self.controls.clone(),
            format!("picker-row-{idx}"),
            row,
        )
    }
}

/// Iconic `Aa` theme swatch tile matching Theme Transition Studio:
/// rounded square in the theme's `bg`, crisp `Aa` in `text` ink, and bottom-right `accent` dot.
fn theme_swatch_tile(theme: &'static crate::prefs::Theme, pal: &ThemePalette, scale: f32) -> Div {
    let tile_w = 28.0 * scale;
    let tile_h = 26.0 * scale;
    let dot_size = 4.5 * scale;
    div()
        .relative()
        .flex_none()
        .w(px(tile_w))
        .h(px(tile_h))
        .rounded(px(6.5))
        .bg(hsla_hex(theme.bg))
        .border_1()
        .border_color(hsla_hex_alpha(pal.text, if pal.dark { 0.18 } else { 0.16 }))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .pb(px(2.5))
                .pr(px(2.0))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(10.0 * scale))
                .line_height(px(11.0 * scale))
                .text_color(hsla_hex(theme.text))
                .child("Aa"),
        )
        .child(
            div()
                .absolute()
                .right(px(2.5))
                .bottom(px(2.5))
                .size(px(dot_size))
                .rounded_full()
                .bg(hsla_hex(theme.accent)),
        )
}

/// Matching `Aa` typographic tile for Pick Font rows, rendered in that font's real family.
fn font_swatch_tile(family: String, active: bool, pal: &ThemePalette, scale: f32) -> Div {
    let tile_w = 28.0 * scale;
    let tile_h = 26.0 * scale;
    div()
        .flex_none()
        .w(px(tile_w))
        .h(px(tile_h))
        .rounded(px(6.5))
        .bg(hsla_hex_alpha(
            pal.text,
            if pal.dark { 0.06 } else { 0.055 },
        ))
        .border_1()
        .border_color(if active {
            hsla_hex_alpha(pal.accent, 0.55)
        } else {
            hsla_hex_alpha(pal.text, 0.14)
        })
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .font_family(family)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.0 * scale))
                .line_height(px(13.0 * scale))
                .text_color(if active {
                    pal.accent_hsla()
                } else {
                    pal.text_hsla()
                })
                .child("Aa"),
        )
}

fn round_stroke(width: f32) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

/// Crisp vector search magnifying glass for the quick-picker header.
fn search_icon(color: Hsla, scale: f32) -> Div {
    let size_px = 15.0 * scale;
    div().size(px(size_px)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let sx = f32::from(bounds.size.width) / 16.0;
                let sy = f32::from(bounds.size.height) / 16.0;
                let pt = |x: f32, y: f32| bounds.origin + point(px(x * sx), px(y * sy));
                let mut pb = round_stroke(1.5 * scale.max(0.8));
                // Circle centered at (7.0, 7.0) with radius 4.5 via 4 cubic arcs (kappa = 0.5523).
                let (cx, cy, r, k) = (7.0, 7.0, 4.5, 4.5 * 0.552_284_8);
                pb.move_to(pt(cx + r, cy));
                pb.cubic_bezier_to(pt(cx, cy + r), pt(cx + r, cy + k), pt(cx + k, cy + r));
                pb.cubic_bezier_to(pt(cx - r, cy), pt(cx - k, cy + r), pt(cx - r, cy + k));
                pb.cubic_bezier_to(pt(cx, cy - r), pt(cx - r, cy - k), pt(cx - k, cy - r));
                pb.cubic_bezier_to(pt(cx + r, cy), pt(cx + k, cy - r), pt(cx + r, cy - k));
                // Diagonal handle from (10.3, 10.3) to (13.8, 13.8).
                pb.move_to(pt(10.3, 10.3));
                pb.line_to(pt(13.8, 13.8));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw picker search icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Crisp vector crescent moon micro-icon for Dark theme tags.
fn moon_icon(color: Hsla, scale: f32) -> Div {
    let size_px = 11.0 * scale;
    div().size(px(size_px)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let sx = f32::from(bounds.size.width) / 14.0;
                let sy = f32::from(bounds.size.height) / 14.0;
                let pt = |x: f32, y: f32| bounds.origin + point(px(x * sx), px(y * sy));
                let mut crescent = round_stroke(1.25 * scale.max(0.8));
                crescent.move_to(pt(8.2, 2.2));
                crescent.cubic_bezier_to(pt(2.4, 7.4), pt(4.6, 2.2), pt(2.4, 4.4));
                crescent.cubic_bezier_to(pt(7.2, 11.8), pt(2.4, 10.0), pt(4.5, 11.8));
                crescent.cubic_bezier_to(pt(11.6, 8.4), pt(9.5, 11.8), pt(11.0, 10.4));
                crescent.cubic_bezier_to(pt(6.2, 6.2), pt(9.0, 9.2), pt(6.2, 8.4));
                crescent.cubic_bezier_to(pt(8.2, 2.2), pt(6.2, 4.2), pt(7.0, 2.8));
                match crescent.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw picker moon icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Crisp vector sun micro-icon for Light theme tags.
fn sun_icon(color: Hsla, scale: f32) -> Div {
    let size_px = 11.0 * scale;
    div().size(px(size_px)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let sx = f32::from(bounds.size.width) / 14.0;
                let sy = f32::from(bounds.size.height) / 14.0;
                let pt = |x: f32, y: f32| bounds.origin + point(px(x * sx), px(y * sy));
                let mut pb = round_stroke(1.25 * scale.max(0.8));
                let (cx, cy, r, k) = (7.0, 7.0, 2.5, 2.5 * 0.552_284_8);
                pb.move_to(pt(cx + r, cy));
                pb.cubic_bezier_to(pt(cx, cy + r), pt(cx + r, cy + k), pt(cx + k, cy + r));
                pb.cubic_bezier_to(pt(cx - r, cy), pt(cx - k, cy + r), pt(cx - r, cy + k));
                pb.cubic_bezier_to(pt(cx, cy - r), pt(cx - r, cy - k), pt(cx - k, cy - r));
                pb.cubic_bezier_to(pt(cx + r, cy), pt(cx + k, cy - r), pt(cx + r, cy - k));
                // 8 rays around the sun disc.
                for (x0, y0, x1, y1) in [
                    (7.0, 1.4, 7.0, 2.6),
                    (7.0, 11.4, 7.0, 12.6),
                    (1.4, 7.0, 2.6, 7.0),
                    (11.4, 7.0, 12.6, 7.0),
                    (3.0, 3.0, 3.9, 3.9),
                    (10.1, 10.1, 11.0, 11.0),
                    (11.0, 3.0, 10.1, 3.9),
                    (3.9, 10.1, 3.0, 11.0),
                ] {
                    pb.move_to(pt(x0, y0));
                    pb.line_to(pt(x1, y1));
                }
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw picker sun icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Crisp vector checkmark indicating the currently active theme or font.
fn check_icon(color: Hsla, scale: f32) -> Div {
    let size_px = 14.0 * scale;
    div().size(px(size_px)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let sx = f32::from(bounds.size.width) / 14.0;
                let sy = f32::from(bounds.size.height) / 14.0;
                let pt = |x: f32, y: f32| bounds.origin + point(px(x * sx), px(y * sy));
                let width = 1.7 * scale.max(0.8);
                let mut pb =
                    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
                        line_width: width,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    }));
                pb.move_to(pt(2.75, 7.25));
                pb.line_to(pt(5.75, 10.25));
                pb.line_to(pt(11.25, 4.0));
                match pb.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(err) => eprintln!("thoughtbox: could not draw picker check icon: {err}"),
                }
            },
        )
        .size_full(),
    )
}

/// Non-interactive vertical scroll fade matching `sidebar_fade` for popover lists.
fn popover_scroll_fade(
    scroll: &ScrollHandle,
    surface: Hsla,
    scale: f32,
) -> impl IntoElement + use<> {
    let scroll = scroll.clone();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, w, _| {
            let area = scroll.bounds();
            let viewport = if f32::from(area.size.height) > 2.0 && f32::from(area.size.width) > 2.0
            {
                area
            } else {
                bounds
            };
            let view_h = f32::from(viewport.size.height);
            let scrolled_top = (-f32::from(scroll.offset().y)).max(0.0);
            let max_scroll = f32::from(scroll.max_offset().y).max(0.0);
            let bands = compute_fade_bands(scrolled_top, max_scroll, view_h, scale);
            if bands.is_empty() {
                return;
            }
            let bands = crate::gpu_fx::FadeBands {
                top: (bands.top_solid, bands.top_end),
                bottom: (bands.bottom_solid, bands.bottom_end),
            };
            crate::gpu_fx::vertical_fade(w, viewport, surface, bands);
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(feature = "test-support")]
fn record_bounds(
    controls: ControlBounds,
    id: impl Into<String>,
    el: Stateful<Div>,
) -> Stateful<Div> {
    let id = id.into();
    el.child(
        canvas(
            move |bounds, _, _| {
                controls.borrow_mut().push((id.clone(), bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

#[cfg(not(feature = "test-support"))]
fn record_bounds(_id: impl Into<String>, el: Stateful<Div>) -> Stateful<Div> {
    el
}

// ---------------------------------------------------------------------------
// Pure rows, filtering, selection and navigation
// ---------------------------------------------------------------------------

/// Builds and filters rows for the active quick picker.
pub(crate) fn rows(kind: PickerKind, query: &str, prefs: &Prefs) -> Vec<PickerRow> {
    let base: Vec<PickerRow> = match kind {
        PickerKind::Theme => THEMES
            .iter()
            .map(|t| PickerRow {
                id: t.id.to_string(),
                label: t.name.to_string(),
                category: match t.kind {
                    ThemeKind::Dark => "Dark",
                    ThemeKind::Light => "Light",
                }
                .to_string(),
                active: prefs.theme == t.id,
            })
            .collect(),
        PickerKind::Font => {
            let mut list: Vec<PickerRow> = FONTS
                .iter()
                .map(|&name| PickerRow {
                    id: name.to_string(),
                    label: name.to_string(),
                    category: font_category(name).to_string(),
                    active: prefs.font == name,
                })
                .collect();
            if !FONTS.contains(&prefs.font.as_str()) {
                list.push(PickerRow {
                    id: prefs.font.clone(),
                    label: prefs.font.clone(),
                    category: "Custom".to_string(),
                    active: true,
                });
            }
            list
        }
    };

    let q = query.trim();
    if q.is_empty() {
        return base;
    }

    let mut ranked: Vec<(PickerRow, i64, usize)> = base
        .into_iter()
        .enumerate()
        .filter_map(|(order, row)| {
            let hit = score_row(&row, q)?;
            Some((row, hit.score, order))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    ranked.into_iter().map(|(row, _, _)| row).collect()
}

/// Index of the currently active theme/font, or `0` when none is active.
pub(crate) fn initial_selected(rows: &[PickerRow]) -> usize {
    rows.iter().position(|r| r.active).unwrap_or(0)
}

/// Wraps selection forward or backward across `len` rows.
pub(crate) fn step(len: usize, current: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if current >= len {
        return if forward { 0 } else { len - 1 };
    }
    if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    }
}

fn fold_char(c: char) -> char {
    match c {
        'é' | 'É' | 'è' | 'È' | 'ê' | 'Ê' | 'ë' | 'Ë' => 'e',
        'á' | 'Á' | 'à' | 'À' | 'â' | 'Â' | 'ä' | 'Ä' | 'ã' | 'Ã' => 'a',
        'í' | 'Í' | 'ì' | 'Ì' | 'î' | 'Î' | 'ï' | 'Ï' => 'i',
        'ó' | 'Ó' | 'ò' | 'Ò' | 'ô' | 'Ô' | 'ö' | 'Ö' | 'õ' | 'Õ' => 'o',
        'ú' | 'Ú' | 'ù' | 'Ù' | 'û' | 'Û' | 'ü' | 'Ü' => 'u',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '_' | '/' | '.' | ':')
}

fn is_boundary(raw: &[char], pos: usize) -> bool {
    pos == 0
        || is_separator(raw[pos - 1])
        || (raw[pos - 1].is_ascii_lowercase() && raw[pos].is_ascii_uppercase())
}

fn find_from(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

struct Hit {
    score: i64,
    indices: Vec<usize>,
}

fn match_field(text: &str, token: &str) -> Option<Hit> {
    let raw: Vec<char> = text.chars().collect();
    let folded: Vec<char> = raw.iter().copied().map(fold_char).collect();
    let needle: Vec<char> = token.chars().map(fold_char).collect();
    if folded.is_empty() || needle.is_empty() {
        return None;
    }
    let (n, m) = (folded.len() as i64, needle.len() as i64);
    let span = |start: usize| (start..start + needle.len()).collect::<Vec<_>>();

    if folded.starts_with(&needle) {
        return Some(Hit {
            score: 4000 - (n - m).min(200),
            indices: span(0),
        });
    }
    let mut from = 0;
    while let Some(pos) = find_from(&folded, &needle, from) {
        if is_boundary(&raw, pos) {
            return Some(Hit {
                score: 3000 - (pos as i64 * 2).min(200) - (n - m).min(200),
                indices: span(pos),
            });
        }
        from = pos + 1;
    }
    find_from(&folded, &needle, 0).map(|pos| Hit {
        score: 2000 - (pos as i64 * 2).min(200) - (n - m).min(200),
        indices: span(pos),
    })
}

fn score_token(row: &PickerRow, token: &str) -> Option<Hit> {
    let label = match_field(&row.label, token);
    let cat = match_field(&row.category, token).map(|h| h.score - 220);
    let id = match_field(&row.id, token).map(|h| h.score - 120);
    let score = [label.as_ref().map(|h| h.score), cat, id]
        .into_iter()
        .flatten()
        .max()?;
    Some(Hit {
        score,
        indices: label.map(|h| h.indices).unwrap_or_default(),
    })
}

fn score_row(row: &PickerRow, query: &str) -> Option<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return Some(Hit {
            score: 0,
            indices: Vec::new(),
        });
    }
    let direct = score_token(row, q);
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.len() == 1 {
        return direct;
    }
    let mut total = 0;
    let mut indices = Vec::new();
    for token in &tokens {
        let hit = score_token(row, token)?;
        total += hit.score;
        indices.extend(hit.indices);
    }
    let multi_score = (total as f64 / tokens.len() as f64).round() as i64 - 160;
    if let Some(d) = &direct
        && d.score >= multi_score
    {
        return direct;
    }
    indices.sort_unstable();
    indices.dedup();
    Some(Hit {
        score: multi_score,
        indices,
    })
}

fn label_indices(row: &PickerRow, query: &str) -> Vec<usize> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    score_row(row, q).map(|h| h.indices).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    #[test]
    fn theme_rows_list_all_themes_and_preselect_active() {
        let mut prefs = Prefs::default();
        prefs.set_theme("nord");
        let list = rows(PickerKind::Theme, "", &prefs);
        assert_eq!(list.len(), THEMES.len());
        let active_idx = initial_selected(&list);
        assert_eq!(list[active_idx].id, "nord");
        assert!(list[active_idx].active);
        assert_eq!(list.iter().filter(|r| r.active).count(), 1);
    }

    #[test]
    fn theme_filter_matches_name_category_multiword_and_accents() {
        let prefs = Prefs::default();

        // Category match: all 5 light themes.
        let light = rows(PickerKind::Theme, "light", &prefs);
        assert_eq!(light.len(), 5);
        assert!(light.iter().all(|r| r.category == "Light"));

        // Accent-folded match for Rosé Pine.
        let rose = rows(PickerKind::Theme, "rose", &prefs);
        assert_eq!(rose.len(), 1);
        assert_eq!(rose[0].id, "rose-pine");

        // Multi-word query across name + category.
        let tokyo_dark = rows(PickerKind::Theme, "tokyo dark", &prefs);
        assert_eq!(tokyo_dark.len(), 1);
        assert_eq!(tokyo_dark[0].id, "tokyo-night");

        // Unmatched query yields empty list.
        assert!(rows(PickerKind::Theme, "zzqx", &prefs).is_empty());
    }

    #[test]
    fn font_rows_categorize_curated_fonts_and_include_custom_font() {
        let mut prefs = Prefs::default();
        prefs.set_font("Charter");
        let list = rows(PickerKind::Font, "", &prefs);
        assert_eq!(list.len(), FONTS.len());
        assert_eq!(list[initial_selected(&list)].id, "Charter");
        assert_eq!(list[initial_selected(&list)].category, "Serif");

        // Category filter matches all serif fonts.
        let serifs = rows(PickerKind::Font, "serif", &prefs);
        let names: Vec<&str> = serifs.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(names, vec!["Newsreader", "New York", "Charter"]);

        // Mono filter matches all curated monospace fonts.
        let monos = rows(PickerKind::Font, "mono", &prefs);
        let mono_names: Vec<&str> = monos.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            mono_names,
            vec!["Paper Mono", "Geist Mono", "JetBrains Mono"]
        );

        // Custom font set via Settings > Other… appears and is pre-selected.
        prefs.set_font("Menlo");
        let with_custom = rows(PickerKind::Font, "", &prefs);
        assert_eq!(with_custom.len(), FONTS.len() + 1);
        assert_eq!(with_custom[initial_selected(&with_custom)].id, "Menlo");
        assert_eq!(
            with_custom[initial_selected(&with_custom)].category,
            "Custom"
        );
    }

    #[test]
    fn step_wraps_both_directions_and_handles_empty() {
        assert_eq!(step(0, 0, true), 0);
        assert_eq!(step(0, 0, false), 0);
        assert_eq!(step(5, 0, true), 1);
        assert_eq!(step(5, 4, true), 0);
        assert_eq!(step(5, 0, false), 4);
        assert_eq!(step(5, 2, false), 1);
        assert_eq!(step(3, 9, true), 0);
        assert_eq!(step(3, 9, false), 2);
    }
}
