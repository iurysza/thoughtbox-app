//! Review comments and suggestions as the document keeps them (the original's
//! `doc/review.ts`): the item model, its `thoughtbox` record form and the anchor remapping that
//! lets an item follow its text through edits.
//!
//! Anchors count UTF-16 code units in a block's text, matching the `thoughtbox` CLI
//! do, so a file written by either reads the same here. An item's anchor is one of:
//!
//! - none: a document-level (`general`) note;
//! - attached: `block`, `start..end` and the `quote` it was made against, with the
//!   `content_hash` of that quote;
//! - detached: the same fields with `detached` set, when the text it pointed at is gone. A
//!   detached anchor re-attaches when its exact quote (and context) comes back, as on undo.

use crate::json::Json;
use crate::model::Block;
use crate::review_texts::{Texts, Units};

/// How much text either side of an inline quote an anchor remembers, in UTF-16 units.
pub const CONTEXT_CHARS: usize = 24;
const CONTEXT_MATCH_MIN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    pub fn parse(tag: &str) -> Option<Kind> {
        match tag {
            "general" => Some(Kind::General),
            "comment" => Some(Kind::Comment),
            "suggestion" => Some(Kind::Suggestion),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    pub fn parse(tag: &str) -> Option<Scope> {
        match tag {
            "document" => Some(Scope::Document),
            "paragraph" => Some(Scope::Paragraph),
            "inline" => Some(Scope::Inline),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    pub fn parse(tag: &str) -> Option<Status> {
        match tag {
            "open" => Some(Status::Open),
            "applied" => Some(Status::Applied),
            "resolved" => Some(Status::Resolved),
            _ => None,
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
    /// FNV-1a hash of the text the item was made against (see [`content_hash`]).
    pub content_hash: String,
    pub context_before: String,
    pub context_after: String,
    pub detached: bool,
}

impl Anchor {
    /// An attached anchor over `quote`, hashed, with no context.
    pub fn new(block: usize, start: usize, end: usize, quote: impl Into<String>) -> Anchor {
        let quote = quote.into();
        Anchor {
            block,
            start,
            end,
            content_hash: content_hash(&quote),
            quote,
            context_before: String::new(),
            context_after: String::new(),
            detached: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewItem {
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    pub body: String,
    pub status: Status,
    /// Milliseconds since the Unix epoch.
    pub created_at: u64,
    pub author: Option<String>,
    pub suggestion: Option<String>,
    pub anchor: Option<Anchor>,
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

fn is_hash(value: &str) -> bool {
    value.len() == 8
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `value` can be a review id: 1 to 32 of `0-9a-zA-Z_-`.
pub fn is_review_id(value: &str) -> bool {
    (1..=32).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !matches!(
            value,
            "constructor"
                | "toString"
                | "valueOf"
                | "hasOwnProperty"
                | "isPrototypeOf"
                | "propertyIsEnumerable"
                | "toLocaleString"
                | "__proto__"
                | "__defineGetter__"
                | "__defineSetter__"
                | "__lookupGetter__"
                | "__lookupSetter__"
        )
}

fn non_negative_integer(value: Option<&Json>) -> Option<usize> {
    let n = value?.as_f64()?;
    (n.is_finite() && n >= 0.0 && n.fract() == 0.0).then_some(n as usize)
}

impl ReviewItem {
    /// The item as the metadata record stores it (the original's `tidyReview` key order).
    pub fn to_json(&self) -> Json {
        let mut item = vec![
            ("id".to_string(), Json::String(self.id.clone())),
            ("kind".to_string(), Json::String(self.kind.tag().into())),
            ("scope".to_string(), Json::String(self.scope.tag().into())),
            ("body".to_string(), Json::String(self.body.clone())),
            ("status".to_string(), Json::String(self.status.tag().into())),
            (
                "createdAt".to_string(),
                Json::Number(self.created_at as f64),
            ),
        ];
        if let Some(author) = self.author.as_deref().map(str::trim)
            && !author.is_empty()
        {
            item.push(("author".to_string(), Json::String(author.to_string())));
        }
        if self.kind == Kind::Suggestion {
            item.push((
                "suggestion".to_string(),
                Json::String(self.suggestion.clone().unwrap_or_default()),
            ));
        }
        if self.scope != Scope::Document
            && let Some(a) = &self.anchor
        {
            let hash = if is_hash(&a.content_hash) {
                a.content_hash.clone()
            } else {
                content_hash(&a.quote)
            };
            let mut anchor = vec![
                ("block".to_string(), Json::Number(a.block as f64)),
                ("start".to_string(), Json::Number(a.start as f64)),
                ("end".to_string(), Json::Number(a.end as f64)),
                ("quote".to_string(), Json::String(a.quote.clone())),
                ("contentHash".to_string(), Json::String(hash)),
            ];
            if !a.context_before.is_empty() {
                anchor.push((
                    "contextBefore".to_string(),
                    Json::String(a.context_before.clone()),
                ));
            }
            if !a.context_after.is_empty() {
                anchor.push((
                    "contextAfter".to_string(),
                    Json::String(a.context_after.clone()),
                ));
            }
            if a.detached {
                anchor.push(("detached".to_string(), Json::Bool(true)));
            }
            item.push(("anchor".to_string(), Json::Object(anchor)));
        }
        Json::Object(item)
    }

    /// Reads one item from a file, or None when it is not a valid item (the original's
    /// `isValidReview`, then `tidyReview`).
    pub fn from_json(value: &Json) -> Option<ReviewItem> {
        if !value.is_object() {
            return None;
        }
        let id = value.get("id")?.as_str().filter(|id| is_review_id(id))?;
        let kind = Kind::parse(value.get("kind")?.as_str()?)?;
        let scope = Scope::parse(value.get("scope")?.as_str()?)?;
        let status = Status::parse(value.get("status")?.as_str()?)?;
        let body = value.get("body")?.as_str()?;
        let author = match value.get("author") {
            None => None,
            Some(Json::String(a)) => Some(a.trim().to_string()).filter(|a| !a.is_empty()),
            Some(_) => return None,
        };
        let created = value.get("createdAt")?.as_f64().filter(|n| n.is_finite())?;
        let item = |anchor, suggestion| ReviewItem {
            id: id.to_string(),
            kind,
            scope,
            body: body.to_string(),
            status,
            created_at: created.trunc().max(0.0) as u64,
            author: author.clone(),
            suggestion,
            anchor,
        };
        if kind == Kind::General {
            return (scope == Scope::Document && !body.trim().is_empty()).then(|| item(None, None));
        }
        if scope == Scope::Document || (kind == Kind::Comment && body.trim().is_empty()) {
            return None;
        }
        let suggestion = match kind {
            Kind::Suggestion => Some(value.get("suggestion")?.as_str()?.to_string()),
            _ => None,
        };
        let raw = value.get("anchor").filter(|a| a.is_object())?;
        let block = non_negative_integer(raw.get("block"))?;
        let start = non_negative_integer(raw.get("start"))?;
        let end = non_negative_integer(raw.get("end")).filter(|e| *e >= start)?;
        let quote = raw.get("quote")?.as_str()?.to_string();
        let text = |key: &str| {
            raw.get(key)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let stored = text("contentHash");
        let anchor = Anchor {
            block,
            start,
            end,
            content_hash: if is_hash(&stored) {
                stored
            } else {
                content_hash(&quote)
            },
            quote,
            context_before: text("contextBefore"),
            context_after: text("contextAfter"),
            detached: matches!(raw.get("detached"), Some(Json::Bool(true))),
        };
        Some(item(Some(anchor), suggestion))
    }
}

/// The valid items of a JSON array, first of each id only (the original's `tidyReviews`).
pub fn tidy_reviews(list: Option<&Json>) -> Vec<ReviewItem> {
    let Some(items) = list.and_then(Json::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<ReviewItem> = Vec::new();
    for item in items.iter().filter_map(ReviewItem::from_json) {
        if !out.iter().any(|seen| seen.id == item.id) {
            out.push(item);
        }
    }
    out
}

/// Drops repeated ids, keeping the first, as `tidy_reviews` does for a file.
pub fn dedupe(list: Vec<ReviewItem>) -> Vec<ReviewItem> {
    let mut out: Vec<ReviewItem> = Vec::with_capacity(list.len());
    for item in list {
        if !out.iter().any(|seen| seen.id == item.id) {
            out.push(item);
        }
    }
    out
}

pub fn reviews_to_json(reviews: &[ReviewItem]) -> Json {
    Json::Array(reviews.iter().map(ReviewItem::to_json).collect())
}

/// Each block's text, as anchors read it.
pub fn block_texts(blocks: &[Block]) -> Vec<String> {
    blocks.iter().map(Block::text).collect()
}

// --- remapping ----------------------------------------------------------------------------

fn units(text: &str) -> Units {
    text.encode_utf16().collect()
}

fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn is_high(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

fn is_low(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

/// Up to `CONTEXT_CHARS` units either side of `start..end`, never splitting a surrogate pair.
fn context_around(text: &[u16], start: usize, end: usize) -> (String, String) {
    let mut from = start.saturating_sub(CONTEXT_CHARS);
    if from > 0 && from < start && is_low(text[from]) {
        from += 1;
    }
    let mut to = (end + CONTEXT_CHARS).min(text.len());
    if to < text.len() && to > end && is_high(text[to - 1]) {
        to -= 1;
    }
    (string(&text[from..start]), string(&text[end..to]))
}

fn common_suffix(a: &[u16], b: &[u16]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

fn common_prefix(a: &[u16], b: &[u16]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hit {
    block: usize,
    start: usize,
    end: usize,
}

fn find_quote(texts: &Texts, quote: &str, from: usize, to: usize) -> Vec<Hit> {
    let len = quote.encode_utf16().count();
    texts
        .find(quote, from, to)
        .into_iter()
        .map(|at| Hit {
            block: at.block,
            start: at.start,
            end: at.start + len,
        })
        .collect()
}

struct Wanted {
    before: Units,
    after: Units,
}

impl Wanted {
    fn of(anchor: &Anchor) -> Wanted {
        Wanted {
            before: units(&anchor.context_before),
            after: units(&anchor.context_after),
        }
    }
}

fn sides(text: &[u16], hit: Hit) -> (&[u16], &[u16]) {
    let before = &text[hit.start.saturating_sub(CONTEXT_CHARS)..hit.start];
    let after = &text[hit.end..(hit.end + CONTEXT_CHARS).min(text.len())];
    (before, after)
}

/// (context score, block distance, offset distance): higher score first, then nearer.
fn score(
    texts: &Texts,
    hit: Hit,
    anchor: &Anchor,
    want: &Wanted,
    target: usize,
) -> (usize, usize, usize) {
    let (before, after) = sides(&texts[hit.block], hit);
    let mut total = 0;
    if !want.before.is_empty() {
        total += common_suffix(before, &want.before);
        if before.ends_with(&want.before) {
            total += 40;
        }
    }
    if !want.after.is_empty() {
        total += common_prefix(after, &want.after);
        if after.starts_with(&want.after) {
            total += 40;
        }
    }
    (
        total,
        hit.block.abs_diff(target),
        hit.start.abs_diff(anchor.start),
    )
}

fn context_confirms(
    texts: &Texts,
    hit: Hit,
    anchor: &Anchor,
    want: &Wanted,
    target: usize,
) -> bool {
    if want.before.is_empty() && want.after.is_empty() {
        return texts.str(hit.block) == anchor.quote || hit.block == target;
    }
    let (before, after) = sides(&texts[hit.block], hit);
    let before_ok = !want.before.is_empty()
        && common_suffix(before, &want.before) >= want.before.len().min(CONTEXT_MATCH_MIN);
    let after_ok = !want.after.is_empty()
        && common_prefix(after, &want.after) >= want.after.len().min(CONTEXT_MATCH_MIN);
    before_ok || after_ok
}

fn pick_best(
    texts: &Texts,
    hits: Vec<Hit>,
    anchor: &Anchor,
    target: usize,
    require_context: bool,
) -> Option<Hit> {
    let want = Wanted::of(anchor);
    let pool: Vec<Hit> = if require_context {
        hits.into_iter()
            .filter(|h| context_confirms(texts, *h, anchor, &want, target))
            .collect()
    } else {
        hits
    };
    if pool.len() < 2 {
        return pool.first().copied();
    }
    let mut scored: Vec<(Hit, (usize, usize, usize))> = pool
        .into_iter()
        .map(|h| (h, score(texts, h, anchor, &want, target)))
        .collect();
    scored.sort_by(|(_, a), (_, b)| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    if require_context && scored[0].1 == scored[1].1 {
        return None;
    }
    Some(scored[0].0)
}

fn attach(texts: &Texts, hit: Hit, quote: &str, hash: &str) -> Anchor {
    let (context_before, context_after) = context_around(&texts[hit.block], hit.start, hit.end);
    Anchor {
        block: hit.block,
        start: hit.start,
        end: hit.end,
        quote: quote.to_string(),
        content_hash: hash.to_string(),
        context_before,
        context_after,
        detached: false,
    }
}

fn expected_hash(anchor: &Anchor) -> String {
    if is_hash(&anchor.content_hash) {
        anchor.content_hash.clone()
    } else {
        content_hash(&anchor.quote)
    }
}

fn detach(anchor: &Anchor) -> Anchor {
    if anchor.detached {
        return anchor.clone();
    }
    Anchor {
        content_hash: expected_hash(anchor),
        detached: true,
        ..anchor.clone()
    }
}

/// The blocks that differ between two versions: `prefix` blocks before them are the same, as
/// are the blocks from `prev_end` (old) and `next_end` (new) on.
struct Edit {
    prefix: usize,
    prev_end: usize,
    next_end: usize,
    delta: isize,
}

fn slice_eq(text: &[u16], start: usize, end: usize, quote: &[u16]) -> bool {
    end <= text.len() && start <= end && text[start..end] == *quote
}

fn remap_inline(anchor: &Anchor, prev: &Texts, next: &Texts, e: &Edit) -> Anchor {
    if anchor.quote.is_empty() {
        return detach(anchor);
    }
    let quote = units(&anchor.quote);
    let hash = expected_hash(anchor);
    let home = anchor.block.min(next.len().saturating_sub(1));
    let attach_at = |hit: Hit| attach(next, hit, &anchor.quote, &hash);

    if anchor.detached {
        return pick_best(
            next,
            find_quote(next, &anchor.quote, 0, next.len()),
            anchor,
            home,
            true,
        )
        .map_or_else(|| anchor.clone(), attach_at);
    }
    if anchor.block < e.prefix
        && next
            .get(anchor.block)
            .is_some_and(|t| slice_eq(t, anchor.start, anchor.end, &quote))
    {
        return anchor.clone();
    }
    if anchor.block >= e.prev_end {
        let mapped = anchor.block as isize + e.delta;
        if mapped >= 0
            && (mapped as usize) < next.len()
            && slice_eq(&next[mapped as usize], anchor.start, anchor.end, &quote)
        {
            if mapped as usize == anchor.block {
                return anchor.clone();
            }
            return attach_at(Hit {
                block: mapped as usize,
                start: anchor.start,
                end: anchor.end,
            });
        }
    }
    if e.prev_end - e.prefix == 1 && e.next_end - e.prefix == 1 && anchor.block == e.prefix {
        let before = &prev[e.prefix];
        let after = &next[e.prefix];
        let shortest = before.len().min(after.len());
        let cp = common_prefix(before, after);
        let cs = common_suffix(&before[cp..], &after[cp..]).min(shortest - cp);
        let prev_edit_end = before.len() - cs;
        let delta = after.len() as isize - before.len() as isize;
        if anchor.end <= cp && slice_eq(after, anchor.start, anchor.end, &quote) {
            return attach_at(Hit {
                block: e.prefix,
                start: anchor.start,
                end: anchor.end,
            });
        }
        if anchor.start >= prev_edit_end {
            let start = anchor.start as isize + delta;
            let end = anchor.end as isize + delta;
            if start >= 0 && slice_eq(after, start as usize, end as usize, &quote) {
                return attach_at(Hit {
                    block: e.prefix,
                    start: start as usize,
                    end: end as usize,
                });
            }
        }
    }
    let local = find_quote(next, &anchor.quote, e.prefix, e.next_end);
    if let Some(hit) = pick_best(next, local, anchor, home, true) {
        return attach_at(hit);
    }
    let global = find_quote(next, &anchor.quote, 0, next.len());
    if let Some(hit) = pick_best(next, global, anchor, home, true) {
        return attach_at(hit);
    }
    detach(anchor)
}

fn remap_paragraph(anchor: &Anchor, suggestion: bool, next: &Texts, e: &Edit) -> Anchor {
    let quote = anchor.quote.as_str();
    let hash = expected_hash(anchor);
    let fresh = |block: usize, quote: String, hash: String| Anchor {
        block,
        start: 0,
        end: next[block].len(),
        quote,
        content_hash: hash,
        context_before: String::new(),
        context_after: String::new(),
        detached: false,
    };
    let whole = |block: usize| fresh(block, next.str(block).to_string(), hash.clone());
    let exact_nearest = |from: usize, to: usize| -> Option<usize> {
        let mut best: Option<usize> = None;
        for (b, text) in next.strs().iter().enumerate().take(to).skip(from) {
            if *text == quote
                && best.is_none_or(|x| b.abs_diff(anchor.block) < x.abs_diff(anchor.block))
            {
                best = Some(b);
            }
        }
        best
    };

    if anchor.detached {
        let found = if quote.is_empty() {
            None
        } else {
            exact_nearest(0, next.len())
        };
        return found.map_or_else(|| anchor.clone(), whole);
    }
    if anchor.block < e.prefix && next.get(anchor.block).is_some_and(|t| !t.is_empty()) {
        return anchor.clone();
    }
    if anchor.block >= e.prev_end {
        let mapped = anchor.block as isize + e.delta;
        if mapped >= 0 && (mapped as usize) < next.len() && !next[mapped as usize].is_empty() {
            if mapped as usize == anchor.block {
                return anchor.clone();
            }
            return fresh(mapped as usize, anchor.quote.clone(), hash.clone());
        }
    }
    if !quote.is_empty()
        && let Some(b) = exact_nearest(e.prefix, e.next_end)
    {
        return whole(b);
    }
    if !suggestion {
        let rehash = |b: usize| {
            let text = next.str(b).to_string();
            let hash = content_hash(&text);
            fresh(b, text, hash)
        };
        if e.prev_end - e.prefix == e.next_end - e.prefix
            && next.get(anchor.block).is_some_and(|t| !t.is_empty())
        {
            return rehash(anchor.block);
        }
        if e.prev_end - e.prefix == 1
            && e.next_end - e.prefix > 1
            && anchor.block == e.prefix
            && let Some(b) = (e.prefix..e.next_end).find(|b| !next[*b].is_empty())
        {
            return rehash(b);
        }
    }
    if !quote.is_empty()
        && let Some(b) = exact_nearest(0, next.len())
    {
        return whole(b);
    }
    detach(anchor)
}

/// The items after the text went from `prev` to `next` (block texts): each anchor follows its
/// text, re-attaches where its quote came back, or detaches (the original's `remapReviews`).
pub fn remap_reviews(reviews: &[ReviewItem], prev: &[String], next: &[String]) -> Vec<ReviewItem> {
    remap_strs(
        reviews,
        prev.iter().map(String::as_str).collect(),
        next.iter().map(String::as_str).collect(),
    )
}

fn remap_strs(reviews: &[ReviewItem], prev: Vec<&str>, next: Vec<&str>) -> Vec<ReviewItem> {
    if reviews.is_empty() || prev == next {
        return reviews.to_vec();
    }
    let shortest = prev.len().min(next.len());
    let prefix = (0..shortest).take_while(|i| prev[*i] == next[*i]).count();
    let suffix = (0..shortest - prefix)
        .take_while(|i| prev[prev.len() - 1 - i] == next[next.len() - 1 - i])
        .count();
    let edit = Edit {
        prefix,
        prev_end: prev.len() - suffix,
        next_end: next.len() - suffix,
        delta: next.len() as isize - prev.len() as isize,
    };
    remap_edit(reviews, prev, next, &edit)
}

/// `remap_reviews` when only block `index` changed, from `prev[index]` to `text`.
pub(crate) fn remap_one_block(
    reviews: &[ReviewItem],
    prev: Vec<&str>,
    index: usize,
    text: &str,
) -> Vec<ReviewItem> {
    if reviews.is_empty() || prev[index] == text {
        return reviews.to_vec();
    }
    let mut next = prev.clone();
    next[index] = text;
    let edit = Edit {
        prefix: index,
        prev_end: index + 1,
        next_end: index + 1,
        delta: 0,
    };
    remap_edit(reviews, prev, next, &edit)
}

fn remap_edit(
    reviews: &[ReviewItem],
    prev: Vec<&str>,
    next: Vec<&str>,
    edit: &Edit,
) -> Vec<ReviewItem> {
    let (prev, next) = (Texts::new(prev), Texts::new(next));
    reviews
        .iter()
        .map(|item| {
            let Some(anchor) = item
                .anchor
                .as_ref()
                .filter(|_| item.scope != Scope::Document)
            else {
                return item.clone();
            };
            let moved = if item.scope == Scope::Paragraph {
                remap_paragraph(anchor, item.kind == Kind::Suggestion, &next, edit)
            } else {
                remap_inline(anchor, &prev, &next, edit)
            };
            ReviewItem {
                anchor: Some(moved),
                ..item.clone()
            }
        })
        .collect()
}

/// `remap_reviews` over two versions of the blocks.
pub fn remap_reviews_blocks(
    reviews: &[ReviewItem],
    prev: &[Block],
    next: &[Block],
) -> Vec<ReviewItem> {
    if reviews.is_empty() {
        return Vec::new();
    }
    remap_reviews(reviews, &block_texts(prev), &block_texts(next))
}

/// Whether the text under an attached item still reads as it did when it was made.
pub fn anchor_holds(item: &ReviewItem, blocks: &[Block]) -> bool {
    let Some(anchor) = item.anchor.as_ref().filter(|a| !a.detached) else {
        return false;
    };
    let Some(block) = blocks.get(anchor.block) else {
        return false;
    };
    let text = units(&block.text());
    let (start, end) = if item.scope == Scope::Paragraph {
        (0, text.len())
    } else {
        (anchor.start, anchor.end)
    };
    end <= text.len()
        && start <= end
        && string(&text[start..end]) == anchor.quote
        && content_hash(&anchor.quote) == expected_hash(anchor)
}

/// Converts a UTF-16 code-unit offset inside `text` to its exact UTF-8 byte offset,
/// returning `None` if out of bounds or landing inside a surrogate pair.
fn utf16_to_byte(text: &str, target_u16: usize) -> Option<usize> {
    let mut u16_pos = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos == target_u16 {
            return Some(byte_idx);
        }
        if u16_pos > target_u16 {
            return None;
        }
        u16_pos += ch.len_utf16();
    }
    (u16_pos == target_u16).then_some(text.len())
}

/// Resolves an anchored [`ReviewItem`] to its exact UTF-8 byte range in `doc_text`.
///
/// Uses the anchor's UTF-16 `start..end` inside `anchor.block` first (preserving exact
/// occurrence identity on duplicate words and non-ASCII/emoji text), falling back only
/// within `anchor.block` if offsets were uninitialized or drifted. Never matches across
/// unrelated blocks or when `anchor.detached` is set.
pub fn resolve_byte_range(
    lines: &[crate::Line],
    doc_text: &str,
    item: &ReviewItem,
) -> Result<std::ops::Range<usize>, &'static str> {
    let Some(anchor) = item
        .anchor
        .as_ref()
        .filter(|_| item.scope != Scope::Document)
    else {
        return Err("Document note has no text anchor");
    };
    if anchor.detached {
        return Err("Quote detached after the paragraph changed");
    }
    let Some(line) = lines.get(anchor.block) else {
        return Err("Target paragraph no longer exists");
    };
    let block_text = &doc_text[line.range.clone()];
    if item.scope == Scope::Paragraph {
        if item.kind == Kind::Suggestion && !anchor.quote.is_empty() && block_text != anchor.quote {
            return Err("Paragraph changed since this suggestion was made");
        }
        return Ok(line.range.clone());
    }
    if anchor.quote.is_empty() {
        return Err("Suggestion quote is empty");
    }
    if let (Some(bs), Some(be)) = (
        utf16_to_byte(block_text, anchor.start),
        utf16_to_byte(block_text, anchor.end),
    ) && bs <= be
        && block_text.get(bs..be) == Some(anchor.quote.as_str())
    {
        return Ok((line.range.start + bs)..(line.range.start + be));
    }
    let mut matches: Vec<usize> = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = block_text[from..].find(anchor.quote.as_str()) {
        let at = from + rel;
        matches.push(at);
        let step = block_text[at..].chars().next().map_or(1, char::len_utf8);
        from = at + step;
        if from > block_text.len() {
            break;
        }
    }
    let chosen = match matches.as_slice() {
        [] => return Err("Quote no longer matches this paragraph"),
        [only] => *only,
        [first, ..] => {
            let approx = utf16_to_byte(block_text, anchor.start).unwrap_or(0);
            matches
                .iter()
                .copied()
                .min_by_key(|&at| {
                    let before_match = !anchor.context_before.is_empty()
                        && block_text[..at].ends_with(anchor.context_before.as_str());
                    let after_match = !anchor.context_after.is_empty()
                        && block_text[at + anchor.quote.len()..]
                            .starts_with(anchor.context_after.as_str());
                    let ctx_miss = usize::from(!before_match) + usize::from(!after_match);
                    (ctx_miss, at.abs_diff(approx))
                })
                .unwrap_or(*first)
        }
    };
    Ok((line.range.start + chosen)..(line.range.start + chosen + anchor.quote.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn inline(id: &str, block: usize, text: &str, quote: &str) -> ReviewItem {
        let u = units(text);
        let q = units(quote);
        let start = (0..=u.len() - q.len())
            .find(|i| u[*i..*i + q.len()] == *q)
            .unwrap();
        let (context_before, context_after) = context_around(&u, start, start + q.len());
        ReviewItem {
            id: id.into(),
            kind: Kind::Comment,
            scope: Scope::Inline,
            body: "note".into(),
            status: Status::Open,
            created_at: 1,
            author: None,
            suggestion: None,
            anchor: Some(Anchor {
                context_before,
                context_after,
                ..Anchor::new(block, start, start + q.len(), quote)
            }),
        }
    }

    fn paragraph(id: &str, block: usize, text: &str, suggestion: bool) -> ReviewItem {
        ReviewItem {
            id: id.into(),
            kind: if suggestion {
                Kind::Suggestion
            } else {
                Kind::Comment
            },
            scope: Scope::Paragraph,
            body: "note".into(),
            status: Status::Open,
            created_at: 1,
            author: None,
            suggestion: suggestion.then(|| "new".to_string()),
            anchor: Some(Anchor::new(block, 0, units(text).len(), text)),
        }
    }

    fn anchor(item: &ReviewItem) -> &Anchor {
        item.anchor.as_ref().unwrap()
    }

    #[test]
    fn hash_matches_the_original() {
        assert_eq!(content_hash(""), "811c9dc5");
        assert_eq!(content_hash("a"), "e40c292c");
    }

    #[test]
    fn typing_before_an_inline_quote_shifts_it() {
        let prev = texts(&["The quick brown fox."]);
        let next = texts(&["The very quick brown fox."]);
        let out = remap_reviews(&[inline("a", 0, &prev[0], "brown")], &prev, &next);
        let a = anchor(&out[0]);
        assert_eq!((a.block, a.start, a.end, a.detached), (0, 15, 20, false));
        assert_eq!(a.context_before, "The very quick ");
    }

    #[test]
    fn typing_after_an_inline_quote_keeps_it() {
        let prev = texts(&["The quick brown fox."]);
        let next = texts(&["The quick brown fox jumps."]);
        let item = inline("a", 0, &prev[0], "quick");
        let out = remap_reviews(std::slice::from_ref(&item), &prev, &next);
        assert_eq!((anchor(&out[0]).start, anchor(&out[0]).end), (4, 9));
    }

    #[test]
    fn new_lines_above_move_the_block() {
        let prev = texts(&["One.", "", "Two words here."]);
        let next = texts(&["Zero.", "", "One.", "", "Two words here."]);
        let out = remap_reviews(
            &[
                inline("a", 2, &prev[2], "words"),
                paragraph("p", 0, "One.", false),
            ],
            &prev,
            &next,
        );
        assert_eq!(anchor(&out[0]).block, 4);
        assert_eq!(anchor(&out[1]).block, 2);
        assert!(!anchor(&out[1]).detached);
    }

    #[test]
    fn deleting_the_quote_detaches_and_restoring_reattaches() {
        let prev = texts(&["Keep this phrase intact."]);
        let next = texts(&["Keep intact."]);
        let item = inline("a", 0, &prev[0], "this phrase");
        let gone = remap_reviews(std::slice::from_ref(&item), &prev, &next);
        assert!(anchor(&gone[0]).detached);
        let back = remap_reviews(&gone, &next, &prev);
        let a = anchor(&back[0]);
        assert!(!a.detached);
        assert_eq!((a.start, a.end), (5, 16));
    }

    #[test]
    fn edited_paragraph_suggestion_detaches_but_comment_follows() {
        let prev = texts(&["A paragraph."]);
        let next = texts(&["A changed paragraph."]);
        let out = remap_reviews(
            &[
                paragraph("s", 0, "A paragraph.", true),
                paragraph("c", 0, "A paragraph.", false),
            ],
            &prev,
            &next,
        );
        assert!(anchor(&out[0]).detached);
        let c = anchor(&out[1]);
        assert!(!c.detached);
        assert_eq!(c.quote, "A changed paragraph.");
        assert_eq!(c.content_hash, content_hash("A changed paragraph."));
    }

    #[test]
    fn utf16_offsets() {
        let prev = texts(&["😀 smile"]);
        let next = texts(&["😀😀 smile"]);
        let item = inline("a", 0, &prev[0], "smile");
        assert_eq!(anchor(&item).start, 3);
        let out = remap_reviews(&[item], &prev, &next);
        assert_eq!((anchor(&out[0]).start, anchor(&out[0]).end), (5, 10));
    }

    #[test]
    fn json_round_trip_and_validation() {
        let item = ReviewItem {
            author: Some("  Ann ".into()),
            ..inline("r1", 0, "Hello there world", "there")
        };
        let json = crate::json::stringify(&item.to_json());
        assert_eq!(
            json,
            "{\"id\":\"r1\",\"kind\":\"comment\",\"scope\":\"inline\",\"body\":\"note\",\"status\":\"open\",\"createdAt\":1,\"author\":\"Ann\",\"anchor\":{\"block\":0,\"start\":6,\"end\":11,\"quote\":\"there\",\"contentHash\":\"".to_string()
                + &content_hash("there")
                + "\",\"contextBefore\":\"Hello \",\"contextAfter\":\" world\"}}"
        );
        let back = ReviewItem::from_json(&crate::json::parse(&json).unwrap()).unwrap();
        assert_eq!(back.author.as_deref(), Some("Ann"));
        assert_eq!(back.anchor, item.anchor);
        let list = crate::json::parse(&format!(
            "[{json},{json},{{\"id\":\"bad id\"}},{{\"id\":\"g\",\"kind\":\"general\",\"scope\":\"document\",\"body\":\" \",\"status\":\"open\",\"createdAt\":0}}]"
        ))
        .unwrap();
        assert_eq!(tidy_reviews(Some(&list)).len(), 1);
    }

    #[test]
    fn anchor_holds_checks_text_and_hash() {
        let blocks = vec![crate::blocks::with_runs(
            crate::model::BlockKind::P,
            None,
            vec![crate::model::Run::plain("Hello there")],
        )];
        let item = inline("a", 0, "Hello there", "there");
        assert!(anchor_holds(&item, &blocks));
        let moved = ReviewItem {
            anchor: Some(Anchor::new(0, 0, 5, "there")),
            ..item
        };
        assert!(!anchor_holds(&moved, &blocks));
    }

    #[test]
    fn resolve_byte_range_handles_duplicates_utf16_rich_blocks_and_guards() {
        // Duplicate quote in the same paragraph: occurrence 2 must resolve to the second "the",
        // NOT the first!
        let mut ed = crate::Editor::decode("the cat and the dog");
        let second_start = "the cat and ".encode_utf16().count();
        let second_end = second_start + "the".encode_utf16().count();
        let dup_item = ReviewItem {
            id: "r-dup".into(),
            kind: Kind::Suggestion,
            scope: Scope::Inline,
            body: "Second article".into(),
            status: Status::Open,
            created_at: 1,
            author: None,
            suggestion: Some("a".into()),
            anchor: Some(Anchor::new(0, second_start, second_end, "the")),
        };
        let range = resolve_byte_range(&ed.lines(), ed.text(), &dup_item).unwrap();
        assert_eq!(range, 12..15);
        assert!(ed.replace_range(range, "a"));
        assert_eq!(ed.text(), "the cat and a dog");

        // Non-ASCII / emoji UTF-16 surrogate pair offsets.
        let mut emoji_ed = crate::Editor::decode("Olá 😀 mundo");
        let start16 = "Olá 😀 ".encode_utf16().count();
        let end16 = start16 + "mundo".encode_utf16().count();
        let emoji_item = ReviewItem {
            id: "r-emoji".into(),
            kind: Kind::Suggestion,
            scope: Scope::Inline,
            body: "English".into(),
            status: Status::Open,
            created_at: 1,
            author: None,
            suggestion: Some("world".into()),
            anchor: Some(Anchor::new(0, start16, end16, "mundo")),
        };
        let er = resolve_byte_range(&emoji_ed.lines(), emoji_ed.text(), &emoji_item).unwrap();
        assert!(emoji_ed.replace_range(er, "world"));
        assert_eq!(emoji_ed.text(), "Olá 😀 world");

        // Multi-run formatted quote, heading, bullet list, quote, and table cell.
        let mut rich = crate::Editor::decode(
            "# Draft Title\n\n- bullet **item** here\n\n> quoted line\n\n| Col A | Col B |\n| --- | --- |\n| bad | good |",
        );
        for (block_idx, quote, rep) in [
            (0usize, "Title", "Heading"),
            (2usize, "item here", "entry now"),
            (4usize, "quoted", "cited"),
            (7usize, "bad", "fixed"),
        ] {
            let lines = rich.lines();
            let line_text = &rich.text()[lines[block_idx].range.clone()];
            let byte_pos = line_text.find(quote).expect("quote in block");
            let u16_s = line_text[..byte_pos].encode_utf16().count();
            let u16_e = u16_s + quote.encode_utf16().count();
            let item = ReviewItem {
                id: format!("r-{block_idx}"),
                kind: Kind::Suggestion,
                scope: Scope::Inline,
                body: "update".into(),
                status: Status::Open,
                created_at: 1,
                author: None,
                suggestion: Some(rep.into()),
                anchor: Some(Anchor::new(block_idx, u16_s, u16_e, quote)),
            };
            let range = resolve_byte_range(&lines, rich.text(), &item).unwrap();
            assert!(rich.replace_range(range, rep));
        }
        assert!(rich.markdown().contains("# Draft Heading"));
        assert!(rich.markdown().contains("- bullet entry now"));
        assert!(rich.markdown().contains("> cited line"));
        assert!(rich.markdown().contains("| fixed | good |"));

        // Detached anchor refuses and NEVER matches another block containing the same word.
        let two_blocks = crate::Editor::decode("First paragraph.\n\nSecond word here.");
        let detached_item = ReviewItem {
            id: "r-det".into(),
            kind: Kind::Suggestion,
            scope: Scope::Inline,
            body: "gone".into(),
            status: Status::Open,
            created_at: 1,
            author: None,
            suggestion: Some("changed".into()),
            anchor: Some(Anchor {
                detached: true,
                ..Anchor::new(0, 0, 4, "word")
            }),
        };
        assert_eq!(
            resolve_byte_range(&two_blocks.lines(), two_blocks.text(), &detached_item),
            Err("Quote detached after the paragraph changed")
        );

        // Paragraph suggestion refuses if paragraph text has diverged.
        let edited_para = crate::Editor::decode("Original text plus edits.");
        let para_item = paragraph("r-para", 0, "Original text", true);
        assert_eq!(
            resolve_byte_range(&edited_para.lines(), edited_para.text(), &para_item),
            Err("Paragraph changed since this suggestion was made")
        );
    }
}
