//! Export / Source overlay entity (`web/src/features/sourceview.ts`, `popovers.css #source`).
//!
//! Three read-only previews of the piece without ghost text: syntax-tinted Markdown, plain
//! text, and a rich-text rendering. The footer shows the original's stats line and the
//! `Copy` / `Save as…` controls. Side effects stay with the window via [`PanelAction`].

use std::ops::Range;
use std::rc::Rc;

use editor::model::{Block, BlockKind, Run};
use gpui::{prelude::*, *};

use super::overlay::{Frame, backdrop_scrim, on_click, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette};
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use crate::state::{ExportFormat, SourceOverlayState};

#[cfg(feature = "test-support")]
use std::cell::RefCell;

const UI_FONT: &str = crate::design::keycap::UI_FONT;
const LINE: f32 = 1.72;
const SAVE_AS_BUTTON_LABEL: &str = "Save as…";

pub(crate) struct ExportProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub doc: Rc<editor::Editor>,
    pub state: SourceOverlayState,
    pub on_action: PanelCallback,
}

#[cfg(feature = "test-support")]
pub(crate) type ControlBounds = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub(crate) struct Export {
    pub(crate) frame: Frame,
    pub(crate) list: ListState,
    preview: Option<Rc<Preview>>,
    pub(crate) props: Option<ExportProps>,
    /// Window bounds of each header/footer control, keyed `source.tab.*`, `source.copy`,
    /// `source.export`; refreshed on every paint.
    #[cfg(feature = "test-support")]
    pub(crate) controls: ControlBounds,
}

impl Export {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("Source", cx),
            list: ListState::new(0, ListAlignment::Top, px(600.0)),
            preview: None,
            props: None,
            #[cfg(feature = "test-support")]
            controls: Rc::default(),
        }
    }

    /// The document to show: the copy already held while `live` has not changed, else a new one.
    pub fn doc_for(&self, live: &editor::Editor) -> Rc<editor::Editor> {
        match &self.props {
            Some(p) if doc_rev(&p.doc) == doc_rev(live) => Rc::clone(&p.doc),
            _ => Rc::new(live.clone_without_history()),
        }
    }

    /// Rows for the current props, rebuilt only when the text, tab, font or scale changed.
    fn preview(&mut self) -> Option<Rc<Preview>> {
        let p = self.props.as_ref()?;
        let key = PreviewKey {
            doc: doc_rev(&p.doc),
            format: p.state.format,
            font: p.prefs.font.clone(),
            scale: ui_scale(&p.prefs),
        };
        if let Some(held) = self.preview.as_ref().filter(|held| held.key == key) {
            return Some(held.clone());
        }
        let made = Rc::new(Preview {
            rows: preview_rows(&p.doc, key.format, &p.palette, key.scale),
            stats: stats(&p.doc, key.format),
            key,
        });
        let top = self.list.logical_scroll_top();
        self.list.reset(made.rows.len());
        self.list.scroll_to(top);
        self.preview = Some(made.clone());
        Some(made)
    }
}

fn doc_rev(doc: &editor::Editor) -> (u64, u64) {
    (doc.doc_id(), doc.content_rev())
}

#[derive(PartialEq)]
struct PreviewKey {
    doc: (u64, u64),
    format: ExportFormat,
    font: String,
    scale: f32,
}

/// The open tab, split into rows so that only the visible ones are laid out.
struct Preview {
    key: PreviewKey,
    rows: Vec<Row>,
    stats: String,
}

enum Row {
    Markdown {
        line: String,
        in_fence: bool,
    },
    Plain(String),
    /// Blocks that draw as one element, and the space above it.
    Rich {
        blocks: Range<usize>,
        gap: f32,
    },
    Empty,
}

// ---------------------------------------------------------------------------
// Text the overlay shows (`asMarkdown`, `asPlain`, `formatWords`)

fn as_markdown(doc: &editor::Editor) -> String {
    editor::format::plain_text(doc.blocks(), true, true, true)
}

fn as_plain(doc: &editor::Editor) -> String {
    editor::format::plain_text(doc.blocks(), true, false, false)
}

/// `n.toLocaleString('en-US')`.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

/// The footer line: `"N words, M bytes"` (Markdown), `"N words, M chars"` (Plain),
/// `"N words"` (Rich). Ghost text never counts.
pub(crate) fn stats(doc: &editor::Editor, format: ExportFormat) -> String {
    let plain = as_plain(doc);
    let words = plural(editor::text::count_words(&plain), "word", "words");
    match format {
        ExportFormat::Markdown => {
            format!("{words}, {} bytes", grouped(as_markdown(doc).len()))
        }
        ExportFormat::PlainText => {
            format!(
                "{words}, {}",
                plural(plain.chars().count(), "char", "chars")
            )
        }
        ExportFormat::RichText => words,
    }
}

// ---------------------------------------------------------------------------
// Markdown tinting (`renderMarkdownLine`, `appendInlineMarkdown`)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tok {
    Mark,
    Strong,
    Em,
    Quote,
}

/// Length of `open` + at least one byte that is not `stop` + `open`, starting at `at`.
fn delimited(text: &str, at: usize, open: &str, stop: char) -> Option<usize> {
    let rest = text.get(at..)?.strip_prefix(open)?;
    let inner = rest.find(stop).unwrap_or(rest.len());
    (inner > 0 && rest[inner..].starts_with(open)).then_some(open.len() * 2 + inner)
}

/// `/(\*\*[^*]+\*\*|\*[^*]+\*|`[^`]+`)/g`, leftmost match first.
fn inline_tokens(text: &str, base: usize, out: &mut Vec<(Range<usize>, Tok)>) {
    let mut at = 0;
    while at < text.len() {
        let hit = [
            ("**", '*', Tok::Strong),
            ("*", '*', Tok::Em),
            ("`", '`', Tok::Mark),
        ]
        .into_iter()
        .find_map(|(open, stop, tok)| {
            delimited(text, at, open, stop).map(|n| (open.len(), n, tok))
        });
        let Some((open, n, tok)) = hit else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let (s, e) = (base + at, base + at + n);
        out.push((s..s + open, Tok::Mark));
        if tok != Tok::Mark {
            out.push((s + open..e - open, tok));
        }
        out.push((e - open..e, Tok::Mark));
        at += n;
    }
}

fn prefix_len(line: &str) -> Option<(usize, Tok)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Some((hashes + 1, Tok::Strong));
    }
    if line.starts_with("> ") {
        return Some((2, Tok::Quote));
    }
    if line.starts_with("- ") {
        return Some((2, Tok::Mark));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && line[digits..].starts_with(". ")).then_some((digits + 2, Tok::Mark))
}

fn markdown_tokens(line: &str, in_fence: bool) -> Vec<(Range<usize>, Tok)> {
    if line.is_empty() {
        return Vec::new();
    }
    if in_fence || line.starts_with("```") {
        return vec![(0..line.len(), Tok::Mark)];
    }
    let mut out = Vec::new();
    match prefix_len(line) {
        Some((n, rest @ (Tok::Strong | Tok::Quote))) => {
            out.push((0..n, Tok::Mark));
            if n < line.len() {
                out.push((n..line.len(), rest));
            }
        }
        Some((n, _)) => {
            out.push((0..n, Tok::Mark));
            inline_tokens(&line[n..], n, &mut out);
        }
        None => inline_tokens(line, 0, &mut out),
    }
    out
}

fn tok_style(tok: Tok, palette: &ThemePalette) -> HighlightStyle {
    match tok {
        Tok::Mark | Tok::Quote => HighlightStyle {
            color: Some(palette.dim_text_hsla()),
            ..HighlightStyle::default()
        },
        Tok::Strong => HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        },
        Tok::Em => HighlightStyle {
            font_style: Some(FontStyle::Italic),
            ..HighlightStyle::default()
        },
    }
}

fn preview_rows(
    doc: &editor::Editor,
    format: ExportFormat,
    palette: &ThemePalette,
    scale: f32,
) -> Vec<Row> {
    match format {
        ExportFormat::Markdown => {
            let mut in_fence = false;
            as_markdown(doc)
                .split('\n')
                .map(|line| {
                    let row = Row::Markdown {
                        line: line.to_string(),
                        in_fence,
                    };
                    in_fence ^= line.starts_with("```");
                    row
                })
                .collect()
        }
        ExportFormat::PlainText => as_plain(doc)
            .split('\n')
            .map(|line| Row::Plain(line.to_string()))
            .collect(),
        ExportFormat::RichText => rich_rows(doc.blocks(), palette, scale),
    }
}

fn row_element(
    row: &Row,
    doc: &editor::Editor,
    palette: &ThemePalette,
    prefs: &Prefs,
    scale: f32,
) -> Div {
    let writing = |size: f32| {
        div()
            // `max-width: 62ch`, with a `ch` of about half an em in the writing face.
            .max_w(px(62.0 * size * 0.5))
            .font_family(crate::prefs::resolve_font_family(&prefs.font).to_string())
            .text_size(px(size))
            .line_height(px(size * LINE))
            .text_color(palette.text_hsla())
    };
    match row {
        Row::Markdown { line, in_fence } => {
            let size = 13.5 * scale;
            let highlights: Vec<_> = markdown_tokens(line, *in_fence)
                .into_iter()
                .map(|(r, t)| (r, tok_style(t, palette)))
                .collect();
            div()
                .font_family(MONO_FONT)
                .text_size(px(size))
                .line_height(px(size * LINE))
                .text_color(palette.text_hsla())
                .min_h(px(size * LINE))
                .child(StyledText::new(line.clone()).with_highlights(highlights))
        }
        Row::Plain(line) => {
            let size = 15.5 * scale;
            writing(size).min_h(px(size * LINE)).child(line.clone())
        }
        Row::Rich { blocks, gap } => writing(15.5 * scale).pt(px(*gap)).children(
            rich_elements(&doc.blocks()[blocks.clone()], palette, scale)
                .into_iter()
                .map(|(_, flow)| flow.el),
        ),
        Row::Empty => div()
            .font_family(UI_FONT)
            .text_size(px(13.5 * scale))
            .line_height(px(15.5 * scale * LINE))
            .text_color(palette.dim_text_hsla())
            .child("Nothing to export yet."),
    }
}

// ---------------------------------------------------------------------------
// Rich preview (`renderRichPreview`)

/// Styled inline runs: bold, italic and inline code (ghost runs never show).
fn styled_runs(runs: &[Run], palette: &ThemePalette) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut mono = Vec::new();
    for run in runs.iter().filter(|r| !r.ghost && !r.text.is_empty()) {
        let range = text.len()..text.len() + run.text.len();
        text.push_str(&run.text);
        let style = HighlightStyle {
            font_weight: run.bold.then_some(FontWeight(650.0)),
            font_style: run.italic.then_some(FontStyle::Italic),
            background_color: run.code.then(|| palette.keycap_bg_hsla()),
            ..HighlightStyle::default()
        };
        if style != HighlightStyle::default() {
            highlights.push((range.clone(), style));
        }
        if run.code {
            mono.push((range, SharedString::from(MONO_FONT)));
        }
    }
    StyledText::new(text)
        .with_highlights(highlights)
        .with_font_family_overrides(mono)
}

fn has_text(pieces: &[Run]) -> bool {
    pieces.iter().any(|p| !p.text.is_empty())
}

/// One top-level element with its CSS vertical margins (collapsed against neighbours).
struct Flow {
    el: Div,
    top: f32,
    bottom: f32,
}

/// Each element with the blocks it draws.
fn rich_elements(
    blocks: &[Block],
    palette: &ThemePalette,
    scale: f32,
) -> Vec<(Range<usize>, Flow)> {
    let em = 15.5 * scale;
    let mut out: Vec<Flow> = Vec::new();
    let mut ranges = Vec::new();
    let mut i = 0;
    let run_of = |i: &mut usize, kind: BlockKind| {
        let start = *i;
        while *i < blocks.len() && blocks[*i].kind == kind {
            *i += 1;
        }
        &blocks[start..*i]
    };
    while i < blocks.len() {
        let kind = blocks[i].kind;
        let first = i;
        match kind {
            BlockKind::Blank => i += 1,
            BlockKind::Code => {
                let lines: Vec<String> = run_of(&mut i, kind)
                    .iter()
                    .filter_map(|b| {
                        let raw: String = b
                            .runs
                            .iter()
                            .filter(|r| !r.ghost)
                            .map(|r| r.text.as_str())
                            .collect();
                        (b.runs.is_empty() || !raw.is_empty()).then_some(raw)
                    })
                    .collect();
                if lines.iter().any(|l| !l.is_empty()) {
                    let size = 13.0 * scale;
                    out.push(Flow {
                        el: div()
                            .px(px(14.0))
                            .py(px(12.0))
                            .rounded(px(8.0))
                            .bg(palette.card_surface_hsla())
                            .border_1()
                            .border_color(palette.card_divider_hsla())
                            .font_family(MONO_FONT)
                            .text_size(px(size))
                            .line_height(px(size * 1.6))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(lines.join("\n")),
                        top: 1.1 * em,
                        bottom: 1.1 * em,
                    });
                }
            }
            BlockKind::Quote => {
                let paras: Vec<_> = run_of(&mut i, kind)
                    .iter()
                    .map(|b| editor::format::block_pieces(b, true))
                    .filter(|p| has_text(p))
                    .collect();
                if !paras.is_empty() {
                    let last = paras.len() - 1;
                    let mut quote = div()
                        .pl(px(15.0))
                        .py(px(1.0))
                        .border_l_2()
                        .border_color(palette.accent_hsla())
                        .text_color(palette.dim_text_hsla())
                        .flex()
                        .flex_col();
                    for (n, p) in paras.iter().enumerate() {
                        quote = quote.child(
                            div()
                                .when(n < last, |d| d.mb(px(0.5 * em)))
                                .child(styled_runs(p, palette)),
                        );
                    }
                    out.push(Flow {
                        el: quote,
                        top: 1.1 * em,
                        bottom: 1.1 * em,
                    });
                }
            }
            BlockKind::Ul | BlockKind::Ol => {
                let items: Vec<_> = run_of(&mut i, kind)
                    .iter()
                    .map(|b| editor::format::block_pieces(b, true))
                    .filter(|p| has_text(p))
                    .collect();
                if !items.is_empty() {
                    let mut list = div().flex().flex_col().gap(px(0.3 * em));
                    for (n, item) in items.iter().enumerate() {
                        let marker = if kind == BlockKind::Ul {
                            "•".to_string()
                        } else {
                            format!("{}.", n + 1)
                        };
                        list = list.child(
                            div()
                                .flex()
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(1.4 * em))
                                        .pr(px(0.4 * em))
                                        .flex()
                                        .justify_end()
                                        .child(marker),
                                )
                                .child(div().flex_1().min_w_0().child(styled_runs(item, palette))),
                        );
                    }
                    out.push(Flow {
                        el: list,
                        top: 0.9 * em,
                        bottom: 0.9 * em,
                    });
                }
            }
            BlockKind::Task(_) => {
                let mut items: Vec<(bool, Vec<Run>)> = Vec::new();
                while i < blocks.len() {
                    let BlockKind::Task(checked) = blocks[i].kind else {
                        break;
                    };
                    let pieces = editor::format::block_pieces(&blocks[i], true);
                    i += 1;
                    if has_text(&pieces) {
                        items.push((checked, pieces));
                    }
                }
                if !items.is_empty() {
                    let box_sz = (13.0 * scale).round();
                    let mut list = div().flex().flex_col().gap(px(0.35 * em));
                    for (checked, item) in &items {
                        let glyph = if *checked {
                            div()
                                .size(px(box_sz))
                                .rounded(px(3.0))
                                .bg(palette.accent_hsla())
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(box_sz * 0.72))
                                .font_weight(FontWeight::BOLD)
                                .text_color(palette.bg_hsla())
                                .child("✓")
                        } else {
                            div()
                                .size(px(box_sz))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(crate::chrome::hsla_hex_alpha(palette.text, 0.36))
                        };
                        let body = div()
                            .flex_1()
                            .min_w_0()
                            .when(*checked, |d| {
                                d.text_color(crate::chrome::hsla_hex_alpha(palette.text, 0.48))
                                    .line_through()
                            })
                            .child(styled_runs(item, palette));
                        list = list.child(
                            div()
                                .flex()
                                .items_start()
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(1.5 * em))
                                        .pt(px((em * LINE - box_sz) * 0.5))
                                        .flex()
                                        .justify_center()
                                        .child(glyph),
                                )
                                .child(body),
                        );
                    }
                    out.push(Flow {
                        el: list,
                        top: 0.9 * em,
                        bottom: 0.9 * em,
                    });
                }
            }
            BlockKind::H(level) => {
                let pieces = editor::format::block_pieces(&blocks[i], true);
                i += 1;
                if has_text(&pieces) {
                    let size = match level.clamp(1, 3) {
                        1 => 22.0,
                        2 => 18.5,
                        _ => 16.0,
                    } * scale;
                    out.push(Flow {
                        el: div()
                            .font_family(UI_FONT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(size))
                            .line_height(px(size * 1.28))
                            .text_color(palette.text_hsla())
                            .child(styled_runs(&pieces, palette)),
                        top: 1.6 * size,
                        bottom: 0.45 * size,
                    });
                }
            }
            BlockKind::TableHeader | BlockKind::TableRow => {
                let start = i;
                while i < blocks.len() && blocks[i].kind.is_table() {
                    i += 1;
                }
                let table_rows = &blocks[start..i];
                let aligns = editor::table::table_aligns_at(blocks, start);
                let ncols = aligns.len().max(1);
                let border = crate::chrome::hsla_hex_alpha(
                    palette.text,
                    if palette.dark { 0.14 } else { 0.16 },
                );
                let inner_border = crate::chrome::hsla_hex_alpha(
                    palette.text,
                    if palette.dark { 0.08 } else { 0.10 },
                );
                let header_bg = crate::chrome::hsla_hex_alpha(
                    palette.text,
                    if palette.dark { 0.055 } else { 0.045 },
                );
                let cell_fs = (em * 0.86).clamp(11.5, 15.0);
                let mut grid = div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .text_size(px(cell_fs))
                    .line_height(px(cell_fs * 1.48));
                for (ri, row) in table_rows.iter().enumerate() {
                    let is_hdr = ri == 0;
                    let pieces = editor::format::block_pieces(row, true);
                    let mut cells = editor::table::cell_runs_of(&pieces);
                    cells.resize_with(ncols, Vec::new);
                    let mut tr = div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .when(is_hdr, |d| {
                            d.bg(header_bg)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.heading_hsla())
                        })
                        .when(ri > 0, |d| {
                            d.border_t_1()
                                .border_color(if ri == 1 { border } else { inner_border })
                        });
                    for (ci, cell_runs) in cells.iter().enumerate() {
                        let align = aligns.get(ci).copied().unwrap_or_default();
                        let mut td = div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.0))
                            .py(px(6.0))
                            .when(ci > 0, |d| d.border_l_1().border_color(inner_border))
                            .when(align == editor::TableAlign::Center, |d| {
                                d.flex().justify_center()
                            })
                            .when(align == editor::TableAlign::Right, |d| {
                                d.flex().justify_end()
                            });
                        if has_text(cell_runs) {
                            td = td.child(styled_runs(cell_runs, palette));
                        }
                        tr = tr.child(td);
                    }
                    grid = grid.child(tr);
                }
                out.push(Flow {
                    el: grid,
                    top: 1.0 * em,
                    bottom: 1.0 * em,
                });
            }
            BlockKind::P => {
                let pieces = editor::format::block_pieces(&blocks[i], true);
                i += 1;
                if has_text(&pieces) {
                    out.push(Flow {
                        el: div().child(styled_runs(&pieces, palette)),
                        top: 0.0,
                        bottom: 0.95 * em,
                    });
                }
            }
        }
        if ranges.len() < out.len() {
            ranges.push(first..i);
        }
    }
    ranges.into_iter().zip(out).collect()
}

/// First child loses its top margin; neighbours collapse to the larger one.
fn rich_rows(blocks: &[Block], palette: &ThemePalette, scale: f32) -> Vec<Row> {
    let mut prev_bottom: Option<f32> = None;
    let rows: Vec<Row> = rich_elements(blocks, palette, scale)
        .into_iter()
        .map(|(blocks, flow)| {
            let gap = prev_bottom.map_or(0.0, |b| b.max(flow.top));
            prev_bottom = Some(flow.bottom);
            Row::Rich { blocks, gap }
        })
        .collect();
    if rows.is_empty() {
        vec![Row::Empty]
    } else {
        rows
    }
}

// ---------------------------------------------------------------------------
// Rendering

#[cfg(feature = "test-support")]
fn measure(controls: &ControlBounds, id: &'static str) -> impl IntoElement {
    let controls = controls.clone();
    canvas(
        move |bounds, _, _| {
            let mut list = controls.borrow_mut();
            list.retain(|(k, _)| k != id);
            list.push((id.to_string(), bounds));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

impl Render for Export {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shown) = self.preview() else {
            return div();
        };
        let Some(p) = &self.props else { return div() };
        let ExportProps {
            palette,
            prefs,
            doc,
            state,
            on_action,
        } = p;
        let scale = ui_scale(prefs);
        let text = palette.text_hsla();
        let dim = palette.dim_text_hsla();
        let row_lit = palette.row_lit_hsla();

        let mut tabs = div().flex().items_stretch().gap(px(22.0));
        for (fmt, label, cmd, id) in [
            (
                ExportFormat::Markdown,
                "Markdown",
                "source.format.markdown",
                "source.tab.markdown",
            ),
            (
                ExportFormat::PlainText,
                "Plain Text",
                "source.format.plain",
                "source.tab.plain",
            ),
            (
                ExportFormat::RichText,
                "Rich Text",
                "source.format.rich",
                "source.tab.rich",
            ),
        ] {
            let active = state.format == fmt;
            let tab = div()
                .relative()
                .flex()
                .items_center()
                .font_family(UI_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.0 * scale))
                .line_height(px(13.0 * scale))
                .text_color(if active { text } else { dim })
                .hover(move |s| s.text_color(text))
                .child(label)
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-1.0))
                            .h(px(1.5))
                            .rounded(px(1.0))
                            .bg(palette.accent_hsla()),
                    )
                });
            #[cfg(feature = "test-support")]
            let tab = tab.child(measure(&self.controls, id));
            #[cfg(not(feature = "test-support"))]
            let _measured_in_tests_only = id;
            tabs = tabs.child(on_click(
                tab,
                PanelAction::RunCommand(cmd.to_string()),
                on_action,
            ));
        }

        let mut head_right = div().flex().items_center().gap(px(10.0));
        if state.trimmed {
            head_right = head_right.child(
                div()
                    .font_family(UI_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(11.5 * scale))
                    .text_color(palette.lab_hsla())
                    .child("Trimmed"),
            );
        }
        let close_cb = std::sync::Arc::clone(on_action);
        head_right = head_right.child(
            crate::design::keycap::esc_button("export-close", palette, scale).on_mouse_down(
                MouseButton::Left,
                move |_, window, cx| {
                    cx.stop_propagation();
                    close_cb(PanelAction::CloseOverlays, window, cx);
                },
            ),
        );

        let head = div()
            .flex_none()
            .h(px(48.0 * scale))
            .pl(px(28.0))
            .pr(px(20.0))
            .border_b_1()
            .border_color(palette.card_divider_hsla())
            .flex()
            .items_stretch()
            .justify_between()
            .gap(px(12.0))
            .child(tabs)
            .child(head_right);

        let stats_line = shown.stats.clone();
        let preview = {
            let (doc, palette, prefs) = (Rc::clone(doc), *palette, prefs.clone());
            let last = shown.rows.len().saturating_sub(1);
            list(self.list.clone(), move |ix, _, _| {
                let Some(row) = shown.rows.get(ix) else {
                    return div().into_any_element();
                };
                div()
                    .w_full()
                    .px(px(40.0))
                    .when(ix == 0, |d| d.pt(px(28.0)))
                    .when(ix == last, |d| d.pb(px(34.0)))
                    .child(row_element(row, &doc, &palette, &prefs, scale))
                    .into_any_element()
            })
            .size_full()
        };

        let button = |label: &'static str, pad: f32, filled: bool, done: bool| {
            div()
                .relative()
                .px(px(pad))
                .py(px(7.0))
                .rounded(px(7.0))
                .when(filled, |d| d.bg(palette.keycap_bg_hsla()))
                .font_family(UI_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.0 * scale))
                .line_height(px(13.0 * scale))
                .text_color(if done { palette.accent_hsla() } else { text })
                .hover(move |s| s.bg(row_lit))
                .child(label)
        };
        let copy = button(
            if state.copied { "Copied" } else { "Copy" },
            12.0,
            false,
            state.copied,
        );
        let export = button(SAVE_AS_BUTTON_LABEL, 14.0, true, false);
        #[cfg(feature = "test-support")]
        let copy = copy.child(measure(&self.controls, "source.copy"));
        #[cfg(feature = "test-support")]
        let export = export.child(measure(&self.controls, "source.export"));

        let foot = div()
            .flex_none()
            .h(px(50.0 * scale))
            .pl(px(28.0))
            .pr(px(20.0))
            .border_t_1()
            .border_color(palette.card_divider_hsla())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .font_family(UI_FONT)
                    .text_size(px(12.0 * scale))
                    .text_color(dim)
                    .child(stats_line),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(on_click(copy, PanelAction::ExportCopy, on_action))
                    .child(on_click(export, PanelAction::ExportSave, on_action)),
            );

        // `transform: scale(0.97)` -> `none` while the 180 ms entrance runs; zeroed under reduced motion.
        let viewport = w.viewport_size();
        let grow = self.frame.scale(0.97, cx);
        let full_w = px(760.0).min((viewport.width - px(48.0)).max(px(0.0)));
        let full_h = (viewport.height - px(140.0)).max(px(0.0));
        let width = full_w * grow;
        let inset_y = px(70.0) + (full_h - full_h * grow) / 2.0;

        let card = div()
            .absolute()
            .left((viewport.width - width) / 2.0)
            .top(inset_y)
            .bottom(inset_y)
            .w(width)
            .rounded(px(12.0))
            .bg(palette.popover_hsla())
            .border_1()
            .border_color(palette.popover_edge_hsla())
            .shadow(vec![BoxShadow {
                color: palette.shadow_deep_hsla(),
                offset: point(px(0.0), px(20.0)),
                blur_radius: px(56.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .id("source-preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .cursor_text()
                    .child(preview),
            )
            .child(foot);

        self.frame
            .wrap(backdrop_scrim(on_action).child(stop_clicks(card)), w, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    fn doc(md: &str) -> editor::Editor {
        editor::Editor::decode(md)
    }

    #[test]
    fn save_button_uses_save_as_label() {
        assert_eq!(SAVE_AS_BUTTON_LABEL, "Save as…");
    }

    #[test]
    fn stats_follow_the_original_format() {
        let d = doc("# Title\n\nOne two three.");
        assert_eq!(stats(&d, ExportFormat::RichText), "4 words");
        assert!(stats(&d, ExportFormat::Markdown).ends_with(" bytes"));
        assert!(stats(&d, ExportFormat::PlainText).ends_with(" chars"));
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(plural(1, "word", "words"), "1 word");
    }

    #[test]
    fn heading_marker_is_dim_and_text_strong() {
        let t = markdown_tokens("# Write it", false);
        assert_eq!(t, vec![(0..2, Tok::Mark), (2..10, Tok::Strong)]);
    }

    #[test]
    fn inline_marks_split_like_the_regex() {
        let t = markdown_tokens("a **b** *c* `d`", false);
        assert_eq!(
            t,
            vec![
                (2..4, Tok::Mark),
                (4..5, Tok::Strong),
                (5..7, Tok::Mark),
                (8..9, Tok::Mark),
                (9..10, Tok::Em),
                (10..11, Tok::Mark),
                (12..13, Tok::Mark),
                (14..15, Tok::Mark),
            ]
        );
        assert_eq!(markdown_tokens("``` rust", false), vec![(0..8, Tok::Mark)]);
        assert_eq!(markdown_tokens("12. x", false), vec![(0..4, Tok::Mark)]);
    }
}
