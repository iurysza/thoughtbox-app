//! Clipboard HTML parser, code-editor/monospace HTML guard, and semantic HTML serializer.

use crate::blocks::{merge_runs, with_runs};
use crate::format::{decode_entities, escape_attribute, escape_text};
use crate::links::safe_href;
use crate::model::{Block, BlockKind, Run, TableAlign};

pub(crate) const THOUGHTBOX_CLIP_MARK: &str = "<!--thoughtbox-->";

fn parse_ascii_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut acc = 0u32;
    for b in s.bytes() {
        acc = acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(acc)
}

fn clean_run_to_html(run: &Run) -> String {
    let mut html = escape_text(&run.text);
    if run.code {
        html = format!("<code>{html}</code>");
    }
    if run.underline {
        html = format!("<u>{html}</u>");
    }
    if run.italic {
        html = format!("<em>{html}</em>");
    }
    if run.bold {
        html = format!("<strong>{html}</strong>");
    }
    if let Some(href) = &run.href {
        html = format!("<a href=\"{}\">{html}</a>", escape_attribute(href));
    }
    html
}

pub(crate) fn clean_runs_to_html(runs: &[Run]) -> String {
    runs.iter().map(clean_run_to_html).collect()
}

/// Serializes blocks as clean semantic HTML (`<h1>`..`<h6>`, `<p>`, `<blockquote>`, `<ul>`,
/// `<ol>`, `<pre><code>`, `<strong>`, `<em>`, `<u>`, `<code>`, `<a href>`).
pub fn blocks_to_semantic_html(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < blocks.len() {
        match blocks[i].kind {
            BlockKind::Ul | BlockKind::Ol => {
                let kind = blocks[i].kind;
                let tag = if kind == BlockKind::Ul { "ul" } else { "ol" };
                out.push_str(&format!("<{tag}>"));
                while i < blocks.len() && blocks[i].kind == kind {
                    out.push_str(&format!("<li>{}</li>", clean_runs_to_html(&blocks[i].runs)));
                    i += 1;
                }
                out.push_str(&format!("</{tag}>"));
            }
            BlockKind::Task(_) => {
                let start = i;
                while i < blocks.len() && matches!(blocks[i].kind, BlockKind::Task(_)) {
                    i += 1;
                }
                out.push_str(&crate::tasks::serialize_task_semantic_html(
                    blocks,
                    start,
                    i,
                    clean_runs_to_html,
                ));
            }
            BlockKind::Code => {
                out.push_str("<pre><code>");
                let mut first = true;
                while i < blocks.len() && blocks[i].kind == BlockKind::Code {
                    if !first {
                        out.push('\n');
                    }
                    first = false;
                    out.push_str(&escape_text(&blocks[i].text()));
                    i += 1;
                }
                out.push_str("</code></pre>");
            }
            BlockKind::Quote => {
                out.push_str("<blockquote>");
                while i < blocks.len() && blocks[i].kind == BlockKind::Quote {
                    let inner = clean_runs_to_html(&blocks[i].runs);
                    if inner.is_empty() {
                        out.push_str("<p><br></p>");
                    } else {
                        out.push_str(&format!("<p>{inner}</p>"));
                    }
                    i += 1;
                }
                out.push_str("</blockquote>");
            }
            BlockKind::H(level) => {
                let l = level.clamp(1, 6);
                out.push_str(&format!(
                    "<h{l}>{}</h{l}>",
                    clean_runs_to_html(&blocks[i].runs)
                ));
                i += 1;
            }
            BlockKind::TableHeader | BlockKind::TableRow => {
                let start = i;
                while i < blocks.len() && blocks[i].kind.is_table() {
                    i += 1;
                }
                out.push_str(&crate::table::serialize_table_semantic_html(
                    blocks,
                    start,
                    i,
                    clean_runs_to_html,
                ));
            }
            BlockKind::Blank => {
                out.push_str("<p><br></p>");
                i += 1;
            }
            BlockKind::P => {
                out.push_str(&format!("<p>{}</p>", clean_runs_to_html(&blocks[i].runs)));
                i += 1;
            }
        }
    }
    out
}

// --- Code-editor / syntax-highlighted HTML guard ---------------------------------------------

fn has_semantic_rich_tags(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    for tag in [
        "<h1",
        "<h2",
        "<h3",
        "<h4",
        "<h5",
        "<h6",
        "<a ",
        "<a\t",
        "<a\n",
        "<ul",
        "<ol",
        "<blockquote",
        "<table",
        "<p>",
        "<p ",
        "<strong",
        "<em>",
        "<em ",
    ] {
        if lower.contains(tag) {
            return true;
        }
    }
    false
}

pub(crate) fn is_bare_pre_code_html(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("<pre") && !has_semantic_rich_tags(html)
}

/// True when `html` looks like syntax-highlighted code or raw text exported by an IDE,
/// terminal, or code block rather than semantic rich prose.
pub(crate) fn is_code_editor_or_mono_html(html: &str) -> bool {
    if html.contains(THOUGHTBOX_CLIP_MARK) {
        return false;
    }
    let lower = html.to_ascii_lowercase();
    let has_semantic = has_semantic_rich_tags(&lower);

    // Explicit IDE / editor / syntax-highlighter markers without semantic prose tags.
    if !has_semantic {
        for marker in [
            "data-vscode",
            "vscode-",
            "monaco-editor",
            "cm-content",
            "ace_editor",
            "hljs",
            "shiki",
            "prism-",
            "jetbrains",
            "com.apple.terminal",
            "iterm2",
        ] {
            if lower.contains(marker) {
                return true;
            }
        }
    }

    // Bare `<pre>` wrapper with no semantic headings/lists/paragraphs/links.
    if lower.contains("<pre") && !has_semantic {
        return true;
    }

    // Outer monospace `<div>` (VS Code, Cursor, Zed, Xcode, Terminal) with no semantic prose tags.
    if !has_semantic
        && lower.contains("font-family")
        && [
            "monospace",
            "menlo",
            "monaco",
            "sf mono",
            "jetbrains mono",
            "fira code",
            "consolas",
            "courier",
            "cascadia",
            "hack",
            "inconsolata",
            "iosevka",
        ]
        .iter()
        .any(|f| lower.contains(f))
    {
        return true;
    }

    false
}

// --- HTML parser -> Vec<Block> ---------------------------------------------------------------

#[derive(Clone, Debug)]
struct HtmlStyle {
    tag: String,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    code: Option<bool>,
    href: Option<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockOrigin {
    Heading,
    Paragraph,
    ListItem,
    Quote,
    CodeLine,
    Div,
    SoftBreak,
    TableRow,
    ExplicitBlank,
}

#[derive(Default)]
struct HtmlTableState {
    rows: Vec<Vec<Vec<Run>>>,
    aligns: Vec<TableAlign>,
    cur_row: Vec<Vec<Run>>,
    in_cell: bool,
    in_row: bool,
}

fn strip_invisible(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{feff}'
                    | '\u{200b}'
                    | '\u{200c}'
                    | '\u{200d}'
                    | '\u{2060}'
                    | '\u{00ad}'
                    | '\u{fffc}'
            )
        })
        .collect()
}

fn extract_html_fragment(html: &str) -> &str {
    const START: &str = "<!--StartFragment-->";
    const END: &str = "<!--EndFragment-->";
    if let Some(s) = html.find(START) {
        let after = &html[s + START.len()..];
        if let Some(e) = after.find(END) {
            let frag = &after[..e];
            if !frag.trim().is_empty() {
                return frag;
            }
        }
    }
    html
}

fn parse_html_attrs(source: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = source.chars().collect();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !(chars[i].is_ascii_alphabetic() || chars[i] == '_' || chars[i] == ':') {
            i += 1;
            continue;
        }
        let s = i;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_' | ':' | '.'))
        {
            i += 1;
        }
        let name = chars[s..i].iter().collect::<String>().to_ascii_lowercase();
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let mut val = String::new();
        if j < chars.len() && chars[j] == '=' {
            let mut k = j + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && (chars[k] == '"' || chars[k] == '\'') {
                let q = chars[k];
                if let Some(close) = chars[k + 1..].iter().position(|&c| c == q) {
                    val = chars[k + 1..k + 1 + close].iter().collect();
                    i = k + 2 + close;
                } else {
                    i = chars.len();
                }
            } else if k < chars.len() && !matches!(chars[k], '>' | '/') {
                let vs = k;
                while k < chars.len() && !chars[k].is_whitespace() && chars[k] != '>' {
                    k += 1;
                }
                val = chars[vs..k].iter().collect();
                i = k;
            }
        }
        let decoded = decode_entities(&val);
        if let Some(slot) = out.iter_mut().find(|(n, _)| *n == name) {
            slot.1 = decoded;
        } else {
            out.push((name, decoded));
        }
    }
    out
}

fn get_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

#[derive(Clone, Default)]
struct CssMarks {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
}

impl CssMarks {
    fn merge_from(&mut self, other: &CssMarks) {
        if other.bold.is_some() {
            self.bold = other.bold;
        }
        if other.italic.is_some() {
            self.italic = other.italic;
        }
        if other.underline.is_some() {
            self.underline = other.underline;
        }
    }
}

/// Extracts simple class rules (`.s1 { ... }`, `span.s1 { ... }`) from `<style>` blocks,
/// as emitted by macOS Cocoa HTML Writer (TextEdit / Apple Notes / RTF->HTML).
fn parse_style_classes(css: &str, out: &mut Vec<(String, CssMarks)>) {
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let selector = rest[..open].trim();
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let body = &after[..close];
        rest = &after[close + 1..];
        let marks = parse_inline_css(body);
        if marks.bold.is_none() && marks.italic.is_none() && marks.underline.is_none() {
            continue;
        }
        for sel in selector.split(',') {
            let sel = sel.trim();
            if let Some(dot) = sel.rfind('.') {
                let class_name = sel[dot + 1..].trim();
                if !class_name.is_empty()
                    && class_name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    let key = class_name.to_ascii_lowercase();
                    if let Some((_, existing)) = out.iter_mut().find(|(k, _)| *k == key) {
                        existing.merge_from(&marks);
                    } else {
                        out.push((key, marks.clone()));
                    }
                }
            }
        }
    }
}

fn parse_inline_css(style: &str) -> CssMarks {
    let mut marks = CssMarks::default();
    for decl in style.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let val = val
            .trim()
            .trim_end_matches("!important")
            .trim()
            .to_ascii_lowercase();
        match prop.as_str() {
            "font-weight" => {
                if val == "bold" || val == "bolder" {
                    marks.bold = Some(true);
                } else if val == "normal" || val == "lighter" {
                    marks.bold = Some(false);
                } else if let Some(weight) = parse_ascii_u32(&val) {
                    marks.bold = Some(weight >= 600);
                }
            }
            "font-style" => {
                if val == "italic" || val == "oblique" || val.starts_with("oblique ") {
                    marks.italic = Some(true);
                } else if val == "normal" {
                    marks.italic = Some(false);
                }
            }
            "text-decoration" | "text-decoration-line" => {
                if val.split_whitespace().any(|w| w == "underline") {
                    marks.underline = Some(true);
                } else if val == "none" {
                    marks.underline = Some(false);
                }
            }
            _ => {}
        }
    }
    marks
}

fn is_ignored_container(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "style"
            | "script"
            | "noscript"
            | "title"
            | "template"
            | "svg"
            | "math"
            | "iframe"
            | "object"
            | "embed"
    )
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn decode_html_entities_extended(text: &str) -> String {
    let basic = decode_entities(text);
    if !basic.contains('&') {
        return basic;
    }
    let mut out = String::with_capacity(basic.len());
    let mut rest = basic.as_str();
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let name = &after[..semi];
            let replacement = match name {
                "ndash" => Some("\u{2013}"),
                "mdash" => Some("\u{2014}"),
                "lsquo" => Some("\u{2018}"),
                "rsquo" => Some("\u{2019}"),
                "ldquo" => Some("\u{201c}"),
                "rdquo" => Some("\u{201d}"),
                "hellip" => Some("\u{2026}"),
                "bull" => Some("\u{2022}"),
                "middot" => Some("\u{00b7}"),
                "copy" => Some("\u{00a9}"),
                "reg" => Some("\u{00ae}"),
                "trade" => Some("\u{2122}"),
                "times" => Some("\u{00d7}"),
                "ensp" | "emsp" | "thinsp" => Some(" "),
                _ => None,
            };
            if let Some(rep) = replacement {
                out.push_str(rep);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

use super::trim_block_runs;

struct HtmlParser {
    is_thoughtbox: bool,
    blocks: Vec<(Block, BlockOrigin)>,
    current_kind: Option<BlockKind>,
    current_origin: BlockOrigin,
    current_runs: Vec<Run>,
    current_saw_br: bool,
    styles: Vec<HtmlStyle>,
    list_stack: Vec<BlockKind>,
    quote_depth: usize,
    pre_depth: usize,
    in_li: bool,
    skip_stack: Vec<String>,
    style_buf: String,
    css_classes: Vec<(String, CssMarks)>,
    table: Option<HtmlTableState>,
}

impl HtmlParser {
    fn new(is_thoughtbox: bool) -> Self {
        Self {
            is_thoughtbox,
            blocks: Vec::new(),
            current_kind: None,
            current_origin: BlockOrigin::Paragraph,
            current_runs: Vec::new(),
            current_saw_br: false,
            styles: Vec::new(),
            list_stack: Vec::new(),
            quote_depth: 0,
            pre_depth: 0,
            in_li: false,
            skip_stack: Vec::new(),
            style_buf: String::new(),
            css_classes: Vec::new(),
            table: None,
        }
    }

    fn finish_table_cell(&mut self) {
        if let Some(tbl) = self.table.as_mut()
            && tbl.in_cell
        {
            trim_block_runs(&mut self.current_runs, false);
            tbl.cur_row.push(merge_runs(&self.current_runs));
            self.current_runs.clear();
            self.current_saw_br = false;
            tbl.in_cell = false;
        }
    }

    fn finish_table_row(&mut self) {
        self.finish_table_cell();
        if let Some(tbl) = self.table.as_mut()
            && tbl.in_row
        {
            if !tbl.cur_row.is_empty() {
                tbl.rows.push(std::mem::take(&mut tbl.cur_row));
            }
            tbl.in_row = false;
        }
    }

    fn finish_table(&mut self) {
        self.finish_table_row();
        if let Some(tbl) = self.table.take() {
            for b in crate::table::build_html_table_blocks(tbl.rows, tbl.aligns) {
                self.blocks.push((b, BlockOrigin::TableRow));
            }
        }
    }

    fn effective_run(&self, text: String) -> Run {
        let mut bold = false;
        let mut italic = false;
        let mut underline = false;
        let mut code = false;
        let mut href: Option<String> = None;
        for frame in &self.styles {
            if let Some(v) = frame.bold {
                bold = v;
            }
            if let Some(v) = frame.italic {
                italic = v;
            }
            if let Some(v) = frame.underline {
                underline = v;
            }
            if let Some(v) = frame.code {
                code = v;
            }
            if let Some(h) = &frame.href {
                href = h.clone();
            }
        }
        Run {
            text,
            bold,
            italic,
            underline,
            code,
            href,
            ..Run::default()
        }
    }

    fn inherited_block_kind(&self) -> (BlockKind, BlockOrigin) {
        if self.pre_depth > 0 {
            (BlockKind::Code, BlockOrigin::CodeLine)
        } else if self.in_li {
            let kind = self.list_stack.last().copied().unwrap_or(BlockKind::Ul);
            (kind, BlockOrigin::ListItem)
        } else if self.quote_depth > 0 {
            (BlockKind::Quote, BlockOrigin::Quote)
        } else {
            (BlockKind::P, BlockOrigin::Paragraph)
        }
    }

    fn flush_current(&mut self, allow_empty_br: bool) {
        let preserve_ws = self.current_kind == Some(BlockKind::Code);
        trim_block_runs(&mut self.current_runs, preserve_ws);
        let merged = merge_runs(&self.current_runs);
        self.current_runs.clear();
        let saw_br = std::mem::take(&mut self.current_saw_br);

        if merged.is_empty() {
            if allow_empty_br && saw_br {
                self.blocks
                    .push((Block::blank(), BlockOrigin::ExplicitBlank));
            } else if self.current_kind == Some(BlockKind::Code) && allow_empty_br {
                self.blocks.push((
                    Block::new(BlockKind::Code, Vec::new()),
                    BlockOrigin::CodeLine,
                ));
            } else if let Some(BlockKind::Task(c)) = self.current_kind
                && !allow_empty_br
            {
                self.blocks.push((
                    Block::new(BlockKind::Task(c), Vec::new()),
                    BlockOrigin::ListItem,
                ));
            }
            self.current_kind = None;
            return;
        }

        let (default_kind, default_origin) = self.inherited_block_kind();
        let kind = self.current_kind.unwrap_or(default_kind);
        let origin = if self.current_kind.is_some() {
            self.current_origin
        } else {
            default_origin
        };
        self.blocks.push((with_runs(kind, None, merged), origin));
        self.current_kind = None;
    }

    fn push_text(&mut self, raw: &str) {
        if let Some(top) = self.skip_stack.last() {
            if top == "style" {
                self.style_buf.push_str(raw);
            }
            return;
        }
        let decoded = strip_invisible(&decode_html_entities_extended(raw));
        if decoded.is_empty() {
            return;
        }
        if self.pre_depth > 0 {
            let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");
            let parts: Vec<&str> = normalized.split('\n').collect();
            for (idx, part) in parts.iter().enumerate() {
                if idx > 0 {
                    self.flush_current(true);
                }
                if self.current_kind.is_none() {
                    self.current_kind = Some(BlockKind::Code);
                    self.current_origin = BlockOrigin::CodeLine;
                }
                if !part.is_empty() {
                    self.current_runs.push(Run::plain(*part));
                }
            }
            return;
        }

        // Collapse ASCII HTML whitespace while preserving `&nbsp;` (`\u{a0}`) until trim.
        let mut collapsed = String::with_capacity(decoded.len());
        let mut prev_space = self
            .current_runs
            .last()
            .is_some_and(|r| r.text.ends_with(' '));
        for ch in decoded.chars() {
            if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                if !prev_space {
                    collapsed.push(' ');
                    prev_space = true;
                }
            } else {
                collapsed.push(ch);
                prev_space = false;
            }
        }
        if collapsed.is_empty() {
            return;
        }
        if self.current_runs.is_empty() && collapsed == " " {
            return;
        }
        if self.current_kind.is_none() {
            let (kind, origin) = self.inherited_block_kind();
            self.current_kind = Some(kind);
            self.current_origin = origin;
        }
        self.current_runs.push(self.effective_run(collapsed));
    }

    fn push_style_frame(&mut self, tag: &str, attrs: &[(String, String)]) {
        let mut css = CssMarks::default();
        if let Some(classes) = get_attr(attrs, "class") {
            for cls in classes.split_whitespace() {
                let lower = cls.to_ascii_lowercase();
                if let Some((_, class_marks)) = self.css_classes.iter().find(|(k, _)| *k == lower) {
                    css.merge_from(class_marks);
                }
            }
        }
        if let Some(inline_style) = get_attr(attrs, "style") {
            css.merge_from(&parse_inline_css(inline_style));
        }
        let mut frame = HtmlStyle {
            tag: tag.to_string(),
            bold: css.bold,
            italic: css.italic,
            underline: css.underline,
            code: None,
            href: None,
        };
        match tag {
            "strong" | "b" => {
                if frame.bold.is_none() {
                    frame.bold = Some(true);
                }
            }
            "em" | "i" => {
                if frame.italic.is_none() {
                    frame.italic = Some(true);
                }
            }
            "u" | "ins" => {
                if frame.underline.is_none() {
                    frame.underline = Some(true);
                }
            }
            "code" | "kbd" | "samp" | "tt" => {
                if self.pre_depth == 0 {
                    frame.code = Some(true);
                }
            }
            "a" => {
                let target = get_attr(attrs, "href").and_then(safe_href);
                frame.href = Some(target);
            }
            _ => {}
        }
        if frame.bold.is_some()
            || frame.italic.is_some()
            || frame.underline.is_some()
            || frame.code.is_some()
            || frame.href.is_some()
        {
            self.styles.push(frame);
        }
    }

    fn pop_style_frame(&mut self, tag: &str) {
        if let Some(pos) = self.styles.iter().rposition(|s| s.tag == tag) {
            self.styles.truncate(pos);
        }
    }

    fn handle_tag(&mut self, tag: &str, closing: bool, self_closing: bool, raw_attrs: &str) {
        if !self.skip_stack.is_empty() {
            if closing {
                if let Some(pos) = self.skip_stack.iter().rposition(|t| t == tag) {
                    let was_style = self.skip_stack[pos] == "style";
                    self.skip_stack.truncate(pos);
                    if was_style && !self.style_buf.is_empty() {
                        let css = std::mem::take(&mut self.style_buf);
                        parse_style_classes(&css, &mut self.css_classes);
                    }
                }
            } else if !self_closing && is_ignored_container(tag) {
                self.skip_stack.push(tag.to_string());
            }
            return;
        }
        if !closing && !self_closing && is_ignored_container(tag) {
            self.skip_stack.push(tag.to_string());
            return;
        }

        if tag == "table" {
            if closing {
                self.finish_table();
            } else if self.table.is_none() {
                self.flush_current(true);
                self.table = Some(HtmlTableState::default());
            }
            return;
        }
        if self.table.is_some() {
            match tag {
                "tr" => {
                    self.finish_table_row();
                    if !closing && let Some(tbl) = self.table.as_mut() {
                        tbl.in_row = true;
                    }
                    return;
                }
                "td" | "th" => {
                    if closing {
                        self.finish_table_cell();
                        self.pop_style_frame(tag);
                    } else {
                        self.finish_table_cell();
                        let attrs = parse_html_attrs(raw_attrs);
                        let align = crate::table::parse_html_cell_align(
                            get_attr(&attrs, "align"),
                            get_attr(&attrs, "style"),
                        );
                        if let Some(tbl) = self.table.as_mut() {
                            tbl.in_row = true;
                            tbl.in_cell = true;
                            if tbl.rows.is_empty() {
                                tbl.aligns.push(align);
                            }
                        }
                        self.push_style_frame(tag, &attrs);
                    }
                    return;
                }
                "thead" | "tbody" | "tfoot" | "colgroup" | "col" | "caption" => return,
                "br" | "p" | "div" | "li" => {
                    if ((tag == "br" && !closing) || (tag != "br" && closing))
                        && !self.current_runs.is_empty()
                        && !self
                            .current_runs
                            .last()
                            .is_some_and(|r| r.text.ends_with(' '))
                    {
                        self.current_runs.push(Run::plain(" "));
                    }
                    if closing && tag != "br" {
                        self.pop_style_frame(tag);
                    } else if !closing && tag != "br" && !self_closing {
                        let attrs = parse_html_attrs(raw_attrs);
                        self.push_style_frame(tag, &attrs);
                    }
                    return;
                }
                _ => {}
            }
        }

        if tag == "br" {
            if !closing {
                if self.current_runs.is_empty() {
                    if self.current_saw_br {
                        self.blocks
                            .push((Block::blank(), BlockOrigin::ExplicitBlank));
                    } else {
                        self.current_saw_br = true;
                    }
                } else {
                    let prev_kind = self.current_kind;
                    let prev_origin = self.current_origin;
                    self.flush_current(false);
                    // Preserve block kind across soft `<br>` breaks inside a block.
                    self.current_kind = prev_kind;
                    self.current_origin = if prev_origin == BlockOrigin::Paragraph {
                        BlockOrigin::SoftBreak
                    } else {
                        prev_origin
                    };
                }
            }
            return;
        }

        if tag == "hr" {
            self.flush_current(true);
            return;
        }

        let heading_level =
            (tag.len() == 2 && tag.starts_with('h') && matches!(tag.as_bytes()[1], b'1'..=b'6'))
                .then(|| tag.as_bytes()[1] - b'0');

        if let Some(level) = heading_level {
            if closing {
                self.flush_current(false);
                self.pop_style_frame(tag);
            } else {
                self.flush_current(true);
                self.current_kind = Some(BlockKind::H(level));
                self.current_origin = BlockOrigin::Heading;
                let attrs = parse_html_attrs(raw_attrs);
                self.push_style_frame(tag, &attrs);
            }
            return;
        }

        match tag {
            "ul" | "ol" => {
                self.flush_current(true);
                if closing {
                    self.list_stack.pop();
                } else {
                    self.list_stack.push(if tag == "ul" {
                        BlockKind::Ul
                    } else {
                        BlockKind::Ol
                    });
                }
            }
            "li" => {
                if closing {
                    self.flush_current(false);
                    self.in_li = false;
                    self.pop_style_frame(tag);
                } else {
                    self.flush_current(true);
                    self.in_li = true;
                    let attrs = parse_html_attrs(raw_attrs);
                    let kind = crate::tasks::html_li_task_checked(&attrs)
                        .map(BlockKind::Task)
                        .unwrap_or_else(|| {
                            self.list_stack.last().copied().unwrap_or(BlockKind::Ul)
                        });
                    self.current_kind = Some(kind);
                    self.current_origin = BlockOrigin::ListItem;
                    self.push_style_frame(tag, &attrs);
                }
            }
            "input" => {
                if !closing && self.in_li && self.current_runs.is_empty() {
                    let attrs = parse_html_attrs(raw_attrs);
                    if let Some(checked) = crate::tasks::html_input_checkbox_checked(&attrs) {
                        self.current_kind = Some(BlockKind::Task(checked));
                    }
                }
            }
            "blockquote" => {
                self.flush_current(true);
                if closing {
                    self.quote_depth = self.quote_depth.saturating_sub(1);
                    self.pop_style_frame(tag);
                } else {
                    self.quote_depth += 1;
                    let attrs = parse_html_attrs(raw_attrs);
                    self.push_style_frame(tag, &attrs);
                }
            }
            "pre" => {
                if closing {
                    // Trim a single trailing empty line produced by `<pre>code\n</pre>`.
                    if self.current_runs.is_empty() {
                        self.current_kind = None;
                    } else {
                        self.flush_current(false);
                    }
                    self.pre_depth = self.pre_depth.saturating_sub(1);
                } else {
                    self.flush_current(true);
                    self.pre_depth += 1;
                    self.current_kind = Some(BlockKind::Code);
                    self.current_origin = BlockOrigin::CodeLine;
                }
            }
            "p" => {
                if closing {
                    self.flush_current(true);
                    self.pop_style_frame(tag);
                } else {
                    if !self.current_runs.is_empty() || self.current_saw_br {
                        self.flush_current(true);
                    }
                    let (kind, origin) = self.inherited_block_kind();
                    if !matches!(self.current_kind, Some(BlockKind::Task(_))) {
                        self.current_kind = Some(kind);
                    }
                    self.current_origin = origin;
                    let attrs = parse_html_attrs(raw_attrs);
                    self.push_style_frame(tag, &attrs);
                }
            }
            "div" | "section" | "article" | "header" | "footer" | "main" | "aside" | "dt"
            | "dd" => {
                if closing {
                    self.flush_current(true);
                    self.pop_style_frame(tag);
                } else {
                    if !self.current_runs.is_empty() || self.current_saw_br {
                        self.flush_current(true);
                    }
                    if self.current_kind.is_none() {
                        let (kind, origin) = self.inherited_block_kind();
                        self.current_kind = Some(kind);
                        self.current_origin = if origin == BlockOrigin::Paragraph && tag == "div" {
                            BlockOrigin::Div
                        } else {
                            origin
                        };
                    }
                    let attrs = parse_html_attrs(raw_attrs);
                    self.push_style_frame(tag, &attrs);
                }
            }
            _ => {
                if closing {
                    self.pop_style_frame(tag);
                } else if !self_closing && !is_void_tag(tag) {
                    let attrs = parse_html_attrs(raw_attrs);
                    self.push_style_frame(tag, &attrs);
                }
            }
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.finish_table();
        self.flush_current(true);
        if self.blocks.is_empty() {
            return Vec::new();
        }
        // Trim stray leading/trailing blank blocks on external HTML pastes.
        if !self.is_thoughtbox {
            while self
                .blocks
                .first()
                .is_some_and(|(b, _)| b.kind == BlockKind::Blank)
            {
                self.blocks.remove(0);
            }
            while self
                .blocks
                .last()
                .is_some_and(|(b, _)| b.kind == BlockKind::Blank)
            {
                self.blocks.pop();
            }
        }
        if self.blocks.is_empty() {
            return Vec::new();
        }
        let has_explicit_blank = self
            .blocks
            .iter()
            .any(|(_, origin)| *origin == BlockOrigin::ExplicitBlank);
        if self.is_thoughtbox || has_explicit_blank {
            return self.blocks.into_iter().map(|(b, _)| b).collect();
        }
        // External semantic HTML (Safari/Chrome/Docs/Notion): separate top-level headings,
        // paragraphs, quotes, lists, and code sections with a blank line while keeping items
        // inside a list, lines inside a code block, `<div>` lines, and `<br>` lines adjacent.
        let mut spaced: Vec<Block> = Vec::with_capacity(self.blocks.len() * 2);
        let mut prev_origin: Option<BlockOrigin> = None;
        for (block, origin) in self.blocks {
            if let Some(prev) = prev_origin {
                let needs_gap = !matches!(
                    (prev, origin),
                    (BlockOrigin::ListItem, BlockOrigin::ListItem)
                        | (BlockOrigin::CodeLine, BlockOrigin::CodeLine)
                        | (BlockOrigin::Quote, BlockOrigin::Quote)
                        | (BlockOrigin::Div, BlockOrigin::Div)
                        | (BlockOrigin::SoftBreak, BlockOrigin::SoftBreak)
                        | (BlockOrigin::Paragraph, BlockOrigin::SoftBreak)
                        | (BlockOrigin::TableRow, BlockOrigin::TableRow)
                );
                if needs_gap {
                    spaced.push(Block::blank());
                }
            }
            spaced.push(block);
            prev_origin = Some(origin);
        }
        spaced
    }
}

/// Parses real-world clipboard HTML into Thoughtbox blocks.
pub fn parse_clipboard_html(html: &str) -> Vec<Block> {
    let is_thoughtbox = html.contains(THOUGHTBOX_CLIP_MARK);
    let src = extract_html_fragment(html);
    let mut parser = HtmlParser::new(is_thoughtbox);
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // HTML comment: `<!-- ... -->`
            if src[i..].starts_with("<!--") {
                if let Some(end) = src[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            // Declaration or processing instruction: `<!...>` or `<?...>`
            if matches!(bytes.get(i + 1), Some(b'!' | b'?')) {
                if let Some(gt) = src[i + 2..].find('>') {
                    i = i + 2 + gt + 1;
                    continue;
                }
                break;
            }
            let mut j = i + 1;
            let closing = bytes.get(j) == Some(&b'/');
            if closing {
                j += 1;
            }
            if bytes.get(j).is_some_and(u8::is_ascii_alphabetic) {
                let name_start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b':'))
                {
                    j += 1;
                }
                if let Some(gt_rel) = find_tag_close(&src[j..]) {
                    let tag = src[name_start..j].to_ascii_lowercase();
                    let raw_attrs = &src[j..j + gt_rel];
                    let self_closing = raw_attrs.trim_end().ends_with('/');
                    i = j + gt_rel + 1;
                    parser.handle_tag(&tag, closing, self_closing, raw_attrs);
                    continue;
                }
            }
            parser.push_text("<");
            i += 1;
            continue;
        }
        let next = src[i..].find('<').map_or(src.len(), |k| i + k);
        parser.push_text(&src[i..next]);
        i = next;
    }
    parser.finish()
}

fn find_tag_close(rest: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in rest.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}
