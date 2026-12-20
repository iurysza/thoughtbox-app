//! Command Palette entity (`web/src/features/palette.ts`, `web/src/keys/palette.ts`,
//! `web/styles/popovers.css #palette`).
//!
//! The view renders a ranked snapshot passed in [`PaletteProps`]; the pure ranking functions
//! below port the original's tiered prefix / boundary / substring / fuzzy scoring and its
//! recently-run ordering so the shell and the snapshot agree on row order.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use editor::Editor;
use gpui::{prelude::*, *};

use super::DrawerVisibility;
use super::overlay::{Frame, backdrop_scrim, stop_clicks, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::keycap;
use crate::panels::{PanelAction, PanelCallback, command_group};
use crate::prefs::{DEFAULT_COMMANDS, Prefs};
use crate::state::{LabPhase, PaletteRow};
use crate::text_field::TextField;

/// `keys/catalog.ts` `GLOBAL_GROUP_ORDER`.
pub(crate) const GROUP_ORDER: &[&str] = &[
    "Writing",
    "Alternatives",
    "Review",
    "Overflow & Lens",
    "View",
    "File",
    "Window & App",
    "Other",
];

/// Commands hidden from the Command Palette itself.
const EXCLUDED: &[&str] = &["palette"];

/// `recordRecent` default limit.
const RECENT_LIMIT: usize = 8;

/// Render data pushed by the shell before each frame while the palette is open.
pub(crate) struct PaletteProps {
    pub palette: ThemePalette,
    pub prefs: Prefs,
    pub query: String,
    pub rows: Vec<PaletteRow>,
    /// `CommandPaletteState::selected_index`.
    pub selected: usize,
    /// Query input; styled and owned by the shell, placed here.
    pub field: Entity<TextField>,
    pub on_action: PanelCallback,
}

pub(crate) struct Palette {
    pub(crate) frame: Frame,
    pub(crate) scroll: ScrollHandle,
    pub(crate) props: Option<PaletteProps>,
    /// Selection painted last frame; a change not caused by hover scrolls it into view.
    last_selected: Option<usize>,
    /// Row the pointer last picked, so hover never drags the list around.
    hover_pick: Rc<Cell<Option<usize>>>,
    /// Last pointer position; rows scrolling under a still pointer must not steal the selection.
    pointer: Rc<Cell<Option<Point<Pixels>>>>,
}

impl Palette {
    pub fn new(cx: &mut App) -> Self {
        Self {
            frame: Frame::new("Palette", cx),
            scroll: ScrollHandle::new(),
            props: None,
            last_selected: None,
            hover_pick: Rc::default(),
            pointer: Rc::default(),
        }
    }

    fn sync_scroll(&mut self) {
        let Some(selected) = self.props.as_ref().map(|p| p.selected) else {
            self.last_selected = None;
            self.hover_pick.set(None);
            self.pointer.set(None);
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

impl Render for Palette {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_scroll();
        let Some(p) = &self.props else { return div() };
        let scale = ui_scale(&p.prefs);
        let pal = &p.palette;
        let viewport = w.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);

        // `top: min(18vh, 140px)`, `width: min(560px, 100vw - 32px)`.
        // CSS `#palette .list` uses default `content-box`, so `max-height: 360px` plus
        // `padding: 6px` yields `372px` outer height in border-box (Taffy/GPUI).
        let top = (vh * 0.18).min(140.0);
        let width = 560.0_f32.min(vw - 32.0).max(0.0);
        let list_max = 372.0_f32.min(vh - top - 76.0).max(0.0);
        // Entrance: `translateY(-6px) scale(0.97)` -> none, skipped under reduced motion.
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
            .child(div().flex_1().min_w_0().child(p.field.clone()))
            .child(keycap::esc_button("palette-esc", pal, scale).on_mouse_down(
                MouseButton::Left,
                move |_, window, cx| {
                    cx.stop_propagation();
                    esc_cb(PanelAction::CloseOverlays, window, cx);
                },
            ));

        let mut list = div()
            .id("palette-list")
            .max_h(px(list_max))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(6.0))
            .flex()
            .flex_col();

        if p.rows.is_empty() {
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
                    .child("No matching commands"),
            );
        } else {
            let selected = p.selected.min(p.rows.len() - 1);
            for (idx, item) in p.rows.iter().enumerate() {
                list = list.child(self.row(p, idx, item, idx == selected, scale));
            }
        }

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
                    .child(crate::design::scroll::bar(
                        "palette-scroll",
                        &self.scroll,
                        4.0,
                    )),
            );

        self.frame
            .wrap(backdrop_scrim(&p.on_action).child(stop_clicks(card)), w, cx)
    }
}

impl Palette {
    fn row(
        &self,
        p: &PaletteProps,
        idx: usize,
        item: &PaletteRow,
        current: bool,
        scale: f32,
    ) -> Stateful<Div> {
        let pal = &p.palette;
        let off_text = hsla_hex_alpha(pal.text, 0.3);
        let off_keys = hsla_hex_alpha(pal.text, 0.18);
        let (text, mark, dim) = if item.enabled {
            (pal.text_hsla(), pal.accent_hsla(), pal.dim_text_hsla())
        } else {
            (off_text, off_text, off_keys)
        };

        let highlights = byte_runs(&item.label, &label_indices(item, &p.query))
            .into_iter()
            .map(|r| {
                (
                    r,
                    HighlightStyle {
                        color: Some(mark),
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                )
            });
        let label = StyledText::new(item.label.clone()).with_highlights(highlights);

        let mut row = div()
            .id(("palette-row", idx))
            .flex()
            .items_center()
            .gap(px(10.0))
            .min_h(px(33.5 * scale))
            .px(px(10.0))
            .py(px(4.5))
            .rounded(px(8.0))
            .when(current && item.enabled, |d| d.bg(pal.row_lit_hsla()))
            .font_family(MONO_FONT)
            .text_size(px(13.0 * scale))
            .line_height(px(20.0 * scale))
            .text_color(text)
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .flex_none()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .when(item.enabled, |d| d.bg(hsla_hex_alpha(pal.text, 0.06)))
                    .text_size(px(11.0 * scale))
                    .line_height(px(17.0 * scale))
                    .text_color(dim)
                    .whitespace_nowrap()
                    .child(item.group.clone()),
            )
            .when(!item.keys.is_empty(), |d| {
                d.child(if item.enabled {
                    keycap::pill(&item.keys, pal, scale)
                } else {
                    keycap::pill_muted(&item.keys, pal, scale)
                })
            });

        if !item.enabled {
            return row.cursor_default();
        }

        let (pointer, pick) = (self.pointer.clone(), self.hover_pick.clone());
        let hover_cb = Arc::clone(&p.on_action);
        let selected = p.selected;
        row = row.on_mouse_move(move |ev, window, cx| {
            if pointer.replace(Some(ev.position)) == Some(ev.position) || idx == selected {
                return;
            }
            pick.set(Some(idx));
            hover_cb(PanelAction::HoverPaletteRow(idx), window, cx);
        });

        let run_cb = Arc::clone(&p.on_action);
        let command = item.command.clone();
        row.cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                run_cb(PanelAction::RunCommand(command.clone()), window, cx);
            })
    }
}

/// `#palette { box-shadow: 0 20px 56px var(--shadow-deep) }`.
pub(crate) fn popover_shadow(pal: &ThemePalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: pal.shadow_deep_hsla(),
        offset: point(px(0.0), px(20.0)),
        blur_radius: px(56.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Converts sorted char indices into merged byte ranges of `text`.
pub(crate) fn byte_runs(text: &str, indices: &[usize]) -> Vec<Range<usize>> {
    let offsets: Vec<(usize, usize)> = text
        .char_indices()
        .map(|(b, c)| (b, b + c.len_utf8()))
        .collect();
    let mut out: Vec<Range<usize>> = Vec::new();
    for &i in indices {
        let Some(&(start, end)) = offsets.get(i) else {
            continue;
        };
        match out.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => out.push(start..end),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Rows, availability and navigation (pure)
// ---------------------------------------------------------------------------

/// Whether a command can run now (`web/src/features/*.ts` `commands.can`).
pub(crate) fn command_enabled(
    command: &str,
    doc: &Editor,
    review_count: usize,
    lab: &LabPhase,
    overflow_drawer: DrawerVisibility,
) -> bool {
    let has_sel = !doc.selection().is_empty();
    match command {
        "bold" | "italic" | "underline" | "code" | "link" | "heading.1" | "heading.2"
        | "heading.3" | "codeblock" | "quote" | "list.bullet" | "list.number" | "stash" => has_sel,
        "ghost" => doc.ghost_will_revive().is_some(),
        "paste.plain" => doc.vim_mode() != editor::VimMode::Normal,
        "alternatives.next" | "alternatives.previous" => !doc.alternatives().is_empty() && has_sel,
        "review.next" | "review.previous" | "review.apply" | "review.resolve" => review_count > 0,
        "use" => overflow_drawer.is_visible(),
        "lab.apply" | "lab.walk" => lab.is_open(),
        "post" => {
            let plain = editor::format::plain_text(doc.blocks(), true, false, false);
            !plain.trim().is_empty()
        }
        _ => true,
    }
}

/// Ranked palette rows (`buildPaletteItems` + `filterPaletteItems`).
pub(crate) fn rows(
    query: &str,
    prefs: &Prefs,
    doc: &Editor,
    review_count: usize,
    lab: &LabPhase,
    overflow_drawer: DrawerVisibility,
    recent: &[String],
) -> Vec<PaletteRow> {
    let mut items: Vec<(PaletteRow, Vec<String>)> = Vec::new();
    for group in GROUP_ORDER {
        for def in DEFAULT_COMMANDS {
            if EXCLUDED.contains(&def.command) || command_group(def.command) != *group {
                continue;
            }
            let enabled = command_enabled(def.command, doc, review_count, lab, overflow_drawer);
            if def.command.starts_with("lab.") && !enabled {
                continue;
            }
            let all_keys = prefs.keybindings.keys_for(def.command);
            let row = PaletteRow {
                command: def.command.to_string(),
                label: def.label.to_string(),
                group: (*group).to_string(),
                keys: keycap::primary_chord(&prefs.keybindings, def.command).unwrap_or_default(),
                enabled,
            };
            items.push((row, all_keys));
        }
    }
    filter(items, query, recent)
}

fn filter(
    items: Vec<(PaletteRow, Vec<String>)>,
    query: &str,
    recent: &[String],
) -> Vec<PaletteRow> {
    let recent_rank = |cmd: &str| recent.iter().position(|c| c == cmd);
    let q = query.trim();
    // (row, score, original order)
    let mut ranked: Vec<(PaletteRow, i64, usize)> = Vec::new();
    for (order, (row, keys)) in items.into_iter().enumerate() {
        if q.is_empty() {
            let r = if row.enabled {
                recent_rank(&row.command).map_or(i64::MAX, |r| r as i64)
            } else {
                i64::MAX
            };
            ranked.push((row, -r, order));
            continue;
        }
        let Some(hit) = score_item(&row, &keys, q) else {
            continue;
        };
        let bonus = recent_rank(&row.command).map_or(0, |r| (recent.len() - r) as i64 * 3);
        ranked.push((row, hit.score + bonus, order));
    }
    ranked.sort_by(|a, b| {
        b.0.enabled
            .cmp(&a.0.enabled)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    ranked.into_iter().map(|(row, _, _)| row).collect()
}

/// Moves `command` to the front of the recently-run list (`recordRecent`, limit 8).
pub(crate) fn record_recent(recent: &mut Vec<String>, command: &str) {
    if command.is_empty() {
        return;
    }
    recent.retain(|c| c != command);
    recent.insert(0, command.to_string());
    recent.truncate(RECENT_LIMIT);
}

/// First enabled row, or 0 when none is enabled.
pub(crate) fn first_enabled(rows: &[PaletteRow]) -> usize {
    rows.iter().position(|r| r.enabled).unwrap_or(0)
}

/// Next enabled row in `forward` direction, skipping disabled rows and wrapping (`move`).
pub(crate) fn step(rows: &[PaletteRow], current: usize, forward: bool) -> usize {
    let enabled: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.enabled)
        .map(|(i, _)| i)
        .collect();
    let n = enabled.len();
    if n == 0 {
        return current;
    }
    match enabled.iter().position(|&i| i == current) {
        Some(pos) if forward => enabled[(pos + 1) % n],
        Some(pos) => enabled[(pos + n - 1) % n],
        None if forward => enabled[0],
        None => enabled[n - 1],
    }
}

/// Char indices in the row label that matched `query`, for the accent highlight.
fn label_indices(row: &PaletteRow, query: &str) -> Vec<usize> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    score_item(row, std::slice::from_ref(&row.keys), q)
        .map(|h| h.indices)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Scoring (port of `keys/palette.ts` matchText / scoreItem)
// ---------------------------------------------------------------------------

struct Hit {
    score: i64,
    indices: Vec<usize>,
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | '-' | ':' | '/' | '+' | ',' | '(' | ')')
}

fn is_boundary(raw: &[char], pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let (prev, curr) = (raw[pos - 1], raw[pos]);
    is_separator(prev) || (prev.is_ascii_lowercase() && curr.is_ascii_uppercase())
}

fn lower_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn find_from(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn match_text(text: &str, query: &str, allow_substring: bool, allow_fuzzy: bool) -> Option<Hit> {
    if text.is_empty() {
        return None;
    }
    let q: Vec<char> = query.trim().chars().map(lower_char).collect();
    if q.is_empty() {
        return Some(Hit {
            score: 0,
            indices: Vec::new(),
        });
    }
    let raw: Vec<char> = text.chars().collect();
    let lower: Vec<char> = raw.iter().copied().map(lower_char).collect();
    let (n, m) = (lower.len() as i64, q.len() as i64);
    let range = |start: usize| (start..start + q.len()).collect::<Vec<_>>();

    if lower.starts_with(&q) {
        return Some(Hit {
            score: 4000 - (n - m).min(200),
            indices: range(0),
        });
    }
    let mut from = 0;
    while let Some(pos) = find_from(&lower, &q, from) {
        if is_boundary(&raw, pos) {
            let p = pos as i64;
            return Some(Hit {
                score: 3000 - (p * 2).min(200) - (n - m).min(200),
                indices: range(pos),
            });
        }
        from = pos + 1;
    }
    if allow_substring && let Some(pos) = find_from(&lower, &q, 0) {
        let p = pos as i64;
        return Some(Hit {
            score: 2000 - (p * 2).min(200) - (n - m).min(200),
            indices: range(pos),
        });
    }
    if allow_fuzzy {
        let compact: Vec<char> = q.into_iter().filter(|c| !c.is_whitespace()).collect();
        return fuzzy(&raw, &lower, &compact);
    }
    None
}

fn fuzzy(raw: &[char], lower: &[char], compact: &[char]) -> Option<Hit> {
    let (m, n) = (compact.len(), lower.len());
    if m == 0 || m > n {
        return None;
    }
    let mut qi = 0;
    for &c in lower {
        if qi < m && c == compact[qi] {
            qi += 1;
        }
    }
    if qi < m {
        return None;
    }
    const NEG: f64 = -1e9;
    let mut dp = vec![vec![NEG; n]; m];
    let mut prev = vec![vec![usize::MAX; n]; m];
    for j in 0..n {
        if lower[j] != compact[0] {
            continue;
        }
        let mut s = 10.0 - j as f64 * 0.5;
        if j == 0 {
            s += 24.0;
        } else if is_boundary(raw, j) {
            s += 18.0;
        }
        dp[0][j] = s;
    }
    for i in 1..m {
        for j in i..n {
            if lower[j] != compact[i] {
                continue;
            }
            let bonus = 10.0 + if is_boundary(raw, j) { 18.0 } else { 0.0 };
            let (mut best, mut best_k) = (NEG, usize::MAX);
            for (offset, &prior) in dp[i - 1][(i - 1)..j].iter().enumerate() {
                if prior <= NEG / 2.0 {
                    continue;
                }
                let k = (i - 1) + offset;
                let step = if k + 1 == j {
                    22.0
                } else {
                    -((j - k - 1) as f64) * 2.0
                };
                let cand = prior + bonus + step;
                if cand > best {
                    best = cand;
                    best_k = k;
                }
            }
            dp[i][j] = best;
            prev[i][j] = best_k;
        }
    }
    let (mut best_end, mut best_score) = (None, NEG);
    for (j, &score) in dp[m - 1].iter().enumerate().skip(m - 1) {
        if score > best_score {
            best_score = score;
            best_end = Some(j);
        }
    }
    let end = best_end.filter(|_| best_score > NEG / 2.0)?;
    let mut indices = vec![0; m];
    let mut cur = end;
    for i in (0..m).rev() {
        indices[i] = cur;
        if i > 0 {
            cur = prev[i][cur];
        }
    }
    Some(Hit {
        score: 1000 + best_score.round() as i64 - (n as i64 - m as i64).min(100),
        indices,
    })
}

fn match_keys(keys: &[String], q: &str) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for key in keys {
        for form in [key.clone(), keycap::format_chord(key)] {
            if let Some(hit) = match_text(&form, q, false, false)
                && best.as_ref().is_none_or(|b| hit.score > b.score)
            {
                best = Some(hit);
            }
        }
    }
    best
}

/// Search aliases/keywords for commands whose natural phrasing goes beyond their short label.
fn command_keywords(command: &str) -> &'static [&'static str] {
    match command {
        "view.pickTheme" => &[
            "theme",
            "switch theme",
            "color",
            "colors",
            "dark",
            "light",
            "appearance",
        ],
        "view.pickFont" => &[
            "font",
            "switch font",
            "typeface",
            "typography",
            "serif",
            "sans",
            "mono",
            "monospace",
        ],
        _ => &[],
    }
}

fn match_keywords(command: &str, q: &str) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for keyword in command_keywords(command) {
        if let Some(hit) = match_text(keyword, q, true, false)
            && best.as_ref().is_none_or(|b| hit.score > b.score)
        {
            best = Some(hit);
        }
    }
    best
}

fn score_single(row: &PaletteRow, keys: &[String], q: &str) -> Option<Hit> {
    let label = match_text(&row.label, q, true, true);
    let candidates = [
        label.as_ref().map(|h| h.score),
        match_text(&row.command, q, true, true).map(|h| h.score - 120),
        match_keys(keys, q).map(|h| h.score - 60),
        match_keywords(&row.command, q).map(|h| h.score - 180),
        match_text(&row.group, q, true, false).map(|h| h.score - 260),
    ];
    let score = candidates.into_iter().flatten().max()?;
    Some(Hit {
        score,
        indices: label.map(|h| h.indices).unwrap_or_default(),
    })
}

fn score_item(row: &PaletteRow, keys: &[String], query: &str) -> Option<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return Some(Hit {
            score: 0,
            indices: Vec::new(),
        });
    }
    let direct = score_single(row, keys, q);
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.len() == 1 {
        return direct;
    }
    let mut total = 0;
    let mut indices: Vec<usize> = Vec::new();
    for token in &tokens {
        let Some(hit) = score_single(row, keys, token) else {
            return direct;
        };
        total += hit.score;
        indices.extend(hit.indices);
    }
    let token_score = (total as f64 / tokens.len() as f64).round() as i64 - 180;
    if let Some(d) = &direct
        && d.score >= token_score
    {
        return direct;
    }
    indices.sort_unstable();
    indices.dedup();
    Some(Hit {
        score: token_score,
        indices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    fn row(
        command: &str,
        label: &str,
        group: &str,
        keys: &str,
        enabled: bool,
    ) -> (PaletteRow, Vec<String>) {
        let k: Vec<String> = if keys.is_empty() {
            Vec::new()
        } else {
            vec![keys.to_string()]
        };
        (
            PaletteRow {
                command: command.into(),
                label: label.into(),
                group: group.into(),
                keys: keys.into(),
                enabled,
            },
            k,
        )
    }

    fn sample() -> Vec<(PaletteRow, Vec<String>)> {
        vec![
            row("read", "Read Mode", "View", "Ctrl+Shift+R", true),
            row("source", "Export", "View", "Ctrl+U", true),
            row(
                "export.obsidian",
                "Export to Obsidian",
                "File",
                "Ctrl+Shift+O",
                true,
            ),
            row("bold", "Bold", "Writing", "Ctrl+B", false),
            row("save", "Save", "File", "Ctrl+S", true),
        ]
    }

    fn labels(rows: &[PaletteRow]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    #[test]
    fn exp_ranks_export_first() {
        let out = filter(sample(), "exp", &[]);
        assert_eq!(labels(&out)[..2], ["Export", "Export to Obsidian"]);
    }

    #[test]
    fn empty_query_puts_recent_enabled_first_and_disabled_last() {
        let out = filter(sample(), "", &["save".into()]);
        assert_eq!(
            labels(&out),
            ["Save", "Read Mode", "Export", "Export to Obsidian", "Bold"]
        );
    }

    #[test]
    fn gibberish_matches_nothing_and_fuzzy_finds_initials() {
        assert!(filter(sample(), "zzqx", &[]).is_empty());
        assert_eq!(
            labels(&filter(sample(), "eto", &[]))[0],
            "Export to Obsidian"
        );
    }

    #[test]
    fn step_skips_disabled_and_wraps() {
        let rows: Vec<PaletteRow> = sample().into_iter().map(|(r, _)| r).collect();
        assert_eq!(step(&rows, 2, true), 4);
        assert_eq!(step(&rows, 4, true), 0);
        assert_eq!(step(&rows, 0, false), 4);
        assert_eq!(first_enabled(&rows), 0);
    }

    #[test]
    fn recent_is_deduped_and_capped() {
        let mut recent = Vec::new();
        for c in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "b"] {
            record_recent(&mut recent, c);
        }
        assert_eq!(recent, ["b", "i", "h", "g", "f", "e", "d", "c"]);
    }

    #[test]
    fn key_badge_and_highlight_ranges() {
        assert_eq!(keycap::format_chord("Cmd+Shift+Return"), "⇧⌘↩");
        assert_eq!(byte_runs("Export", &[0, 1, 2]), vec![0..3]);
        assert_eq!(byte_runs("é x", &[0, 2]), vec![0..2, 3..4]);
    }

    #[test]
    fn ghost_command_enabled_matches_word_minimum_and_revive() {
        let mut doc = Editor::new("something else".into());
        let lab = LabPhase::Closed;

        // Sub-word selection disables 'ghost' in the Command Palette.
        doc.select(0..3);
        assert!(!command_enabled(
            "ghost",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        // Punctuation/whitespace selection disables 'ghost'.
        doc.select(9..10);
        assert!(!command_enabled(
            "ghost",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        // Collapsed caret inside a word enables 'ghost'.
        doc.select(4..4);
        assert!(command_enabled(
            "ghost",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        // Full-word selection enables 'ghost'.
        doc.select(0..9);
        assert!(command_enabled(
            "ghost",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));
        assert!(doc.toggle_ghost());

        // Sub-word selection inside an already-ghosted word still enables 'ghost' (to revive).
        doc.select(2..6);
        assert!(command_enabled(
            "ghost",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));
    }

    #[test]
    fn post_command_is_disabled_only_when_empty_and_stays_enabled_for_long_docs() {
        let lab = LabPhase::Closed;

        let empty = Editor::new(String::new());
        assert!(!command_enabled(
            "post",
            &empty,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        let short = Editor::new("Short calm note.".into());
        assert!(command_enabled(
            "post",
            &short,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        let medium = Editor::new("a".repeat(500));
        assert!(command_enabled(
            "post",
            &medium,
            0,
            &lab,
            DrawerVisibility::Closed
        ));

        let very_long = Editor::new("a".repeat(30_000));
        assert!(command_enabled(
            "post",
            &very_long,
            0,
            &lab,
            DrawerVisibility::Closed
        ));
    }

    #[test]
    fn use_overflow_selection_enabled_only_when_overflow_pane_is_open() {
        let prefs = Prefs::default();
        let doc = Editor::new("hello".into());
        let lab = LabPhase::Closed;

        assert!(!command_enabled(
            "use",
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed
        ));
        assert!(command_enabled(
            "use",
            &doc,
            0,
            &lab,
            DrawerVisibility::Open
        ));

        let closed_rows = rows(
            "use overflow",
            &prefs,
            &doc,
            0,
            &lab,
            DrawerVisibility::Closed,
            &[],
        );
        let closed_use = closed_rows
            .iter()
            .find(|r| r.command == "use")
            .expect("Use Overflow Selection row present when closed");
        assert!(!closed_use.enabled);

        let open_rows = rows(
            "use overflow",
            &prefs,
            &doc,
            0,
            &lab,
            DrawerVisibility::Open,
            &[],
        );
        let open_use = open_rows
            .iter()
            .find(|r| r.command == "use")
            .expect("Use Overflow Selection row present when open");
        assert!(open_use.enabled);
    }

    #[test]
    fn pick_theme_and_pick_font_match_labels_and_keywords() {
        let prefs = Prefs::default();
        let doc = Editor::new("hello".into());
        let lab = LabPhase::Closed;

        for q in [
            "pick theme",
            "theme",
            "color",
            "dark",
            "light",
            "appearance",
        ] {
            let found = rows(q, &prefs, &doc, 0, &lab, DrawerVisibility::Closed, &[]);
            assert!(
                found.iter().any(|r| r.command == "view.pickTheme"),
                "query {q:?} must find view.pickTheme, got {:?}",
                labels(&found)
            );
        }
        for q in [
            "pick font",
            "font",
            "typeface",
            "typography",
            "serif",
            "mono",
        ] {
            let found = rows(q, &prefs, &doc, 0, &lab, DrawerVisibility::Closed, &[]);
            assert!(
                found.iter().any(|r| r.command == "view.pickFont"),
                "query {q:?} must find view.pickFont, got {:?}",
                labels(&found)
            );
        }
    }
}
