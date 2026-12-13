//! Share popover entity (`web/src/features/share.ts`, `popovers.css #sharemenu`).
//!
//! Rows: Twitter always, Threads / LinkedIn / Obsidian when turned on in prefs, a divider,
//! then `Export…`. Platform rows are disabled while the piece has no text. Icons are the
//! original's SVG paths, painted on a canvas.

use gpui::{prelude::*, *};
#[cfg(feature = "test-support")]
use std::{cell::RefCell, rc::Rc};

use super::overlay::{Frame, backdrop_scrim, on_click, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::keycap;
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use crate::share::{ShareMenuItem, SharePlatform, XShareSummary, menu_items};
use crate::state::ShareRow;

pub(crate) const TWITTER_THREAD_ROW_ID: &str = "twitter-thread";

#[cfg(feature = "test-support")]
pub(crate) type ControlBounds = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub(crate) struct ShareProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub rows: Vec<ShareRow>,
    pub x_notice: Option<String>,
    pub selected: usize,
    pub on_action: PanelCallback,
}

pub(crate) struct Share {
    pub(crate) frame: Frame,
    pub(crate) props: Option<ShareProps>,
    #[cfg(feature = "test-support")]
    pub(crate) controls: ControlBounds,
}

impl Share {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("Share", cx),
            props: None,
            #[cfg(feature = "test-support")]
            controls: Rc::default(),
        }
    }
}

fn command_and_label(item: ShareMenuItem) -> (&'static str, &'static str) {
    match item {
        ShareMenuItem::Platform(p) => (p.command(), p.label()),
        ShareMenuItem::Obsidian => ("export.obsidian", "Obsidian"),
        ShareMenuItem::Export => ("source", "Export…"),
    }
}

/// The rows the popover shows, in order. When the piece exceeds X's direct web-intent
/// limit, the Twitter row switches to `Copy & Open X (⌘V)` and adds `Copy as Thread (N posts)`
/// so long writing never opens a broken blank X dialog.
pub(crate) fn rows(prefs: &Prefs, x_summary: &XShareSummary) -> Vec<ShareRow> {
    let has_text = x_summary.has_text();
    let x_over_limit = has_text && !x_summary.fits_intent;
    let mut out = Vec::new();
    for item in menu_items(
        prefs.share_threads,
        prefs.share_linkedin,
        prefs.share_obsidian,
    ) {
        let (command, default_label) = command_and_label(item);
        let label = if item == ShareMenuItem::Platform(SharePlatform::Twitter) && x_over_limit {
            "Copy & Open X (\u{2318}V)".to_string()
        } else {
            default_label.to_string()
        };
        out.push(ShareRow {
            id: item.id().to_string(),
            label,
            keys: prefs
                .keybindings
                .keys_for(command)
                .into_iter()
                .next()
                .unwrap_or_default(),
            enabled: item == ShareMenuItem::Export || has_text,
        });
        if item == ShareMenuItem::Platform(SharePlatform::Twitter)
            && x_over_limit
            && x_summary.thread_posts > 1
        {
            out.push(ShareRow {
                id: TWITTER_THREAD_ROW_ID.to_string(),
                label: format!("Copy as Thread ({} posts)", x_summary.thread_posts),
                keys: String::new(),
                enabled: true,
            });
        }
    }
    out
}

fn row_action(row: &ShareRow) -> PanelAction {
    if row.id == ShareMenuItem::Export.id() {
        PanelAction::RunCommand("source".to_string())
    } else {
        PanelAction::ShareTo(row.id.clone())
    }
}

// ---------------------------------------------------------------------------
// Icons (`platformIcon`)

const TWITTER_BIRD_PATH: &str = "M23.953 4.57a10 10 0 0 1-2.825.775 4.958 4.958 0 0 0 2.163-2.723c-.951.555-2.005.959-3.127 1.184a4.92 4.92 0 0 0-8.384 4.482C7.69 8.095 4.067 6.13 1.64 3.162a4.822 4.822 0 0 0-.666 2.475c0 1.71.87 3.213 2.188 4.096a4.904 4.904 0 0 1-2.228-.616v.06a4.923 4.923 0 0 0 3.946 4.827 4.996 4.996 0 0 1-2.212.085 4.936 4.936 0 0 0 4.604 3.417 9.867 9.867 0 0 1-6.102 2.105c-.39 0-.779-.023-1.17-.067a13.995 13.995 0 0 0 7.557 2.209c9.053 0 13.998-7.496 13.998-13.985 0-.21 0-.42-.015-.63A9.935 9.935 0 0 0 24 4.59z";

const THREADS_PATH: &str = "M12.186 24h-.007c-3.581-.024-6.334-1.205-8.184-3.509C2.35 18.44 1.5 15.586 1.472 12.01v-.017c.03-3.579.879-6.43 2.525-8.482C5.845 1.205 8.6.024 12.18 0h.014c2.746.02 5.043.725 6.826 2.098 1.677 1.29 2.858 3.13 3.509 5.467l-2.04.569c-1.104-3.96-3.898-5.984-8.304-6.015-2.91.022-5.11.936-6.54 2.717C4.307 6.504 3.616 8.914 3.589 12c.027 3.086.718 5.496 2.057 7.164 1.43 1.783 3.631 2.698 6.54 2.717 2.623-.02 4.358-.631 5.8-2.045 1.647-1.613 1.618-3.593 1.09-4.798-.31-.71-.873-1.3-1.634-1.75-.192 1.352-.622 2.446-1.284 3.272-.886 1.102-2.14 1.704-3.73 1.79-1.202.065-2.361-.218-3.259-.801-1.063-.689-1.685-1.74-1.752-2.964-.065-1.19.408-2.285 1.33-3.082.88-.76 2.119-1.207 3.583-1.291a13.853 13.853 0 0 1 3.02.142c-.126-.742-.375-1.332-.75-1.757-.513-.586-1.308-.883-2.359-.89h-.029c-.844 0-1.992.232-2.721 1.32l-1.757-1.18c.98-1.454 2.568-2.256 4.478-2.256h.044c3.194.02 5.097 1.975 5.287 5.388.108.046.216.094.321.142 1.49.7 2.58 1.761 3.154 3.07.797 1.82.871 4.79-1.548 7.158-1.85 1.81-4.094 2.628-7.277 2.65Zm1.003-11.69c-.242 0-.487.007-.739.021-1.836.103-2.98.946-2.916 2.143.067 1.256 1.452 1.839 2.784 1.767 1.224-.065 2.818-.543 3.086-3.71a10.5 10.5 0 0 0-2.215-.221z";

const OBSIDIAN_GEM_PATH: &str = "M15.4 2.1L8.9 5.5L5.2 13.7L9.9 21.8L17.4 19.6L19.1 10.2L15.4 2.1Z";
const OBSIDIAN_FACETS_PATH: &str =
    "M8.9 5.5L13.1 12.1L9.9 21.8M13.1 12.1L19.1 10.2M15.4 2.1L13.1 12.1";
const EXPORT_ARROW_PATH: &str = "M0 -6.8V2.2M-3.4 -1.2L0 2.2L3.4 -1.2";
const EXPORT_TRAY_PATH: &str = "M-6.6 2.8V5.2A1.6 1.6 0 0 0 -5 6.8H5A1.6 1.6 0 0 0 6.6 5.2V2.8";
const LINKEDIN_RECT_PATH: &str = "M-4.94 -7.59H4.94A2.65 2.65 0 0 1 7.59 -4.94V4.94A2.65 2.65 0 0 1 4.94 7.59H-4.94A2.65 2.65 0 0 1 -7.59 4.94V-4.94A2.65 2.65 0 0 1 -4.94 -7.59Z";
const LINKEDIN_DOT_PATH: &str = "M-2.77 -3.72A.8 .8 0 1 1 -4.37 -3.72A.8 .8 0 1 1 -2.77 -3.72Z";
const LINKEDIN_LETTERS_PATH: &str =
    "M-3.58 -1.07V3.65M-.24 -1.07V3.65M-.24 1.06A2.13 2.13 0 0 1 4.02 1.06V3.65";
const THREAD_TOP_DOT_PATH: &str = "M-3.9 -4.2A1.6 1.6 0 1 1 -7.1 -4.2A1.6 1.6 0 1 1 -3.9 -4.2Z";
const THREAD_BOT_DOT_PATH: &str = "M-3.9 4.2A1.6 1.6 0 1 1 -7.1 4.2A1.6 1.6 0 1 1 -3.9 4.2Z";
const THREAD_STEM_PATH: &str = "M-5.5 -1.4V1.4";
const THREAD_LINES_PATH: &str = "M-1.2 -5.0H6.6M-1.2 -2.2H4.2M-1.2 3.0H6.6M-1.2 5.8H3.4";

/// `stroke-width: 1.72` in viewBox units.
const ICON_STROKE: f32 = 1.72;

#[derive(Clone, Copy)]
enum Paint {
    Solid,
    Line,
}

/// Paths of one icon in its viewBox: `(min, size, [(d, paint)])`.
fn icon(id: &str) -> (f32, f32, &'static [(&'static str, Paint)]) {
    match id {
        "twitter" => (0.0, 24.0, &[(TWITTER_BIRD_PATH, Paint::Solid)]),
        TWITTER_THREAD_ROW_ID => (
            -10.0,
            20.0,
            &[
                (THREAD_TOP_DOT_PATH, Paint::Solid),
                (THREAD_BOT_DOT_PATH, Paint::Solid),
                (THREAD_STEM_PATH, Paint::Line),
                (THREAD_LINES_PATH, Paint::Line),
            ],
        ),
        "threads" => (0.0, 24.0, &[(THREADS_PATH, Paint::Solid)]),
        "obsidian" => (
            0.0,
            24.0,
            &[
                (OBSIDIAN_GEM_PATH, Paint::Line),
                (OBSIDIAN_FACETS_PATH, Paint::Line),
            ],
        ),
        "export" => (
            -10.0,
            20.0,
            &[
                (EXPORT_ARROW_PATH, Paint::Line),
                (EXPORT_TRAY_PATH, Paint::Line),
            ],
        ),
        _ => (
            -10.0,
            20.0,
            &[
                (LINKEDIN_RECT_PATH, Paint::Line),
                (LINKEDIN_DOT_PATH, Paint::Solid),
                (LINKEDIN_LETTERS_PATH, Paint::Line),
            ],
        ),
    }
}

fn paint_icon(id: &str, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let (min, size, parts) = icon(id);
    let k = f32::from(bounds.size.width.min(bounds.size.height)) / size;
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let map = |x: f32, y: f32| point(px(ox + (x - min) * k), px(oy + (y - min) * k));
    for (d, paint) in parts {
        let mut pb = match paint {
            Paint::Solid => PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            })),
            Paint::Line => PathBuilder::stroke(px(ICON_STROKE * k)).with_style(PathStyle::Stroke(
                StrokeOptions {
                    line_width: ICON_STROKE * k,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                },
            )),
        };
        svg_path(d, &mut pb, &map, k);
        match pb.build() {
            Ok(path) => window.paint_path(path, color),
            Err(err) => eprintln!("thoughtbox: failed to build share icon path: {err}"),
        }
    }
}

/// One token of SVG path data: a command letter or a number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SvgToken {
    Command(char),
    Number(f32),
}

/// Numbers of an SVG path `d`, after its command letters are split off.
fn svg_tokens(d: &str) -> Vec<SvgToken> {
    let mut out = Vec::new();
    let b = d.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            out.push(SvgToken::Command(c));
            i += 1;
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            let start = i;
            let mut dot = c == '.';
            i += 1;
            while i < b.len() {
                let n = b[i] as char;
                if n.is_ascii_digit() {
                    i += 1;
                } else if n == '.' && !dot {
                    dot = true;
                    i += 1;
                } else if (n == 'e' || n == 'E') && i + 1 < b.len() {
                    i += if matches!(b[i + 1], b'-' | b'+') {
                        2
                    } else {
                        1
                    };
                } else {
                    break;
                }
            }
            match d[start..i].parse::<f32>() {
                Ok(v) => out.push(SvgToken::Number(v)),
                // Icon paths are built-in constants; a lone sign or dot is not a number.
                Err(err) => eprintln!("thoughtbox: skipped SVG number {:?}: {err}", &d[start..i]),
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Adds SVG path data `d` to `pb`. Supports `M L H V C S Q A Z`, absolute and relative.
fn svg_path(d: &str, pb: &mut PathBuilder, map: &dyn Fn(f32, f32) -> Point<Pixels>, k: f32) {
    let tokens = svg_tokens(d);
    let mut at = 0;
    let (mut cx, mut cy, mut sx, mut sy) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut cmd = 'M';
    let num = |at: &mut usize| -> Option<f32> {
        match tokens.get(*at) {
            Some(SvgToken::Number(v)) => {
                *at += 1;
                Some(*v)
            }
            _ => None,
        }
    };
    while at < tokens.len() {
        if let SvgToken::Command(c) = tokens[at] {
            cmd = c;
            at += 1;
            if matches!(c, 'Z' | 'z') {
                pb.close();
                (cx, cy) = (sx, sy);
                last_ctrl = None;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let (bx, by) = if rel { (cx, cy) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => {
                let (Some(x), Some(y)) = (num(&mut at), num(&mut at)) else {
                    break;
                };
                (cx, cy) = (bx + x, by + y);
                (sx, sy) = (cx, cy);
                pb.move_to(map(cx, cy));
                cmd = if rel { 'l' } else { 'L' };
                last_ctrl = None;
            }
            'L' => {
                let (Some(x), Some(y)) = (num(&mut at), num(&mut at)) else {
                    break;
                };
                (cx, cy) = (bx + x, by + y);
                pb.line_to(map(cx, cy));
                last_ctrl = None;
            }
            'H' => {
                let Some(x) = num(&mut at) else { break };
                cx = bx + x;
                pb.line_to(map(cx, cy));
                last_ctrl = None;
            }
            'V' => {
                let Some(y) = num(&mut at) else { break };
                cy = by + y;
                pb.line_to(map(cx, cy));
                last_ctrl = None;
            }
            'C' | 'S' => {
                let (x1, y1) = if cmd.eq_ignore_ascii_case(&'C') {
                    let (Some(x), Some(y)) = (num(&mut at), num(&mut at)) else {
                        break;
                    };
                    (bx + x, by + y)
                } else {
                    last_ctrl.map_or((cx, cy), |(lx, ly)| (2.0 * cx - lx, 2.0 * cy - ly))
                };
                let (Some(x2), Some(y2), Some(x), Some(y)) =
                    (num(&mut at), num(&mut at), num(&mut at), num(&mut at))
                else {
                    break;
                };
                let (x2, y2, x, y) = (bx + x2, by + y2, bx + x, by + y);
                pb.cubic_bezier_to(map(x, y), map(x1, y1), map(x2, y2));
                (cx, cy) = (x, y);
                last_ctrl = Some((x2, y2));
            }
            'Q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) =
                    (num(&mut at), num(&mut at), num(&mut at), num(&mut at))
                else {
                    break;
                };
                pb.curve_to(map(bx + x, by + y), map(bx + x1, by + y1));
                (cx, cy) = (bx + x, by + y);
                last_ctrl = None;
            }
            'A' => {
                // The original icons always separate arc flags with spaces.
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    num(&mut at),
                    num(&mut at),
                    num(&mut at),
                    num(&mut at),
                    num(&mut at),
                    num(&mut at),
                    num(&mut at),
                ) else {
                    break;
                };
                let (large, sweep) = (large != 0.0, sweep != 0.0);
                (cx, cy) = (bx + x, by + y);
                pb.arc_to(
                    point(px(rx * k), px(ry * k)),
                    px(rot),
                    large,
                    sweep,
                    map(cx, cy),
                );
                last_ctrl = None;
            }
            _ => break,
        }
    }
}

fn icon_view(id: String, color: Hsla, size: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint_icon(&id, bounds, color, window),
    )
    .flex_none()
    .w(px(size))
    .h(px(size))
}

#[cfg(feature = "test-support")]
fn measure(controls: &ControlBounds, id: String) -> impl IntoElement {
    let controls = controls.clone();
    canvas(
        move |bounds, _, _| {
            let mut list = controls.borrow_mut();
            list.retain(|(k, _)| k != &id);
            list.push((id.clone(), bounds));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

// ---------------------------------------------------------------------------
// Rendering

impl Render for Share {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = &self.props else { return div() };
        let ShareProps {
            palette,
            prefs,
            rows,
            x_notice,
            selected,
            on_action,
        } = p;
        let scale = ui_scale(prefs);
        let row_lit = palette.row_lit_hsla();
        let off_text = hsla_hex_alpha(palette.text, 0.3);
        let off_keys = hsla_hex_alpha(palette.text, 0.18);

        let row_el = |i: usize, row: &ShareRow| {
            let current = i == *selected && row.enabled;
            let (text, icon_color, keys_color) = if !row.enabled {
                (off_text, off_text, off_keys)
            } else if current {
                (
                    palette.text_hsla(),
                    palette.text_hsla(),
                    palette.dim_text_hsla(),
                )
            } else {
                (
                    palette.text_hsla(),
                    palette.lit_icon_hsla(),
                    palette.dim_text_hsla(),
                )
            };
            let el = div()
                .relative()
                .h(px(32.0 * scale))
                .px(px(10.0))
                .rounded(px(8.0))
                .when(current, |d| d.bg(row_lit))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .font_family(MONO_FONT)
                .text_size(px(13.0 * scale))
                .line_height(px(32.0 * scale))
                .text_color(text)
                .whitespace_nowrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .min_w_0()
                        .child(icon_view(row.id.clone(), icon_color, 15.0 * scale))
                        .child(row.label.clone()),
                )
                .when(!row.keys.is_empty(), |d| {
                    d.child(keycap::inline(&row.keys, keys_color, 12.0 * scale))
                });
            #[cfg(feature = "test-support")]
            let el = el.child(measure(&self.controls, format!("share.row.{}", row.id)));
            if row.enabled {
                on_click(el.hover(move |s| s.bg(row_lit)), row_action(row), on_action)
            } else {
                el
            }
        };

        let mut menu = div().flex().flex_col();
        if let Some(notice) = x_notice {
            menu = menu
                .child(
                    div()
                        .px(px(10.0))
                        .pt(px(5.0))
                        .pb(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            div()
                                .flex_none()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(palette.review_hsla()),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0 * scale))
                                .line_height(px(15.0 * scale))
                                .text_color(palette.dim_text_hsla())
                                .whitespace_nowrap()
                                .child(notice.clone()),
                        ),
                )
                .child(
                    div()
                        .mb(px(4.0))
                        .mx(px(6.0))
                        .h(px(1.0))
                        .bg(palette.card_divider_hsla()),
                );
        }
        let export_at = rows.iter().position(|r| r.id == ShareMenuItem::Export.id());
        for (i, row) in rows.iter().enumerate() {
            if Some(i) == export_at {
                menu = menu.child(
                    div()
                        .my(px(4.0))
                        .mx(px(6.0))
                        .h(px(1.0))
                        .bg(palette.card_divider_hsla()),
                );
            }
            menu = menu.child(row_el(i, row));
        }

        // Entrance/exit: `translateY(6px)` -> none (`popovers.css #sharemenu`),
        // zeroed when reduced motion is enabled.
        let lift = self.frame.offset(6.0, cx);
        let pop = div()
            .absolute()
            .left(px(16.0))
            .bottom(px(52.0 - lift))
            .min_w(px(216.0 * scale.max(1.0)))
            .max_w((w.viewport_size().width - px(32.0)).max(px(0.0)))
            .p(px(5.0))
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(vec![BoxShadow {
                color: palette.shadow_deep_hsla(),
                offset: point(px(0.0), px(14.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .child(menu);

        let layer = if self.frame.exiting {
            div().absolute().inset_0().child(pop)
        } else {
            backdrop_scrim(on_action).child(stop_clicks(pop))
        };
        self.frame.wrap(layer, w, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use crate::share::SharePlatform;
    use core::prelude::v1::test;

    fn ids(r: &[ShareRow]) -> Vec<&str> {
        r.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn defaults_show_twitter_and_export_only() {
        let short = crate::share::x_share_summary("Short calm note.");
        let r = rows(&Prefs::default(), &short);
        assert_eq!(ids(&r), ["twitter", "export"]);
        assert_eq!(r[0].label, "Twitter");
        assert_eq!(r[0].keys, "Ctrl+Shift+P");
        assert_eq!(r[1].label, "Export…");
        assert_eq!(r[1].keys, "Ctrl+U");
        assert!(r.iter().all(|r| r.enabled));
    }

    #[test]
    fn over_limit_doc_shows_copy_and_thread_actions() {
        let long = crate::share::x_share_summary(&"Calm writing takes time. ".repeat(40));
        assert!(!long.fits_intent);
        assert!(long.thread_posts > 1);
        let r = rows(&Prefs::default(), &long);
        assert_eq!(ids(&r), ["twitter", "twitter-thread", "export"]);
        assert_eq!(r[0].label, "Copy & Open X (\u{2318}V)");
        assert_eq!(r[0].keys, "Ctrl+Shift+P");
        assert_eq!(
            r[1].label,
            format!("Copy as Thread ({} posts)", long.thread_posts)
        );
        assert_eq!(row_action(&r[0]), PanelAction::ShareTo("twitter".into()));
        assert_eq!(
            row_action(&r[1]),
            PanelAction::ShareTo("twitter-thread".into())
        );

        // Single-post oversized URL omits the thread row (only Copy & Open X).
        let single_over = XShareSummary {
            weighted_chars: 220,
            fits_intent: false,
            thread_posts: 1,
        };
        let r2 = rows(&Prefs::default(), &single_over);
        assert_eq!(ids(&r2), ["twitter", "export"]);
        assert_eq!(r2[0].label, "Copy & Open X (\u{2318}V)");
    }

    #[test]
    fn prefs_reveal_rows_and_empty_doc_disables_platforms() {
        let prefs = Prefs {
            share_threads: true,
            share_linkedin: true,
            share_obsidian: true,
            ..Prefs::default()
        };
        let empty = crate::share::x_share_summary("");
        let r = rows(&prefs, &empty);
        assert_eq!(
            ids(&r),
            ["twitter", "threads", "linkedin", "obsidian", "export"]
        );
        assert_eq!(
            r.iter().map(|r| r.enabled).collect::<Vec<_>>(),
            [false, false, false, false, true]
        );
        assert_eq!(row_action(&r[4]), PanelAction::RunCommand("source".into()));
        assert_eq!(row_action(&r[1]), PanelAction::ShareTo("threads".into()));
        assert_eq!(
            SharePlatform::parse(&r[2].id),
            Some(SharePlatform::LinkedIn)
        );
    }

    #[test]
    fn svg_numbers_split_like_a_browser() {
        let t = svg_tokens("M1.5.5-2e1a1 1 0 0 1-2.8.7z");
        assert_eq!(
            t,
            vec![
                SvgToken::Command('M'),
                SvgToken::Number(1.5),
                SvgToken::Number(0.5),
                SvgToken::Number(-20.0),
                SvgToken::Command('a'),
                SvgToken::Number(1.0),
                SvgToken::Number(1.0),
                SvgToken::Number(0.0),
                SvgToken::Number(0.0),
                SvgToken::Number(1.0),
                SvgToken::Number(-2.8),
                SvgToken::Number(0.7),
                SvgToken::Command('z'),
            ]
        );
    }
}
