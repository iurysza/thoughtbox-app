//! Pure Lab feedback helpers: tautology filtering (`clean_reason`), deterministic length
//! metrics (`long_metrics`), and pass-aware card hints.

use crate::lab::{LabKind, family_hint};
use crate::studio;

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Pass-aware card hint for Reading and Proposal phases.
pub const fn pass_hint(kind: LabKind) -> &'static str {
    match kind {
        LabKind::Filler => "Softeners and padding you can cut. Click a mark to dismiss.",
        LabKind::Long => "Hover a mark to see length. Click to dismiss.",
        _ => family_hint(kind.family()),
    }
}

/// Pass-aware fallback hint when walking an item that has no specific note.
pub const fn walk_hint(kind: LabKind) -> &'static str {
    match kind {
        LabKind::Filler => "Hedge or filler. Press D to dismiss.",
        _ => "Press D to dismiss, or N for next.",
    }
}

fn normalize_reason(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        let ch = match ch {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            c if c.is_whitespace() => {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
                continue;
            }
            c => c.to_ascii_lowercase(),
        };
        out.push(ch);
        prev_space = false;
    }
    out.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '.' | '!' | '?' | ',' | ':' | ';' | '"' | '\'')
    })
    .to_string()
}

/// Filters empty or category-tautological reasons for a Lab pass.
pub fn clean_reason(kind: LabKind, raw: &str) -> Option<String> {
    if matches!(kind, LabKind::Trim(_) | LabKind::Filler | LabKind::Long) {
        return None;
    }
    let cleaned: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return None;
    }
    let norm = normalize_reason(&cleaned);
    if norm.is_empty() {
        return None;
    }
    let tautology = match kind {
        LabKind::Typos => {
            const EXACT: &[&str] = &[
                "typo",
                "typo fix",
                "typographical error",
                "spelling",
                "spelling error",
                "spelling mistake",
                "misspelling",
                "misspelled",
                "misspelled word",
                "misspelt",
                "misspelt word",
                "wrong spelling",
                "incorrect spelling",
                "doubled word",
                "repeated word",
                "duplicate word",
                "duplicated word",
                "word repeated",
                "word doubled",
                "punctuation",
                "punctuation error",
                "punctuation mistake",
                "punctuation slip",
                "punctuation typo",
                "grammar",
                "grammar error",
                "grammatical error",
                "mistake",
                "error",
                "fix",
                "fix typo",
                "correction",
                "corrected",
            ];
            let words = norm.split_whitespace().count();
            EXACT.contains(&norm.as_str())
                || (words <= 3
                    && (norm.starts_with("misspelled ")
                        || norm.starts_with("misspelt ")
                        || norm.starts_with("typo ")
                        || norm.starts_with("typo: ")
                        || norm.starts_with("doubled ")
                        || norm.starts_with("repeated ")))
        }
        LabKind::Weak => {
            const EXACT: &[&str] = &[
                "weak",
                "weak sentence",
                "weakest sentence",
                "weak writing",
                "weak prose",
                "weak point",
                "weak phrasing",
                "weak wording",
                "this sentence is weak",
                "sentence is weak",
                "a weak sentence",
                "could be stronger",
                "needs to be stronger",
                "not very strong",
                "lacks strength",
                "adds little",
                "says little",
                "unnecessary",
                "unnecessary sentence",
                "can be cut",
                "could be cut",
                "consider cutting",
                "can be dropped",
                "could be dropped",
                "low impact",
                "filler sentence",
            ];
            EXACT.contains(&norm.as_str())
        }
        LabKind::Convoluted => {
            const EXACT: &[&str] = &[
                "convoluted",
                "convoluted sentence",
                "convoluted phrasing",
                "convoluted wording",
                "convoluted structure",
                "this sentence is convoluted",
                "sentence is convoluted",
                "too convoluted",
                "hard to read",
                "hard to follow",
                "difficult to read",
                "difficult to follow",
                "confusing",
                "confusing sentence",
                "unclear",
                "unclear sentence",
                "wordy",
                "wordy sentence",
                "awkward",
                "awkward phrasing",
                "clunky",
                "tangled",
                "tangled phrasing",
                "complex",
                "complex sentence",
                "overly complex",
                "convoluted phrasing; untangle into direct clauses",
            ];
            EXACT.contains(&norm.as_str())
        }
        LabKind::Tone => {
            const EXACT: &[&str] = &[
                "tone",
                "tone mismatch",
                "tone clash",
                "wrong tone",
                "off tone",
                "off-tone",
                "inconsistent tone",
                "doesn't fit the tone",
                "doesnt fit the tone",
                "does not fit the tone",
                "doesn't fit",
                "doesnt fit",
                "does not fit",
                "clashes with tone",
                "clashes with the tone",
                "register clash",
                "register mismatch",
                "out of place",
                "sounds off",
                "doesn't match the tone",
                "does not match the tone",
            ];
            EXACT.contains(&norm.as_str())
        }
        LabKind::Trim(_) | LabKind::Filler | LabKind::Long => true,
    };
    (!tautology).then_some(cleaned)
}

/// Deterministic length and clause metrics for a `LabKind::Long` passage:
/// `"42 words · 4 clauses"` when clause count >= 2, else `"42 words"`.
pub fn long_metrics(text: &str) -> Option<String> {
    let words = studio::count_words(text);
    if words == 0 {
        return None;
    }
    let clauses = count_clauses(text);
    if clauses >= 2 {
        Some(format!(
            "{words} word{} \u{b7} {clauses} clauses",
            plural(words)
        ))
    } else {
        Some(format!("{words} word{}", plural(words)))
    }
}

fn count_clauses(text: &str) -> usize {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut clauses = 0usize;
    let mut seg_start = 0usize;
    for (idx, &(byte_i, ch)) in chars.iter().enumerate() {
        let prev = idx.checked_sub(1).map(|i| chars[i].1);
        let next = chars.get(idx + 1).map(|&(_, c)| c);
        let is_break = match ch {
            ';' | '\u{2014}' => true,
            ',' => {
                !(prev.is_some_and(|c| c.is_ascii_digit())
                    && next.is_some_and(|c| c.is_ascii_digit()))
            }
            ':' => next.is_some_and(char::is_whitespace),
            '\u{2013}' => {
                prev.is_some_and(char::is_whitespace) && next.is_some_and(char::is_whitespace)
            }
            _ => false,
        };
        if is_break {
            if studio::count_words(&text[seg_start..byte_i]) > 0 {
                clauses += 1;
            }
            seg_start = byte_i + ch.len_utf8();
        }
    }
    if studio::count_words(&text[seg_start..]) > 0 {
        clauses += 1;
    }
    clauses
}
