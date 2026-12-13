//! The Lab guide card (`cards.define('lab-guide')`, `lab.ts:573-615`, `popovers.css #card`).
//!
//! Read-only reference card on the same `#card` shell as Keyboard Shortcuts: Proofread,
//! Mark and Trim sections of `.entry` rows, then a shield-check `.card-callout`.

use gpui::{prelude::*, *};

use super::overlay::{Frame, ui_scale};
use super::shortcuts::{CardShell, UI_FONT, card_shell};
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::lab::{GUIDE_CALLOUT, guide_sections};
use crate::panels::PanelCallback;
use crate::prefs::Prefs;

pub(crate) struct LabGuideProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub on_action: PanelCallback,
}

pub(crate) struct LabGuide {
    pub(crate) frame: Frame,
    pub(crate) scroll: ScrollHandle,
    pub(crate) props: Option<LabGuideProps>,
}

impl LabGuide {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("LabGuide", cx),
            scroll: ScrollHandle::new(),
            props: None,
        }
    }
}

impl Render for LabGuide {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = &self.props else { return div() };
        let pal = &p.palette;
        let scale = ui_scale(&p.prefs);
        let viewport = w.viewport_size();
        let width = (500.0 * scale.max(1.0))
            .min(f32::from(viewport.width) - 48.0)
            .max(0.0);
        let max_h = (f32::from(viewport.height) - 88.0).max(0.0);

        // `.card-body { gap: 13px; padding: 14px 18px 16px }`
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(13.0))
            .px(px(18.0))
            .pt(px(13.0))
            .pb(px(16.0));
        for (title, entries) in guide_sections() {
            let mut group = div()
                .flex()
                .flex_col()
                .rounded(px(10.0))
                .bg(pal.card_surface_hsla())
                .border_1()
                .border_color(pal.card_divider_hsla())
                .overflow_hidden();
            for (i, (label, about)) in entries.into_iter().enumerate() {
                group = group.child(entry(pal, label, about, scale, i > 0));
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .pl(px(4.0))
                            .font_family(UI_FONT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(10.5 * scale))
                            .line_height(px(10.5 * scale * 1.3))
                            .text_color(pal.dim_text_hsla())
                            .child(title.to_uppercase()),
                    )
                    .child(group),
            );
        }
        body = body.child(callout(pal, scale));

        card_shell(
            CardShell {
                frame: &self.frame,
                scroll: &self.scroll,
                ids: ["lab-guide-card", "lab-guide-close", "lab-guide-scroll"],
                title: "The Lab",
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

/// `.entry`: 13px/500 label over a 12px dim `.about`, divided by `--card-divider`.
fn entry(pal: &ThemePalette, label: String, about: &str, scale: f32, divided: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(12.0))
        .py(px(8.0))
        .when(divided, |d| {
            d.border_t_1().border_color(pal.card_divider_hsla())
        })
        .child(
            div()
                .font_family(UI_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.0 * scale))
                .line_height(px(13.0 * scale * 1.35))
                .text_color(pal.text_hsla())
                .child(label),
        )
        .child(
            div()
                .mt(px(2.0))
                .font_family(UI_FONT)
                .text_size(px(12.0 * scale))
                .line_height(px(12.0 * scale * 1.4))
                .text_color(pal.dim_text_hsla())
                .child(about.to_string()),
        )
}

/// `.card-callout`: accent-tinted box with the shield-check icon and `GUIDE_NOTE`.
fn callout(pal: &ThemePalette, scale: f32) -> Div {
    let icon = 15.0 * scale;
    let color = pal.accent_hsla();
    div()
        .flex()
        .items_start()
        .gap(px(9.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(hsla_hex_alpha(pal.accent, 0.24))
        .bg(hsla_hex_alpha(pal.accent, 0.08))
        .child(
            div().flex_none().mt(px(1.0)).size(px(icon)).child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| shield_check(bounds, color, window),
                )
                .size_full(),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(UI_FONT)
                .text_size(px(12.0 * scale))
                .line_height(px(12.0 * scale * 1.45))
                .text_color(pal.text_hsla())
                .child(GUIDE_CALLOUT),
        )
}

/// `.card-callout-icon` (viewBox 0 0 16 16, stroke 1.5, round caps and joins).
fn shield_check(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let k = f32::from(bounds.size.width.min(bounds.size.height)) / 16.0;
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let at = |x: f32, y: f32| point(px(ox + x * k), px(oy + y * k));
    let line = 1.5 * k;
    let stroke = || {
        PathBuilder::stroke(px(line)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: line,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }))
    };
    // M8 1.5 L13.2 3.6 V7.7 C13.2 10.9 10.9 13.4 8 14.5 C5.1 13.4 2.8 10.9 2.8 7.7 V3.6 L8 1.5 Z
    let mut shield = stroke();
    shield.move_to(at(8.0, 1.5));
    shield.line_to(at(13.2, 3.6));
    shield.line_to(at(13.2, 7.7));
    shield.cubic_bezier_to(at(8.0, 14.5), at(13.2, 10.9), at(10.9, 13.4));
    shield.cubic_bezier_to(at(2.8, 7.7), at(5.1, 13.4), at(2.8, 10.9));
    shield.line_to(at(2.8, 3.6));
    shield.close();
    // M5.7 8.1 L7.3 9.7 L10.5 6.4
    let mut check = stroke();
    check.move_to(at(5.7, 8.1));
    check.line_to(at(7.3, 9.7));
    check.line_to(at(10.5, 6.4));
    for pb in [shield, check] {
        match pb.build() {
            Ok(path) => window.paint_path(path, color),
            Err(err) => eprintln!("thoughtbox: failed to build lab guide icon: {err}"),
        }
    }
}
