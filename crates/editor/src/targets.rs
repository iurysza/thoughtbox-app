//! Alternative group target resolution (`doc/target.ts`).

use crate::blocks::{Pos, expand_to_groups_for_scope, locate_group};
use crate::model::{Block, Groups, Run, Scope};
use crate::text::{classify_selection, sentence_at, word_at};

/// What the alternatives panel would work on: an existing group, or a fresh word, sentence
/// or paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub vid: Option<String>,
    pub scope: Scope,
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

fn run_vid_for_scope<'a>(piece: &'a Run, groups: &Groups, scope: Scope) -> Option<&'a str> {
    for v in [&piece.vid, &piece.sentence_vid].into_iter().flatten() {
        if groups.get(v).is_some_and(|g| g.scope == scope) {
            return Some(v.as_str());
        }
    }
    None
}

fn inline_group_at_scope(
    block: &Block,
    groups: &Groups,
    offset: usize,
    scope: Scope,
) -> Option<String> {
    let mut at = 0;
    let mut edge_match: Option<String> = None;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if let Some(v) = run_vid_for_scope(piece, groups, scope) {
            if at <= offset && offset < end {
                return Some(v.to_string());
            }
            if offset == end && edge_match.is_none() {
                edge_match = Some(v.to_string());
            }
        }
        at = end;
    }
    edge_match
}

fn inline_group_over_scope(
    block: &Block,
    groups: &Groups,
    start: usize,
    end: usize,
    scope: Scope,
) -> Option<String> {
    let mut at = 0;
    let mut found: Option<String> = None;
    for piece in &block.runs {
        let piece_end = at + piece.text.len();
        if piece_end > start && at < end {
            match run_vid_for_scope(piece, groups, scope) {
                Some(v) if found.as_deref().is_none_or(|f| f == v) => {
                    found = Some(v.to_string());
                }
                _ => return None,
            }
        }
        at = piece_end;
    }
    let found = found?;
    (expand_to_groups_for_scope(block, groups, start, end, scope) == (start, end)).then_some(found)
}

fn inline_group_over_any(
    block: &Block,
    groups: &Groups,
    start: usize,
    end: usize,
) -> Option<String> {
    inline_group_over_scope(block, groups, start, end, Scope::Word)
        .or_else(|| inline_group_over_scope(block, groups, start, end, Scope::Phrase))
        .or_else(|| inline_group_over_scope(block, groups, start, end, Scope::Sentence))
}

pub fn resolve_target(
    blocks: &[Block],
    groups: &Groups,
    start: Pos,
    end: Pos,
    scope: Option<Scope>,
) -> Option<Target> {
    if start.block != end.block {
        return None;
    }
    let index = start.block;
    let block = blocks.get(index)?;
    if block.runs.is_empty() {
        return None;
    }
    let text = block.text();
    let existing = |vid: &str| -> Option<Target> {
        let place = locate_group(blocks, vid)?;
        Some(Target {
            vid: Some(vid.to_string()),
            scope: groups.get(vid)?.scope,
            block: index,
            start: place.start,
            end: place.end,
            text: text[place.start..place.end].to_string(),
        })
    };
    let fresh = |kind: Scope, s: usize, e: usize| Target {
        vid: None,
        scope: kind,
        block: index,
        start: s,
        end: e,
        text: text[s..e].to_string(),
    };
    let paragraph_group = block.vid.clone().filter(|v| groups.contains(v));
    if scope == Some(Scope::Paragraph) {
        return match paragraph_group {
            Some(v) => existing(&v),
            None => Some(fresh(Scope::Paragraph, 0, text.len())),
        };
    }
    let (mut from, mut to) = (start.offset, end.offset);
    if let Some(scope) = scope {
        if let Some(v) = inline_group_at_scope(block, groups, from, scope) {
            return existing(&v);
        }
        if scope == Scope::Phrase {
            if from < to {
                let (kind, span) = classify_selection(&text, from, to)?;
                if kind == Scope::Phrase {
                    let grown = expand_to_groups_for_scope(
                        block,
                        groups,
                        span.start,
                        span.end,
                        Scope::Phrase,
                    );
                    if let Some(v) =
                        inline_group_over_scope(block, groups, grown.0, grown.1, Scope::Phrase)
                    {
                        return existing(&v);
                    }
                    return Some(fresh(Scope::Phrase, grown.0, grown.1));
                }
            }
            return None;
        }
        let around = if scope == Scope::Sentence {
            sentence_at(&text, from)
        } else {
            word_at(&text, from)
        }?;
        let grown = expand_to_groups_for_scope(block, groups, around.start, around.end, scope);
        if let Some(v) = inline_group_over_scope(block, groups, grown.0, grown.1, scope) {
            return existing(&v);
        }
        return Some(fresh(scope, grown.0, grown.1));
    }
    if from == to {
        if let Some(v) = inline_group_at_scope(block, groups, from, Scope::Word) {
            return existing(&v);
        }
        if let Some(v) = inline_group_at_scope(block, groups, from, Scope::Phrase) {
            return existing(&v);
        }
        if let Some(v) = inline_group_at_scope(block, groups, from, Scope::Sentence) {
            return existing(&v);
        }
        if let Some(v) = paragraph_group {
            return existing(&v);
        }
        let word = word_at(&text, from)?;
        return Some(fresh(Scope::Word, word.start, word.end));
    }
    let selected = &text[from..to];
    from += selected.len() - crate::chars::trim_start(selected).len();
    to = from + crate::chars::trim(selected).len();
    if to <= from {
        return None;
    }
    let grown_inline = expand_to_groups_for_scope(block, groups, from, to, Scope::Phrase);
    if let Some(v) =
        inline_group_over_scope(block, groups, grown_inline.0, grown_inline.1, Scope::Word)
    {
        return existing(&v);
    }
    if let Some(v) =
        inline_group_over_scope(block, groups, grown_inline.0, grown_inline.1, Scope::Phrase)
    {
        return existing(&v);
    }
    let grown_sent = expand_to_groups_for_scope(block, groups, from, to, Scope::Sentence);
    if let Some(v) =
        inline_group_over_scope(block, groups, grown_sent.0, grown_sent.1, Scope::Sentence)
    {
        return existing(&v);
    }
    if let Some(v) = paragraph_group
        && from == 0
        && to == text.len()
    {
        return existing(&v);
    }
    let (classified_scope, span) = classify_selection(&text, from, to)?;
    match classified_scope {
        Scope::Paragraph => match block.vid.as_deref().filter(|v| groups.contains(v)) {
            Some(v) => existing(v),
            None => Some(fresh(Scope::Paragraph, 0, text.len())),
        },
        Scope::Sentence => {
            let grown =
                expand_to_groups_for_scope(block, groups, span.start, span.end, Scope::Sentence);
            if let Some(v) =
                inline_group_over_scope(block, groups, grown.0, grown.1, Scope::Sentence)
            {
                return existing(&v);
            }
            Some(fresh(Scope::Sentence, grown.0, grown.1))
        }
        Scope::Phrase => {
            let grown =
                expand_to_groups_for_scope(block, groups, span.start, span.end, Scope::Phrase);
            if let Some((Scope::Sentence, full_sent)) = classify_selection(&text, grown.0, grown.1)
            {
                if let Some(v) = inline_group_over_scope(
                    block,
                    groups,
                    full_sent.start,
                    full_sent.end,
                    Scope::Sentence,
                ) {
                    return existing(&v);
                }
                return Some(fresh(Scope::Sentence, full_sent.start, full_sent.end));
            }
            if let Some(v) = inline_group_over_scope(block, groups, grown.0, grown.1, Scope::Phrase)
            {
                return existing(&v);
            }
            Some(fresh(Scope::Phrase, grown.0, grown.1))
        }
        Scope::Word => {
            let grown =
                expand_to_groups_for_scope(block, groups, span.start, span.end, Scope::Phrase);
            if let Some(v) = inline_group_over_scope(block, groups, grown.0, grown.1, Scope::Word) {
                return existing(&v);
            }
            if let Some(v) = inline_group_over_scope(block, groups, grown.0, grown.1, Scope::Phrase)
            {
                return existing(&v);
            }
            Some(fresh(Scope::Word, grown.0, grown.1))
        }
    }
}

/// The group under a caret, preferring the narrowest scope (`Word` -> `Sentence` -> `Paragraph`).
/// `on_character`: only a group whose text the caret stands in front of or inside counts
/// (the block caret of Vim and the one Ctrl+N looks at).
pub fn group_at_caret(
    blocks: &[Block],
    groups: &Groups,
    position: Pos,
    on_character: bool,
) -> Option<String> {
    group_at_caret_filtered(blocks, groups, position, on_character, false)
}

/// Like [`group_at_caret`], optionally restricting to groups with more than one variant.
pub fn group_at_caret_filtered(
    blocks: &[Block],
    groups: &Groups,
    position: Pos,
    on_character: bool,
    multi_only: bool,
) -> Option<String> {
    let block = blocks.get(position.block)?;
    let accepts = |v: &str| {
        if multi_only {
            groups.multi(Some(v))
        } else {
            groups.contains(v)
        }
    };
    for scope in [Scope::Word, Scope::Phrase, Scope::Sentence] {
        let mut at = 0;
        for piece in &block.runs {
            let end = at + piece.text.len();
            let hit = if on_character {
                at <= position.offset && position.offset < end
            } else {
                at <= position.offset && position.offset <= end
            };
            if hit
                && let Some(v) = run_vid_for_scope(piece, groups, scope)
                && accepts(v)
            {
                return Some(v.to_string());
            }
            at = end;
        }
    }
    if let Some(v) = &block.vid
        && accepts(v)
    {
        return Some(v.clone());
    }
    None
}

/// The one multi-version group a selection picks out, or None when it touches none or several.
pub fn group_for_selection(
    blocks: &[Block],
    groups: &Groups,
    start: Pos,
    end: Pos,
    cursor: Option<Pos>,
) -> Option<String> {
    if blocks.is_empty() {
        return None;
    }
    let (start, end) = if end < start {
        (end, start)
    } else {
        (start, end)
    };
    let to_block = end.block.min(blocks.len() - 1);
    if start.block > to_block {
        return None;
    }
    if start == end {
        return group_at_caret_filtered(blocks, groups, cursor.unwrap_or(start), true, true);
    }
    if start.block == end.block {
        let block = &blocks[start.block];
        let exact = inline_group_over_any(block, groups, start.offset, end.offset);
        if groups.multi(exact.as_deref()) {
            return exact;
        }
        if groups.multi(block.vid.as_deref()) && start.offset == 0 && end.offset == block.len() {
            return block.vid.clone();
        }
    }
    let mut intersecting: Vec<String> = Vec::new();
    let add = |v: &String, list: &mut Vec<String>| -> bool {
        if !list.contains(v) {
            list.push(v.clone());
        }
        list.len() > 1
    };
    for (b, block) in blocks
        .iter()
        .enumerate()
        .take(to_block + 1)
        .skip(start.block)
    {
        let len = block.len();
        let bs = if b == start.block { start.offset } else { 0 };
        let be = if b == end.block {
            end.offset.min(len)
        } else {
            len
        };
        if let Some(v) = &block.vid
            && groups.multi(Some(v))
            && (len == 0 || be > bs)
            && add(v, &mut intersecting)
        {
            return None;
        }
        if be <= bs {
            continue;
        }
        let mut at = 0;
        for piece in &block.runs {
            let pe = at + piece.text.len();
            if pe > bs && at < be {
                for v in [&piece.sentence_vid, &piece.vid].into_iter().flatten() {
                    if groups.multi(Some(v)) && add(v, &mut intersecting) {
                        return None;
                    }
                }
            }
            at = pe;
        }
    }
    if intersecting.len() == 1 {
        intersecting.pop()
    } else {
        None
    }
}
