//! Words, sentences and articles (the original's `doc/text.ts`). Offsets are UTF-8 bytes.

use crate::chars::{is_letter, is_letter_or_number, is_space, is_word_char, trim_end};
use crate::model::Scope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub start: usize,
    pub end: usize,
}

pub fn count_words(text: &str) -> usize {
    text.split(is_space).filter(|w| !w.is_empty()).count()
}

/// Words: letters, digits and marks, with apostrophes and hyphens between them.
fn words(text: &str) -> Vec<TextSpan> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_word_char(chars[i].1) {
            i += 1;
            continue;
        }
        let start = chars[i].0;
        while i < chars.len() && is_word_char(chars[i].1) {
            i += 1;
        }
        while i + 1 < chars.len()
            && matches!(chars[i].1, '\'' | '’' | '-')
            && is_word_char(chars[i + 1].1)
        {
            i += 1;
            while i < chars.len() && is_word_char(chars[i].1) {
                i += 1;
            }
        }
        let end = chars.get(i).map_or(text.len(), |c| c.0);
        found.push(TextSpan { start, end });
    }
    found
}

pub fn word_at(text: &str, offset: usize) -> Option<TextSpan> {
    let mut reach = offset;
    while reach > 0 && reach <= text.len() && text.is_char_boundary(reach) {
        let Some(c) = text[..reach].chars().next_back() else {
            break;
        };
        if is_space(c) || is_word_char(c) {
            break;
        }
        reach -= c.len_utf8();
    }
    for w in words(text) {
        if w.start > offset {
            return None;
        }
        if offset <= w.end || reach == w.end {
            return Some(w);
        }
    }
    None
}

/// Whether `text[start..end]` contains at least one complete word, using the same word
/// boundaries as [`word_at`].
pub fn contains_complete_word(text: &str, start: usize, end: usize) -> bool {
    start < end
        && words(text)
            .into_iter()
            .any(|w| start <= w.start && w.end <= end)
}

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "no", "inc", "ltd", "co", "fig",
    "gen", "gov", "sen", "rep", "mt",
];

fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}
fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | ')' | ']')
}

fn opens_sentence(next: &str) -> bool {
    let rest = next.trim_start_matches(['"', '\'', '“', '‘', '(', '[']);
    rest.chars()
        .next()
        .is_some_and(|c| c.is_uppercase() || (c.is_numeric() && !c.is_alphabetic()))
}

fn ends_sentence(text: &str, terminator_start: usize, terminator: &str) -> bool {
    if !terminator.starts_with('.') || terminator.trim_end_matches(is_closer) != "." {
        return true;
    }
    let before = &text[..terminator_start];
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_letter_or_number(*c) || *c == '.')
        .last()
        .map(|(i, _)| i);
    let Some(ws) = word_start else { return true };
    let word = &before[ws..];
    let mut chars = word.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_uppercase()
    {
        return false;
    }
    if word.contains('.') {
        return false;
    }
    !ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

pub fn sentences(text: &str) -> Vec<TextSpan> {
    let mut ranges = Vec::new();
    let Some(mut start) = text
        .char_indices()
        .find(|(_, c)| !is_space(*c))
        .map(|(i, _)| i)
    else {
        return ranges;
    };
    let mut search = start;
    while let Some(m_start) = text[search..]
        .char_indices()
        .find(|(_, c)| is_terminator(*c))
        .map(|(i, _)| search + i)
    {
        let mut end = m_start;
        for c in text[m_start..].chars() {
            if is_terminator(c) {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        for c in text[end..].chars() {
            if is_closer(c) {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        let rest = &text[end..];
        let gap = rest.len() - rest.trim_start_matches(is_space).len();
        if gap == 0 {
            if rest.is_empty() {
                break;
            }
            search = end;
            continue;
        }
        let next = &rest[gap..];
        if next.is_empty() {
            break;
        }
        if !opens_sentence(next) || !ends_sentence(text, m_start, &text[m_start..end]) {
            search = end;
            continue;
        }
        ranges.push(TextSpan { start, end });
        start = end + gap;
        search = start;
    }
    ranges.push(TextSpan {
        start,
        end: trim_end(text).len(),
    });
    ranges
}

pub fn sentence_at(text: &str, offset: usize) -> Option<TextSpan> {
    let all = sentences(text);
    let mut found = None;
    for r in &all {
        if r.start > offset {
            break;
        }
        found = Some(*r);
    }
    found.or_else(|| all.first().copied())
}

/// Classifies a non-empty selection inside a single paragraph into its natural scope and
/// clean word-bounded span:
///
/// - Minimal scope is always a whole `Word` (partial-word selections expand cleanly to the
///   containing word; punctuation-only selections snap to an adjacent word if one touches).
/// - Multi-word selections strictly inside one sentence resolve to `Phrase` (snapped to whole
///   words so trailing sentence punctuation and outer spaces stay outside).
/// - Selections covering all words of a single sentence (with or without its trailing
///   terminal punctuation) resolve to `Sentence` (the full sentence including punctuation).
/// - Selections spanning multiple sentences in the paragraph resolve to `Paragraph`.
pub fn classify_selection(text: &str, start: usize, end: usize) -> Option<(Scope, TextSpan)> {
    if start >= end || end > text.len() {
        return None;
    }
    let selected = &text[start..end];
    let lead = selected.len() - crate::chars::trim_start(selected).len();
    let s = start + lead;
    let e = s + crate::chars::trim(selected).len();
    if e <= s {
        return None;
    }
    let all_words = words(text);
    let mut first_word: Option<TextSpan> = None;
    let mut last_word: Option<TextSpan> = None;
    let mut sel_word_count = 0usize;
    for w in &all_words {
        if w.end > s && w.start < e {
            first_word.get_or_insert(*w);
            last_word = Some(*w);
            sel_word_count += 1;
        }
    }
    let (Some(w_first), Some(w_last)) = (first_word, last_word) else {
        let fallback = word_at(text, s).or_else(|| word_at(text, e))?;
        return Some((Scope::Word, fallback));
    };
    let all_sentences = sentences(text);
    let touched: Vec<TextSpan> = all_sentences
        .iter()
        .copied()
        .filter(|r| r.end > w_first.start && r.start < w_last.end)
        .collect();
    if touched.len() > 1 {
        return Some((
            Scope::Paragraph,
            TextSpan {
                start: 0,
                end: text.len(),
            },
        ));
    }
    if let Some(sent) = touched.first().copied() {
        let mut sent_first_word: Option<TextSpan> = None;
        let mut sent_last_word: Option<TextSpan> = None;
        for w in &all_words {
            if w.start >= sent.start && w.end <= sent.end {
                sent_first_word.get_or_insert(*w);
                sent_last_word = Some(*w);
            }
        }
        if sel_word_count == 1 {
            // A 1-word sentence selected with its terminal punctuation (e.g. `"One."`) is a
            // Sentence; selecting just `"One"` stays Word.
            if sent_first_word == Some(w_first)
                && sent_last_word == Some(w_last)
                && s <= sent.start
                && e >= sent.end
                && sent.end > w_last.end
            {
                return Some((Scope::Sentence, sent));
            }
            return Some((Scope::Word, w_first));
        }
        if sent_first_word == Some(w_first) && sent_last_word == Some(w_last) {
            return Some((Scope::Sentence, sent));
        }
        return Some((
            Scope::Phrase,
            TextSpan {
                start: w_first.start,
                end: w_last.end,
            },
        ));
    }
    let scope = if sel_word_count > 1 {
        Scope::Phrase
    } else {
        Scope::Word
    };
    Some((
        scope,
        TextSpan {
            start: w_first.start,
            end: w_last.end,
        },
    ))
}

pub fn scope_of_selection(text: &str, start: usize, end: usize) -> Scope {
    classify_selection(text, start, end).map_or(Scope::Word, |(scope, _)| scope)
}

fn ascii_boundary_after(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// "a" or "an" before `phrase`.
pub fn article_for(phrase: &str) -> &'static str {
    let Some(at) = phrase
        .char_indices()
        .find(|(_, c)| is_letter_or_number(*c))
        .map(|(i, _)| i)
    else {
        return "a";
    };
    let first: &str = {
        let rest = &phrase[at..];
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            if i == 0 || is_letter_or_number(c) || matches!(c, '\'' | '’' | '-') {
                end = i + c.len_utf8();
            } else {
                break;
            }
        }
        &rest[..end]
    };
    if first.starts_with(|c: char| c.is_ascii_digit()) {
        let digits_follow = |p: &str| {
            first
                .strip_prefix(p)
                .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_digit()))
        };
        return if first.starts_with('8') || digits_follow("11") || digits_follow("18") {
            "an"
        } else {
            "a"
        };
    }
    let letters_end = first
        .char_indices()
        .find(|(_, c)| !is_letter(*c))
        .map_or(first.len(), |(i, _)| i);
    let letters = &first[..letters_end];
    let units = crate::chars::utf16_len(letters);
    if units <= 5
        && letters == letters.to_uppercase()
        && letters != letters.to_lowercase()
        && (units > 1 || crate::chars::utf16_len(first) == 1)
    {
        return if letters.starts_with(|c| "AEFHILMNORSX".contains(c)) {
            "an"
        } else {
            "a"
        };
    }
    let lower = first.to_lowercase();
    if ["hour", "honest", "honor", "honour", "heir"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return "an";
    }
    let consonant = (lower.starts_with("uni") && !lower[3..].starts_with(['n', 'm', 'd']))
        || [
            "usa", "use", "usi", "usu", "ute", "uti", "uto", "ura", "ure", "uri", "uro", "ubi",
            "uk", "eu", "ewe",
        ]
        .iter()
        .any(|p| lower.starts_with(p))
        || ascii_boundary_after(&lower, "one")
        || ascii_boundary_after(&lower, "once");
    if consonant {
        return "a";
    }
    if lower.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// The article ending `before` ("a " or "an "), as (start, text), if there is one.
pub fn trailing_article(before: &str) -> Option<(usize, &str)> {
    let body = before.strip_suffix(' ')?;
    let start = body
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_letter_or_number(*c) || matches!(c, '\'' | '’'))
        .last()
        .map_or(body.len(), |(i, _)| i);
    let word = &body[start..];
    matches!(word, "a" | "an" | "A" | "An" | "AN").then_some((start, word))
}

/// `before` with its closing article made to agree with `variant`.
pub fn fix_article(before: &str, variant: &str) -> String {
    let Some((start, current)) = trailing_article(before) else {
        return before.to_string();
    };
    let mut wanted = article_for(variant).to_string();
    if current == "AN" {
        wanted = wanted.to_uppercase();
    } else if current.starts_with('A') {
        wanted = format!("{}{}", wanted[..1].to_uppercase(), &wanted[1..]);
    }
    if wanted == current {
        return before.to_string();
    }
    format!("{}{} ", &before[..start], wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_sentences() {
        assert_eq!(
            word_at("don’t stop", 2),
            Some(TextSpan { start: 0, end: 7 })
        );
        assert_eq!(word_at("hi, there", 3), Some(TextSpan { start: 0, end: 2 }));
        let s = sentences("One here. Two there! Mr. Smith left.");
        assert_eq!(s.len(), 3);
        assert_eq!(scope_of_selection("One. Two.", 0, 9), Scope::Paragraph);
        assert_eq!(scope_of_selection("One. Two.", 0, 4), Scope::Sentence);
        assert_eq!(scope_of_selection("One. Two.", 0, 3), Scope::Word);
    }

    #[test]
    fn classify_selection_hierarchy_word_phrase_sentence_paragraph() {
        let p = "Most writing tools keep the last thing you typed. This one keeps the others too.";
        // Partial word snaps cleanly to the whole word (minimal scope = Word).
        let (sc, sp) = classify_selection(p, 44, 47).unwrap();
        assert_eq!((sc, &p[sp.start..sp.end]), (Scope::Word, "typed"));

        // Single full word -> Word.
        let (sc, sp) = classify_selection(p, 43, 48).unwrap();
        assert_eq!((sc, &p[sp.start..sp.end]), (Scope::Word, "typed"));

        // Trailing punctuation only -> snaps to adjacent word.
        let (sc, sp) = classify_selection(p, 48, 49).unwrap();
        assert_eq!((sc, &p[sp.start..sp.end]), (Scope::Word, "typed"));

        // Multi-word sub-sentence selection -> Phrase (snapped to whole word boundaries).
        let (sc, sp) = classify_selection(p, 24, 48).unwrap();
        assert_eq!(
            (sc, &p[sp.start..sp.end]),
            (Scope::Phrase, "the last thing you typed")
        );
        let (sc, sp) = classify_selection(p, 6, 15).unwrap();
        assert_eq!((sc, &p[sp.start..sp.end]), (Scope::Phrase, "writing tools"));
        // Phrase selection dragging onto trailing period leaves period outside the phrase.
        let (sc, sp) = classify_selection(p, 24, 49).unwrap();
        assert_eq!(
            (sc, &p[sp.start..sp.end]),
            (Scope::Phrase, "the last thing you typed")
        );

        // Full sentence WITHOUT trailing period -> Sentence WITH period (prevents duplicate lanes!).
        let (sc, sp) = classify_selection(p, 0, 48).unwrap();
        assert_eq!(
            (sc, &p[sp.start..sp.end]),
            (
                Scope::Sentence,
                "Most writing tools keep the last thing you typed."
            )
        );
        // Full sentence WITH trailing period -> Sentence.
        let (sc, sp) = classify_selection(p, 0, 49).unwrap();
        assert_eq!(
            (sc, &p[sp.start..sp.end]),
            (
                Scope::Sentence,
                "Most writing tools keep the last thing you typed."
            )
        );

        // Selection spanning two sentences -> Paragraph.
        let (sc, sp) = classify_selection(p, 40, 58).unwrap();
        assert_eq!((sc, &p[sp.start..sp.end]), (Scope::Paragraph, p));
    }

    #[test]
    fn articles_agree() {
        assert_eq!(article_for("apple"), "an");
        assert_eq!(article_for("unicorn"), "a");
        assert_eq!(article_for("hour"), "an");
        assert_eq!(article_for("FBI"), "an");
        assert_eq!(article_for("8-bit"), "an");
        assert_eq!(fix_article("It is a ", "idea"), "It is an ");
        assert_eq!(fix_article("An ", "test"), "A ");
    }
}
