use super::*;
use crate::chrome::{ThemePalette, hsla_hex, hsla_hex_alpha};
use editor::{LineKind, Scope, VimMode};

const KAPPA: f32 = 0.552_284_8;

fn add_circle_px(pb: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
    let k = r * KAPPA;
    pb.move_to(point(px(cx + r), px(cy)));
    pb.cubic_bezier_to(
        point(px(cx), px(cy + r)),
        point(px(cx + r), px(cy + k)),
        point(px(cx + k), px(cy + r)),
    );
    pb.cubic_bezier_to(
        point(px(cx - r), px(cy)),
        point(px(cx - k), px(cy + r)),
        point(px(cx - r), px(cy + k)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy - r)),
        point(px(cx - r), px(cy - k)),
        point(px(cx - k), px(cy - r)),
    );
    pb.cubic_bezier_to(
        point(px(cx + r), px(cy)),
        point(px(cx + k), px(cy - r)),
        point(px(cx + r), px(cy - k)),
    );
    pb.close();
}

fn paint_alt_dots(
    w: &mut Window,
    center_x: f32,
    y: f32,
    variants: usize,
    active: usize,
    active_color: Hsla,
    ring_color: Hsla,
) {
    let count = variants.min(8);
    if count <= 1 {
        return;
    }
    let radius = 1.65_f32;
    let spacing = 5.2_f32;
    let total_w = (count.saturating_sub(1) as f32) * spacing;
    let start_x = center_x - total_w * 0.5;
    for idx in 0..count {
        let cx = start_x + (idx as f32) * spacing;
        if idx == active {
            let mut pb = PathBuilder::fill();
            add_circle_px(&mut pb, cx, y, radius);
            if let Ok(path) = pb.build() {
                w.paint_path(path, active_color);
            }
        } else {
            let mut pb = PathBuilder::stroke(px(0.65));
            add_circle_px(&mut pb, cx, y, radius);
            if let Ok(path) = pb.build() {
                w.paint_path(path, ring_color);
            }
        }
    }
}

fn paint_scan_beam(x: f32, width: f32, beam_y: f32, lab_hex: u32, w: &mut Window) {
    // Layered crimson scan halo + crisp bright core line matching 25a-scan-beam.png.
    let layers: &[(f32, f32)] = &[
        (34.0, 0.06),
        (22.0, 0.12),
        (12.0, 0.22),
        (6.0, 0.40),
        (2.0, 0.88),
    ];
    for &(h, alpha) in layers {
        w.paint_quad(fill(
            Bounds::new(point(px(x), px(beam_y - h * 0.5)), size(px(width), px(h))),
            hsla_hex_alpha(lab_hex, alpha),
        ));
    }
}

fn paint_scroll_fade(b: Bounds<Pixels>, bg_hex: u32, w: &mut Window) {
    let solid_h = 53.0_f32;
    let fade_h = 43.0_f32; // 53..96px
    let steps = 16usize;
    let x = b.origin.x;
    let width = b.size.width;
    let top_y = f32::from(b.origin.y);
    let bottom_y = f32::from(b.origin.y + b.size.height);

    // Top solid + fade
    w.paint_quad(fill(
        Bounds::new(point(x, px(top_y)), size(width, px(solid_h))),
        hsla_hex(bg_hex),
    ));
    let step_h = fade_h / (steps as f32);
    for i in 0..steps {
        let t = (i as f32 + 0.5) / (steps as f32);
        let alpha = 1.0 - t;
        w.paint_quad(fill(
            Bounds::new(
                point(x, px(top_y + solid_h + (i as f32) * step_h)),
                size(width, px(step_h + 0.5)),
            ),
            hsla_hex_alpha(bg_hex, alpha),
        ));
    }

    // Bottom fade + solid
    w.paint_quad(fill(
        Bounds::new(point(x, px(bottom_y - solid_h)), size(width, px(solid_h))),
        hsla_hex(bg_hex),
    ));
    for i in 0..steps {
        let t = (i as f32 + 0.5) / (steps as f32);
        let alpha = t;
        w.paint_quad(fill(
            Bounds::new(
                point(x, px(bottom_y - solid_h - fade_h + (i as f32) * step_h)),
                size(width, px(step_h + 0.5)),
            ),
            hsla_hex_alpha(bg_hex, alpha),
        ));
    }
}

pub fn fonts(cx: &mut App) {
    let fonts: &[&'static [u8]] = &[
        include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
        include_bytes!("../assets/fonts/Caveat-Variable.ttf"),
    ];
    cx.text_system()
        .add_fonts(
            fonts
                .iter()
                .map(|f| std::borrow::Cow::Borrowed(*f))
                .collect(),
        )
        .expect("load writing fonts");
}

fn lab_cut_at(suggestions: &[studio::Suggestion], at: usize) -> Option<&studio::Suggestion> {
    suggestions
        .iter()
        .find(|s| s.range.start <= at && at < s.range.end)
}

impl Page {
    pub fn paint(&mut self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        let palette: ThemePalette = chrome::palette_from_theme(self.prefs.current_theme());
        let left_inset = if self.panel_open {
            self.prefs.sidebar_width
        } else {
            0.0
        };
        let right_inset = if self.review_open {
            self.prefs.review_width()
        } else if self.overflow_open {
            self.prefs.sidebar_width
        } else {
            0.0
        };
        let viewport_w = (f32::from(b.size.width) - left_inset - right_inset).max(240.0);
        let available = (viewport_w - chrome::GUTTER_WIDTH * 2.0).max(32.0);
        let width = self.prefs.column_width(available).max(32.0);
        let x = b.origin.x + px(left_inset + (viewport_w - width) * 0.5);
        let mut y = b.origin.y + b.size.height * 0.18 + px(0.85 - self.offset);

        let selection = self.doc.selection();
        let spans = self.doc.spans();
        let groups = self.doc.alternatives();
        let show_alts = !self.read && self.alternates_on;
        let vim_mode = self.doc.vim_mode();
        let block_caret = matches!(vim_mode, VimMode::Normal);

        let mut span = 0;
        let base = font(self.prefs.font.clone());
        let body_lh = self.prefs.line_height();
        let text_hsla = palette.text_hsla();
        let heading_hsla = palette.heading_hsla();
        let accent_hsla = palette.accent_hsla();
        let selection_bg = palette.selection_hsla();
        let word_line_color = hsla_hex_alpha(palette.accent, prefs::strength::WORD_LINE);
        let sentence_line_color =
            hsla_hex_alpha(palette.sentence_dot, prefs::strength::SENTENCE_LINE);
        let lab_color = hsla_hex(palette.lab);
        let lab_wash = hsla_hex_alpha(palette.lab, prefs::strength::LAB_WASH);
        let review_wash = hsla_hex_alpha(palette.review, 0.14);
        let review_wash_active = hsla_hex_alpha(palette.review, 0.26);
        let review_line = hsla_hex_alpha(palette.review, 0.62);
        let review_line_active = hsla_hex_alpha(palette.review, 0.95);
        let review_bar = hsla_hex_alpha(palette.review, 0.58);
        let review_bar_active = hsla_hex_alpha(palette.review, 0.94);

        // Compute byte ranges of open/active review anchors for inline highlight painting.
        let review_spans: Vec<(Range<usize>, bool)> = if !self.read {
            let doc_text = self.doc.text();
            self.cached_reviews
                .iter()
                .filter(|r| {
                    r.status == control::review::Status::Open
                        || self.cached_active_review.as_deref() == Some(r.id.as_str())
                })
                .filter_map(|r| {
                    let quote = &r.anchor.as_ref()?.quote;
                    if quote.is_empty() {
                        return None;
                    }
                    let pos = doc_text.find(quote.as_str())?;
                    let active = self.cached_active_review.as_deref() == Some(r.id.as_str());
                    Some((pos..pos + quote.len(), active))
                })
                .collect()
        } else {
            Vec::new()
        };

        self.rows.clear();
        for block in self.doc.lines() {
            let start = block.range.start;
            let text = &self.doc.text()[block.range.clone()];
            let level = match block.kind {
                LineKind::Heading(n) => n,
                _ => 0,
            };
            let is_quote = matches!(block.kind, LineKind::Quote);
            let is_code = matches!(block.kind, LineKind::Code);
            let indent = match block.kind {
                LineKind::Quote => 18.0,
                LineKind::Bullet | LineKind::Numbered(_) => 24.0,
                LineKind::Code => 12.0,
                _ => 0.0,
            };
            let scale = match level {
                1 => 1.5,
                2 => 1.25,
                3 => 1.1,
                0 => 1.0,
                _ => 1.02,
            };
            let fs = self.prefs.font_size * scale;
            let height = px(if level == 0 {
                body_lh
            } else {
                (fs * match level {
                    1 => 1.32,
                    2 => 1.38,
                    3 => 1.45,
                    _ => 1.55,
                })
                .floor()
            });

            let mut runs: Vec<TextRun> = Vec::new();
            for (i, ch) in text.char_indices() {
                let at = i + start;
                let mut face = base.clone();
                let mut color: Hsla = if level > 0 {
                    face.weight = FontWeight::BOLD;
                    heading_hsla
                } else {
                    text_hsla
                };
                if is_code {
                    face.family = chrome::MONO_FONT.into();
                }
                if is_quote {
                    face.style = FontStyle::Italic;
                }

                while spans.get(span).is_some_and(|s| s.range.end <= at) {
                    span += 1;
                }

                let mut underline_color: Option<Hsla> = None;
                let mut has_underline = self.mark.as_ref().is_some_and(|r| r.contains(&at));
                let mut strikethrough: Option<StrikethroughStyle> = None;
                let mut bg_color: Option<Hsla> = None;

                if let Some(s) = spans.get(span).filter(|s| s.range.contains(&at)) {
                    if s.bold {
                        face.weight = FontWeight::BOLD;
                    }
                    if s.italic {
                        face.style = FontStyle::Italic;
                    }
                    if s.code {
                        face.family = chrome::MONO_FONT.into();
                    }
                    if s.href.is_some() {
                        color = accent_hsla;
                        has_underline = true;
                        underline_color = Some(accent_hsla);
                    }
                    if s.ghost {
                        color = color.opacity(0.32);
                    }
                    if s.underline {
                        has_underline = true;
                    }
                }

                // Word and sentence alternative marks (underline + variant dots) are
                // painted after line layout so dots center cleanly under each span.

                if let Some((_, is_active)) = review_spans
                    .iter()
                    .find(|(r, _)| r.start <= at && at < r.end)
                {
                    bg_color = Some(if *is_active {
                        review_wash_active
                    } else {
                        review_wash
                    });
                    has_underline = true;
                    underline_color = Some(if *is_active {
                        review_line_active
                    } else {
                        review_line
                    });
                }

                if self.lab_open
                    && let Some(sug) = lab_cut_at(&self.lab_suggestions, at)
                {
                    if sug.replacement.is_empty() {
                        color = color.opacity(0.32);
                        bg_color = Some(lab_wash);
                        strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.0),
                            color: Some(lab_color),
                        });
                    } else {
                        has_underline = true;
                        underline_color = Some(lab_color);
                        bg_color = Some(lab_wash);
                    }
                }

                if selection.contains(&at) {
                    bg_color = Some(selection_bg);
                }

                let underline = has_underline.then_some(UnderlineStyle {
                    thickness: px(1.5),
                    color: underline_color,
                    ..Default::default()
                });

                let run = TextRun {
                    len: ch.len_utf8(),
                    font: face,
                    color,
                    background_color: bg_color,
                    underline,
                    strikethrough,
                };
                if let Some(last) = runs.last_mut()
                    && last.font == run.font
                    && last.color == run.color
                    && last.background_color == run.background_color
                    && last.underline == run.underline
                    && last.strikethrough == run.strikethrough
                {
                    last.len += run.len;
                } else {
                    runs.push(run);
                }
            }

            if runs.is_empty() {
                runs.push(TextRun {
                    len: 1,
                    font: base.clone(),
                    color: text_hsla,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }

            let content = if text.is_empty() { " " } else { text };
            let line_x = x + px(indent);
            let wrap_width = (width - indent).max(32.0);
            let lines = w
                .text_system()
                .shape_text(
                    content.to_owned().into(),
                    px(fs),
                    &runs,
                    Some(px(wrap_width)),
                    None,
                )
                .expect("shape paragraph");

            let block_top = y;
            let mut block_height = px(0.0);
            let has_para_alt = show_alts
                && block
                    .group
                    .as_deref()
                    .is_some_and(|id| self.doc.groups().multi(Some(id)));

            for (idx, line) in lines.into_iter().enumerate() {
                let origin = point(line_x, y);
                let sz = line.size(height).height;
                y += sz;
                block_height += sz;

                if y > b.top() && origin.y < b.bottom() {
                    if is_code {
                        w.paint_quad(fill(
                            Bounds::new(point(x, origin.y), size(px(width), sz)),
                            hsla_hex(palette.panel),
                        ));
                    }
                    if idx == 0 {
                        match block.kind {
                            LineKind::Bullet => {
                                let dot = Bounds::new(
                                    point(x + px(8.0), origin.y + height * 0.45),
                                    size(px(4.5), px(4.5)),
                                );
                                w.paint_quad(fill(dot, hsla_hex(palette.dim_text)));
                            }
                            LineKind::Numbered(n) => {
                                let label = format!("{n}.");
                                let marker_run = TextRun {
                                    len: label.len(),
                                    font: base.clone(),
                                    color: hsla_hex(palette.dim_text),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                };
                                if let Ok(shaped) = w.text_system().shape_text(
                                    label.into(),
                                    px(fs * 0.85),
                                    &[marker_run],
                                    None,
                                    None,
                                ) && let Some(first) = shaped.into_iter().next()
                                {
                                    let _ = first.paint(
                                        point(x, origin.y),
                                        height,
                                        TextAlign::Left,
                                        None,
                                        w,
                                        cx,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }

                    line.paint_background(origin, height, TextAlign::Left, None, w, cx)
                        .expect("selection");
                    line.paint(origin, height, TextAlign::Left, None, w, cx)
                        .expect("paragraph");

                    // Draw signature Thought Box alternative underlines + variant dots.
                    if show_alts {
                        let block_end = start + text.len();
                        for g in &groups {
                            if matches!(g.scope, Scope::Paragraph)
                                || g.range.end <= start
                                || g.range.start >= block_end
                            {
                                continue;
                            }
                            let lo = g.range.start.saturating_sub(start).min(text.len());
                            let hi = g.range.end.saturating_sub(start).min(text.len());
                            if let (Some(p0), Some(p1)) = (
                                line.position_for_index(lo, height),
                                line.position_for_index(hi, height),
                            ) && (f32::from(p0.y) - f32::from(p1.y)).abs() < 2.0
                                && p1.x > p0.x
                            {
                                let x0 = f32::from(origin.x + p0.x);
                                let x1 = f32::from(origin.x + p1.x);
                                let y_factor = if level > 0 { 0.92 } else { 0.80 };
                                let baseline_y =
                                    f32::from(origin.y + p0.y) + f32::from(height) * y_factor;
                                let (line_col, dot_col, stroke_w) = match g.scope {
                                    Scope::Word => (word_line_color, accent_hsla, 1.3_f32),
                                    Scope::Sentence => (
                                        sentence_line_color,
                                        hsla_hex(palette.sentence_dot),
                                        1.2_f32,
                                    ),
                                    Scope::Paragraph => continue,
                                };
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(px(x0), px(baseline_y)),
                                        size(px(x1 - x0), px(stroke_w)),
                                    ),
                                    line_col,
                                ));
                                paint_alt_dots(
                                    w,
                                    (x0 + x1) * 0.5,
                                    baseline_y + 4.8,
                                    g.variants,
                                    g.active,
                                    dot_col,
                                    hsla_hex(palette.ring),
                                );
                            }
                        }
                    }

                    if self.caret
                        && selection.is_empty()
                        && (start..=start + text.len()).contains(&selection.start)
                        && let Some(p) = line.position_for_index(selection.start - start, height)
                    {
                        let caret_h = px(fs * 1.25);
                        let caret_y = origin.y + p.y + (height - caret_h) * 0.5;
                        if block_caret {
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(origin.x + p.x, caret_y),
                                    size(px(fs * 0.6), caret_h),
                                ),
                                hsla_hex_alpha(palette.accent, prefs::strength::BLOCK_CARET),
                            ));
                        } else {
                            w.paint_quad(fill(
                                Bounds::new(point(origin.x + p.x, caret_y), size(px(2.0), caret_h)),
                                text_hsla,
                            ));
                        }
                    }
                }
                self.rows.push(Row {
                    start,
                    origin,
                    height,
                    line,
                });
            }

            if block_top + block_height > b.top() && block_top < b.bottom() {
                if is_quote {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(x + px(4.0), block_top + px(4.0)),
                            size(px(3.0), (block_height - px(8.0)).max(px(4.0))),
                        ),
                        hsla_hex(palette.edge),
                    ));
                }
                if has_para_alt {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(x - px(14.0), block_top + px(4.0)),
                            size(px(2.0), (block_height - px(8.0)).max(px(4.0))),
                        ),
                        hsla_hex(palette.paragraph_bar),
                    ));
                }
                if let Some((_, is_active)) = review_spans
                    .iter()
                    .find(|(r, _)| r.start < start + text.len() && start < r.end)
                {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(x - px(10.0), block_top + px(4.0)),
                            size(px(2.5), (block_height - px(8.0)).max(px(4.0))),
                        ),
                        if *is_active {
                            review_bar_active
                        } else {
                            review_bar
                        },
                    ));
                }
            }
        }
        if self.lab_scanning {
            let beam_y = f32::from(b.origin.y + b.size.height * 0.52);
            paint_scan_beam(f32::from(x), width, beam_y, palette.lab, w);
        }
        // Paint top & bottom scroll fade masks matching editor.css (0..53px solid, 53..96px fade)
        // when opaque; in translucent vibrancy mode keep window backdrop transparent.
        if !self.prefs.translucent {
            paint_scroll_fade(b, palette.bg, w);
        }
        self.limit = (f32::from(y - b.origin.y - b.size.height * 0.55) + self.offset).max(0.0);
    }
}
