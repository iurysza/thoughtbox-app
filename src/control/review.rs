//! Review comments and suggestions, ported from the original `web/src/doc/review.ts` and
//! `web/src/features/review.ts`. Pure: no clock, randomness or I/O. Callers pass ids and
//! timestamps in.

use serde_json::{Map, Value, json};

use editor::BlockKind;

use super::doc::{Block, utf16_len, utf16_offset};

const CONTEXT_CHARS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    General,
    Comment,
    Suggestion,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Kind::General => "general",
            Kind::Comment => "comment",
            Kind::Suggestion => "suggestion",
        }
    }

    fn parse(tag: &str) -> Option<Self> {
        match tag {
            "general" => Some(Kind::General),
            "comment" => Some(Kind::Comment),
            "suggestion" => Some(Kind::Suggestion),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Document,
    Paragraph,
    Inline,
}

impl Scope {
    pub fn tag(self) -> &'static str {
        match self {
            Scope::Document => "document",
            Scope::Paragraph => "paragraph",
            Scope::Inline => "inline",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Open,
    Applied,
    Resolved,
}

impl Status {
    pub fn tag(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Applied => "applied",
            Status::Resolved => "resolved",
        }
    }
}

/// Where an anchored item points. `start` and `end` are UTF-16 offsets in the block text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub quote: String,
    pub context_before: String,
    pub context_after: String,
    pub detached: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewItem {
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    pub body: String,
    pub status: Status,
    pub created_at: u64,
    pub author: Option<String>,
    pub suggestion: Option<String>,
    pub anchor: Option<Anchor>,
}

/// A refused review operation: the page's `{ ok: false, code, error, ...details }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    pub details: Map<String, Value>,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: Map::new(),
        }
    }

    fn with(mut self, key: &str, value: Value) -> Self {
        self.details.insert(key.into(), value);
        self
    }
}

/// Deterministic FNV-1a 32-bit hash over UTF-16 code units, as 8 hex chars.
pub fn content_hash(text: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

impl ReviewItem {
    pub fn to_json(&self) -> Value {
        let mut item = Map::new();
        item.insert("id".into(), json!(self.id));
        item.insert("kind".into(), json!(self.kind.tag()));
        item.insert("scope".into(), json!(self.scope.tag()));
        item.insert("body".into(), json!(self.body));
        item.insert("status".into(), json!(self.status.tag()));
        item.insert("createdAt".into(), json!(self.created_at));
        if let Some(author) = &self.author {
            item.insert("author".into(), json!(author));
        }
        if let Some(suggestion) = &self.suggestion {
            item.insert("suggestion".into(), json!(suggestion));
        }
        if let Some(anchor) = &self.anchor {
            let mut a = Map::new();
            a.insert("block".into(), json!(anchor.block));
            a.insert("start".into(), json!(anchor.start));
            a.insert("end".into(), json!(anchor.end));
            a.insert("quote".into(), json!(anchor.quote));
            a.insert("contentHash".into(), json!(content_hash(&anchor.quote)));
            if !anchor.context_before.is_empty() {
                a.insert("contextBefore".into(), json!(anchor.context_before));
            }
            if !anchor.context_after.is_empty() {
                a.insert("contextAfter".into(), json!(anchor.context_after));
            }
            if anchor.detached {
                a.insert("detached".into(), json!(true));
            }
            item.insert("anchor".into(), Value::Object(a));
        }
        Value::Object(item)
    }
}

/// A CLI number as the page reads it: absent or null is `None`, anything that is not a
/// JSON number becomes NaN so that range checks refuse it.
fn number_param(params: &Map<String, Value>, key: &str) -> Option<f64> {
    match params.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => Some(n.as_f64().unwrap_or(f64::NAN)),
        Some(_) => Some(f64::NAN),
    }
}

fn fmt_number(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn clip_snippet(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut out: String = flat.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// At most `units` UTF-16 code units of `text` ending at byte `end`, cut on a char boundary.
fn tail_units(text: &str, end: usize, units: usize) -> &str {
    let mut start = end;
    let mut taken = 0;
    for ch in text[..end].chars().rev() {
        if taken + ch.len_utf16() > units {
            break;
        }
        taken += ch.len_utf16();
        start -= ch.len_utf8();
    }
    &text[start..end]
}

/// At most `units` UTF-16 code units of `text` starting at byte `start`.
fn head_units(text: &str, start: usize, units: usize) -> &str {
    let mut end = start;
    let mut taken = 0;
    for ch in text[start..].chars() {
        if taken + ch.len_utf16() > units {
            break;
        }
        taken += ch.len_utf16();
        end += ch.len_utf8();
    }
    &text[start..end]
}

fn preview_around(text: &str, start: usize, end: usize) -> String {
    let before = tail_units(text, start, 18);
    let after = head_units(text, end, 18);
    let lead = if before.len() < start { "…" } else { "" };
    let tail = if end + after.len() < text.len() {
        "…"
    } else {
        ""
    };
    format!("{lead}{before}{}{after}{tail}", &text[start..end])
}

/// Resolves `{ block, quote, occurrence }` to a paragraph or inline anchor.
pub fn resolve_anchor(
    blocks: &[Block],
    params: &Map<String, Value>,
) -> Result<(Scope, Anchor), Failure> {
    let block = number_param(params, "block");
    let occurrence = number_param(params, "occurrence");
    let quote = params
        .get("quote")
        .and_then(Value::as_str)
        .filter(|q| !q.is_empty());
    let count = blocks.len();

    let block = match block {
        None => None,
        Some(b) if b.fract() == 0.0 && b >= 0.0 && (b as usize) < count => Some(b as usize),
        Some(b) => {
            let plural = if count == 1 { "" } else { "s" };
            return Err(Failure::new(
                "invalid_block",
                format!(
                    "Block index {} is out of range (document has {count} block{plural}, 0..{}).",
                    fmt_number(b),
                    count.saturating_sub(1)
                ),
            ));
        }
    };

    let occurrence = match occurrence {
        None => None,
        Some(o) if o.fract() == 0.0 && o >= 1.0 => Some(o as usize),
        Some(o) => {
            return Err(Failure::new(
                "invalid_occurrence",
                format!(
                    "Occurrence must be a positive integer (1 or greater), got {}.",
                    fmt_number(o)
                ),
            ));
        }
    };

    let Some(quote) = quote else {
        let Some(index) = block else {
            return Err(Failure::new(
                "missing_anchor",
                "Provide either a block index or a quote to anchor this review item.",
            ));
        };
        let target = &blocks[index];
        if target.kind == BlockKind::Blank || target.text.is_empty() {
            return Err(Failure::new(
                "blank_block",
                format!("Block {index} is blank and cannot be annotated."),
            ));
        }
        let anchor = Anchor {
            block: index,
            start: 0,
            end: utf16_len(&target.text),
            quote: target.text.clone(),
            context_before: String::new(),
            context_after: String::new(),
            detached: false,
        };
        return Ok((Scope::Paragraph, anchor));
    };

    let indices: Vec<usize> = match block {
        Some(index) => vec![index],
        None => (0..count).collect(),
    };
    // (block, byte start, byte end)
    let mut matches: Vec<(usize, usize, usize)> = Vec::new();
    for index in indices {
        let text = &blocks[index].text;
        let mut from = 0;
        while let Some(found) = text[from..].find(quote) {
            let at = from + found;
            matches.push((index, at, at + quote.len()));
            let step = text[at..].chars().next().map_or(1, char::len_utf8);
            from = at + step;
            if from > text.len() {
                break;
            }
        }
    }

    if matches.is_empty() {
        let place = block.map(|b| format!(" in block {b}")).unwrap_or_default();
        return Err(Failure::new(
            "quote_not_found",
            format!(
                "Quote \"{}\" was not found{place}.",
                clip_snippet(quote, 48)
            ),
        ));
    }

    let chosen = match occurrence {
        Some(n) if n > matches.len() => {
            let plural = if matches.len() == 1 { "" } else { "s" };
            return Err(Failure::new(
                "occurrence_out_of_range",
                format!(
                    "Occurrence {n} is out of range: \"{}\" matched {} time{plural}.",
                    clip_snippet(quote, 48),
                    matches.len()
                ),
            )
            .with("matches", json!(matches.len())));
        }
        Some(n) => matches[n - 1],
        None if matches.len() > 1 => {
            let listed: Vec<Value> = matches
                .iter()
                .enumerate()
                .map(|(i, &(b, s, e))| {
                    let text = &blocks[b].text;
                    json!({
                        "occurrence": i + 1,
                        "block": b,
                        "start": utf16_offset(text, s),
                        "end": utf16_offset(text, e),
                        "preview": preview_around(text, s, e),
                    })
                })
                .collect();
            return Err(Failure::new(
                "ambiguous_quote",
                format!(
                    "Quote \"{}\" matched {} places; pass block or occurrence (1..{}).",
                    clip_snippet(quote, 48),
                    matches.len(),
                    matches.len()
                ),
            )
            .with("matches", Value::Array(listed)));
        }
        None => matches[0],
    };

    let (index, start, end) = chosen;
    let text = &blocks[index].text;
    let anchor = Anchor {
        block: index,
        start: utf16_offset(text, start),
        end: utf16_offset(text, end),
        quote: quote.to_string(),
        context_before: tail_units(text, start, CONTEXT_CHARS).to_string(),
        context_after: head_units(text, end, CONTEXT_CHARS).to_string(),
        detached: false,
    };
    Ok((Scope::Inline, anchor))
}

fn trimmed(params: &Map<String, Value>, key: &str) -> String {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// Builds a review item from CLI params, as the page's `buildItemFromParams`.
pub fn build_item(
    blocks: &[Block],
    params: &Map<String, Value>,
    default_kind: Kind,
    id: String,
    now: u64,
) -> Result<ReviewItem, Failure> {
    let general = params.get("general").is_some_and(truthy);
    let raw_kind = match params.get("kind") {
        Some(Value::String(tag)) => Some(tag.clone()),
        Some(Value::Null) | None => None,
        Some(other) => Some(other.to_string()),
    };
    let kind = match &raw_kind {
        Some(tag) => Kind::parse(tag),
        None if general => Some(Kind::General),
        None => Some(default_kind),
    };
    let author = Some(trimmed(params, "author")).filter(|a| !a.is_empty());
    let body = trimmed(params, "body");
    let missing_body = || Failure::new("missing_body", "Comment body cannot be empty.");

    let item = |kind, scope, anchor, suggestion| ReviewItem {
        id: id.clone(),
        kind,
        scope,
        body: body.clone(),
        status: Status::Open,
        created_at: now,
        author: author.clone(),
        suggestion,
        anchor,
    };

    match kind {
        Some(Kind::General) => {
            if body.is_empty() {
                return Err(missing_body());
            }
            Ok(item(Kind::General, Scope::Document, None, None))
        }
        Some(Kind::Comment) => {
            if body.is_empty() {
                return Err(missing_body());
            }
            let (scope, anchor) = resolve_anchor(blocks, params)?;
            Ok(item(Kind::Comment, scope, Some(anchor), None))
        }
        Some(Kind::Suggestion) => {
            let Some(replace) = params.get("replace").and_then(Value::as_str) else {
                return Err(Failure::new(
                    "missing_replace",
                    "Suggestion requires replacement text (`replace`).",
                ));
            };
            let (scope, anchor) = resolve_anchor(blocks, params)?;
            if replace == anchor.quote {
                return Err(Failure::new(
                    "no_change",
                    "Replacement text is identical to the quoted text.",
                ));
            }
            Ok(item(
                Kind::Suggestion,
                scope,
                Some(anchor),
                Some(replace.to_string()),
            ))
        }
        None => Err(Failure::new(
            "invalid_kind",
            format!("Unsupported review kind: {}", raw_kind.unwrap_or_default()),
        )),
    }
}

/// JavaScript truthiness for a JSON value.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// Document-level items first (oldest first), then anchored ones in document order.
pub fn partition(reviews: &[ReviewItem], open_only: bool) -> Vec<&ReviewItem> {
    let shown = reviews
        .iter()
        .filter(|item| !open_only || item.status == Status::Open);
    let (mut general, mut anchored): (Vec<_>, Vec<_>) =
        shown.partition(|item| item.scope == Scope::Document);
    general.sort_by_key(|item| item.created_at);
    anchored.sort_by_key(|item| {
        let (block, start) = item
            .anchor
            .as_ref()
            .map_or((usize::MAX, 0), |a| (a.block, a.start));
        (block, start, item.created_at)
    });
    general.extend(anchored);
    general
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub open: usize,
    pub applied: usize,
    pub resolved: usize,
}

pub fn counts(reviews: &[ReviewItem]) -> Counts {
    let of = |status| reviews.iter().filter(|item| item.status == status).count();
    Counts {
        total: reviews.len(),
        open: of(Status::Open),
        applied: of(Status::Applied),
        resolved: of(Status::Resolved),
    }
}

impl Counts {
    pub fn to_json(self) -> Value {
        json!({ "total": self.total, "open": self.open, "applied": self.applied, "resolved": self.resolved })
    }
}

#[cfg(test)]
mod tests {
    use super::super::doc;
    use super::*;

    fn parse_blocks(markdown: &str) -> Vec<Block> {
        doc::blocks(&editor::Editor::decode(markdown))
    }

    fn params(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    const DOC: &str = "# Draft\n\nThis clear opening feels very good and sets a steady rhythm for readers.\n\nThe closing paragraph keeps a steady rhythm all the way to the end.";

    #[test]
    fn hash_matches_the_original() {
        // FNV-1a over UTF-16 of "" and "a", as the original computes them.
        assert_eq!(content_hash(""), "811c9dc5");
        assert_eq!(content_hash("a"), "e40c292c");
    }

    #[test]
    fn quote_anchor_with_context() {
        let blocks = parse_blocks(DOC);
        let (scope, anchor) =
            resolve_anchor(&blocks, &params(json!({ "quote": "very good" }))).unwrap();
        assert_eq!(scope, Scope::Inline);
        assert_eq!(anchor.block, 2);
        assert_eq!(anchor.context_before, "his clear opening feels ");
        assert_eq!(anchor.context_after, " and sets a steady rhyth");
        assert_eq!((anchor.start, anchor.end), (25, 34));
    }

    #[test]
    fn context_is_at_most_24_units() {
        let blocks = parse_blocks(DOC);
        let (_, anchor) = resolve_anchor(&blocks, &params(json!({ "quote": "readers" }))).unwrap();
        assert_eq!(utf16_len(&anchor.context_before), 24);
    }

    #[test]
    fn ambiguous_and_missing_quotes() {
        let blocks = parse_blocks(DOC);
        let err =
            resolve_anchor(&blocks, &params(json!({ "quote": "steady rhythm" }))).unwrap_err();
        assert_eq!(err.code, "ambiguous_quote");
        assert_eq!(err.details["matches"].as_array().unwrap().len(), 2);
        let second = resolve_anchor(
            &blocks,
            &params(json!({ "quote": "steady rhythm", "occurrence": 2 })),
        )
        .unwrap();
        assert_eq!(second.1.block, 4);
        let err = resolve_anchor(&blocks, &params(json!({ "quote": "nope" }))).unwrap_err();
        assert_eq!(err.code, "quote_not_found");
        let err = resolve_anchor(&blocks, &params(json!({ "block": 1 }))).unwrap_err();
        assert_eq!(err.code, "blank_block");
        let err = resolve_anchor(&blocks, &params(json!({ "block": 9 }))).unwrap_err();
        assert_eq!(
            err.message,
            "Block index 9 is out of range (document has 5 blocks, 0..4)."
        );
        let err = resolve_anchor(&blocks, &params(json!({ "block": "2" }))).unwrap_err();
        assert_eq!(err.code, "invalid_block");
        let err =
            resolve_anchor(&blocks, &params(json!({ "quote": "x", "occurrence": 0 }))).unwrap_err();
        assert_eq!(err.code, "invalid_occurrence");
    }

    #[test]
    fn overlapping_matches_count() {
        let blocks = parse_blocks("aaa");
        let err = resolve_anchor(&blocks, &params(json!({ "quote": "aa" }))).unwrap_err();
        assert_eq!(err.details["matches"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn suggestions_need_a_change() {
        let blocks = parse_blocks(DOC);
        let p = params(json!({ "quote": "very good", "replace": "very good" }));
        let err = build_item(&blocks, &p, Kind::Suggestion, "r1".into(), 0).unwrap_err();
        assert_eq!(err.code, "no_change");
        let p = params(json!({ "quote": "very good" }));
        let err = build_item(&blocks, &p, Kind::Suggestion, "r1".into(), 0).unwrap_err();
        assert_eq!(err.code, "missing_replace");
    }

    #[test]
    fn partition_orders_general_then_document_order() {
        let blocks = parse_blocks(DOC);
        let a = build_item(
            &blocks,
            &params(json!({ "block": 4, "body": "x" })),
            Kind::Comment,
            "a".into(),
            1,
        )
        .unwrap();
        let b = build_item(
            &blocks,
            &params(json!({ "general": true, "body": "x" })),
            Kind::Comment,
            "b".into(),
            2,
        )
        .unwrap();
        let c = build_item(
            &blocks,
            &params(json!({ "block": 2, "body": "x" })),
            Kind::Comment,
            "c".into(),
            3,
        )
        .unwrap();
        let all = [a, b, c];
        let ids: Vec<_> = partition(&all, false)
            .iter()
            .map(|i| i.id.as_str())
            .collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }
}
