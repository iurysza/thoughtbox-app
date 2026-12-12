//! Studio: the offline AI side of Thought Box.
//!
//! Covers the Lab passes (trim and typos, whole piece or scoped to a selection), AI
//! alternatives and Review in-place suggestions. Nothing here touches the network. A small
//! deterministic stand-in model writes the same kind of answer a real provider would
//! (quotes, shortened sentences, one alternative per line), and that answer then goes
//! through the same guards the original app runs on a live answer
//! (`web/src/ai/parse.ts`, `web/src/doc/trim.ts`, `web/src/doc/review.ts`):
//!
//! - a trim must be the sentence with words deleted, checked token by token
//! - a typo fix must quote text that is really there and change at most a few words
//! - alternatives are cleaned of numbering, bullets and quotes, and repeats are dropped
//! - applying any suggestion refuses to overwrite text that changed since it was made
//!
//! Every offset is a UTF-8 byte offset into the text passed in. The module is pure: it
//! reads strings and returns values, and never does file or network I/O.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

/// The fewest words a selection needs before a Lab pass scopes to it.
pub const SCOPED_LAB_MIN_WORDS: usize = 10;
/// The Lab's trim levels, in percent of the words offered.
pub const TRIM_LEVELS: [u32; 4] = [10, 20, 30, 50];
/// The level `suggestions(text, "trim")` uses: **Slight trim**.
pub const DEFAULT_TRIM_PERCENT: u32 = 10;
/// How many alternatives the AI is asked for, per scope.
pub const WORD_ALTERNATIVES: usize = 5;
pub const SENTENCE_ALTERNATIVES: usize = 3;

/// One proposed edit: replace the bytes in `range` with `replacement`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub range: Range<usize>,
    pub replacement: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Trim,
    Typos,
    Weak,
    Long,
    Convoluted,
    Tone,
    Filler,
    Alternatives,
    Review,
}

impl Mode {
    pub fn parse(mode: &str) -> Option<Mode> {
        match mode.trim().to_ascii_lowercase().as_str() {
            "trim" => Some(Mode::Trim),
            "typos" | "typo" => Some(Mode::Typos),
            "weak" => Some(Mode::Weak),
            "long" => Some(Mode::Long),
            "convoluted" => Some(Mode::Convoluted),
            "tone" => Some(Mode::Tone),
            "filler" | "hedges" => Some(Mode::Filler),
            "alternatives" | "alts" => Some(Mode::Alternatives),
            "review" => Some(Mode::Review),
            _ => None,
        }
    }
}

/// Offline suggestions for the whole text. Modes: `trim`, `typos`, `alternatives`,
/// `review`. An unknown mode gives no suggestions.
pub fn suggestions(text: &str, mode: &str) -> Vec<Suggestion> {
    Mode::parse(mode).map_or_else(Vec::new, |mode| run(text, mode, None))
}

/// The same, for a selection. Trim and typos scope to the selection when it has
/// `SCOPED_LAB_MIN_WORDS` or more words, and otherwise run on the whole piece, as the Lab
/// does. Alternatives are for the selected word, sentence or paragraph (or the word at a
/// collapsed caret). Review keeps only suggestions inside the selection.
pub fn scoped_suggestions(text: &str, mode: &str, selection: Range<usize>) -> Vec<Suggestion> {
    Mode::parse(mode).map_or_else(Vec::new, |mode| run(text, mode, Some(selection)))
}

fn run(text: &str, mode: Mode, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    match mode {
        Mode::Trim => trim(text, DEFAULT_TRIM_PERCENT, selection),
        Mode::Typos => typos(text, selection),
        Mode::Weak => mark_weak(text, selection),
        Mode::Long => mark_long(text, selection),
        Mode::Convoluted => mark_convoluted(text, selection),
        Mode::Tone => mark_tone(text, selection),
        Mode::Filler => mark_filler(text, selection),
        Mode::Alternatives => match selection {
            Some(selection) => alternatives_at(text, selection),
            None => alternatives(text),
        },
        Mode::Review => {
            let all = review(text);
            match selection.and_then(|s| normalize_selection(text, s)) {
                Some(sel) => all
                    .into_iter()
                    .filter(|s| sel.start <= s.range.start && s.range.end <= sel.end)
                    .collect(),
                None => all,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Text basics

/// Words as the original counts them: runs of non-space.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// `[\p{L}\p{N}\p{M}]`
fn is_wordish(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

fn plain_quote(c: char) -> char {
    match c {
        '\u{2019}' | '\u{2018}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        other => other,
    }
}

fn plain_quotes(text: &str) -> String {
    text.chars().map(plain_quote).collect()
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn next_boundary(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(text.len() + 1, |c| at + c.len_utf8())
}

fn leading_ws(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

fn trailing_ws(text: &str) -> usize {
    text.len() - text.trim_end().len()
}

fn ends_ws(text: &str) -> bool {
    text.chars().next_back().is_some_and(char::is_whitespace)
}

fn starts_ws(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_whitespace)
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// Gives `word` the capitals of `like`: all capitals, a leading capital or none.
fn match_case(like: &str, word: &str) -> String {
    let letters: Vec<char> = like.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        word.to_uppercase()
    } else if like.chars().next().is_some_and(char::is_uppercase) {
        upper_first(word)
    } else {
        word.to_string()
    }
}

/// Tokens as `doc/trim.ts` reads them: words (with inner apostrophes and hyphens), runs of
/// space, and single other characters. Each with its byte offset.
fn tokenize(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        if is_wordish(c) {
            loop {
                while let Some(&(i, d)) = chars.peek() {
                    if !is_wordish(d) {
                        break;
                    }
                    end = i + d.len_utf8();
                    chars.next();
                }
                let rest = &text[end..];
                let mut ahead = rest.chars();
                match (ahead.next(), ahead.next()) {
                    (Some(sep), Some(next))
                        if matches!(sep, '\'' | '\u{2019}' | '-') && is_wordish(next) =>
                    {
                        chars.next();
                        end += sep.len_utf8();
                    }
                    _ => break,
                }
            }
        } else if c.is_whitespace() {
            while let Some(&(i, d)) = chars.peek() {
                if !d.is_whitespace() {
                    break;
                }
                end = i + d.len_utf8();
                chars.next();
            }
        }
        out.push((start, &text[start..end]));
    }
    out
}

fn is_space_token(token: &str) -> bool {
    !token.is_empty() && token.chars().all(char::is_whitespace)
}

fn is_word_token(token: &str) -> bool {
    token.chars().next().is_some_and(is_wordish)
}

const ABBREVIATIONS: [&str; 19] = [
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "no", "inc", "ltd", "co", "fig",
    "gen", "gov", "sen", "rep", "mt",
];

fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\u{2026}')
}

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '\u{201D}' | '\u{2019}' | ')' | ']')
}

/// The next `[.!?…]+["'”’)\]]*` at or after `from`.
fn next_terminator(text: &str, from: usize) -> Option<(usize, usize)> {
    let (offset, _) = text[from..]
        .char_indices()
        .find(|&(_, c)| is_terminator(c))?;
    let start = from + offset;
    let mut end = start;
    let mut seen_closer = false;
    for c in text[start..].chars() {
        if !seen_closer && is_terminator(c) {
            end += c.len_utf8();
        } else if is_closer(c) {
            seen_closer = true;
            end += c.len_utf8();
        } else {
            break;
        }
    }
    Some((start, end))
}

/// `^["'“‘([]*[\p{Lu}\p{N}]`
fn opens_sentence(text: &str) -> bool {
    text.chars()
        .find(|c| !matches!(c, '"' | '\'' | '\u{201C}' | '\u{2018}' | '(' | '['))
        .is_some_and(|c| c.is_uppercase() || c.is_numeric())
}

fn ends_sentence(text: &str, at: usize, terminator: &str) -> bool {
    if !terminator.starts_with('.') || terminator.trim_end_matches(is_closer) != "." {
        return true;
    }
    let before = &text[..at];
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || c == '.')
        .last()
        .map(|(i, _)| i);
    let Some(word_start) = word_start else {
        return true;
    };
    let word = &before[word_start..];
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

/// The sentences of a paragraph, as byte ranges (`sentences` in `doc/text.ts`).
pub fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let Some(mut start) = text.find(|c: char| !c.is_whitespace()) else {
        return ranges;
    };
    let mut from = start;
    while let Some((at, end)) = next_terminator(text, from) {
        let rest = &text[end..];
        let gap = leading_ws(rest);
        if gap == 0 {
            if rest.is_empty() {
                break;
            }
            from = end;
            continue;
        }
        let next = &rest[gap..];
        if next.is_empty() {
            break;
        }
        if !opens_sentence(next) || !ends_sentence(text, at, &text[at..end]) {
            from = end;
            continue;
        }
        ranges.push(start..end);
        start = end + gap;
        from = start;
    }
    ranges.push(start..text.trim_end().len());
    ranges
}

// ---------------------------------------------------------------------------------------
// Paragraphs and scope

#[derive(Debug, Clone)]
struct Para<'a> {
    n: usize,
    start: usize,
    text: &'a str,
}

fn heading_marker(line: &str) -> Option<usize> {
    let lead = leading_ws(line);
    let rest = &line[lead..];
    let hashes = rest.chars().take_while(|&c| c == '#').count();
    ((1..=6).contains(&hashes) && rest[hashes..].starts_with(' ')).then(|| lead + hashes + 1)
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("<!--")
}

fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').map(move |raw| {
        let start = at;
        at += raw.len();
        (start, raw.trim_end_matches(['\n', '\r']))
    })
}

/// The body paragraphs the Lab offers the AI: no headings and no `write_on` record,
/// clipped to `scope` when there is one. Paragraphs are numbered from 1.
fn offered<'a>(text: &'a str, scope: Option<&Range<usize>>) -> Vec<Para<'a>> {
    let mut out = Vec::new();
    for (line_start, line) in lines(text) {
        if heading_marker(line).is_some() || is_comment(line) {
            continue;
        }
        let (mut lo, mut hi) = (line_start, line_start + line.len());
        if let Some(scope) = scope {
            lo = lo.max(scope.start);
            hi = hi.min(scope.end);
            if lo >= hi {
                continue;
            }
        }
        let slice = &text[lo..hi];
        let body = slice.trim();
        if !body.is_empty() {
            out.push(Para {
                n: out.len() + 1,
                start: lo + leading_ws(slice),
                text: body,
            });
        }
    }
    out
}

/// Every word of the piece, headings included without their `#`, as the Lab counts them.
fn total_words(text: &str) -> usize {
    lines(text)
        .filter(|(_, line)| !is_comment(line))
        .map(|(_, line)| count_words(heading_marker(line).map_or(line, |at| &line[at..])))
        .sum()
}

fn normalize_selection(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    let a = floor_boundary(text, selection.start.min(selection.end));
    let b = floor_boundary(text, selection.start.max(selection.end));
    (a < b).then_some(a..b)
}

/// Words in the body paragraphs of a selection.
pub fn selection_words(text: &str, selection: Range<usize>) -> usize {
    normalize_selection(text, selection).map_or(0, |range| {
        offered(text, Some(&range))
            .iter()
            .map(|p| count_words(p.text))
            .sum()
    })
}

/// The range a Lab pass scopes to: the selection, if it has enough words, else `None`
/// for the whole piece.
pub fn lab_scope(text: &str, selection: Option<Range<usize>>) -> Option<Range<usize>> {
    let range = normalize_selection(text, selection?)?;
    (selection_words(text, range.clone()) >= SCOPED_LAB_MIN_WORDS).then_some(range)
}

// ---------------------------------------------------------------------------------------
// Trim: deletion alignment (`doc/trim.ts`)

#[derive(Debug, Clone, PartialEq, Eq)]
struct CaseFix {
    range: Range<usize>,
    text: String,
    run: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Cuts {
    runs: Vec<Range<usize>>,
    case_fixes: Vec<CaseFix>,
}

#[derive(PartialEq)]
enum Same {
    Exact,
    Case,
}

fn compare(original: &str, answer: &str) -> Option<Same> {
    if is_space_token(original) && is_space_token(answer) {
        return Some(Same::Exact);
    }
    let a = plain_quotes(original);
    let b = plain_quotes(answer);
    if a == b {
        return Some(Same::Exact);
    }
    let mut ac = a.chars();
    let mut bc = b.chars();
    let (first, other) = (ac.next()?, bc.next()?);
    (ac.as_str() == bc.as_str() && first.to_lowercase().eq(other.to_lowercase()))
        .then_some(Same::Case)
}

fn recase(word: &str, answer: &str) -> String {
    let mut rest = word.chars();
    rest.next();
    answer
        .chars()
        .next()
        .map_or_else(String::new, |c| c.to_string())
        + rest.as_str()
}

/// What `original` loses in becoming `trimmed`, or `None` when `trimmed` is not
/// `original` with words deleted. Only the first kept word after a cut may change case.
fn align_deletion(original: &str, trimmed: &str) -> Option<Cuts> {
    let source = tokenize(original);
    let answer = tokenize(trimmed.trim());
    if answer.is_empty() {
        return None;
    }
    let mut deleted = vec![false; source.len()];
    let mut recased: BTreeMap<usize, String> = BTreeMap::new();
    let mut j = 0;
    let mut cut_just_before = false;
    for (i, &(_, token)) in source.iter().enumerate() {
        let kind = if j < answer.len() {
            compare(token, answer[j].1)
        } else {
            None
        };
        let keep = kind == Some(Same::Exact) || (kind == Some(Same::Case) && cut_just_before);
        if keep {
            if kind == Some(Same::Case) {
                recased.insert(i, recase(token, answer[j].1));
            }
            j += 1;
        } else {
            deleted[i] = true;
        }
        if !is_space_token(token) {
            cut_just_before = !keep;
        }
    }
    if j < answer.len() {
        return None;
    }
    // One kept mark between two cuts, where the second cut ends in the same mark: keep the
    // later copy, so ", in my view," is one cut.
    for i in 1..source.len().saturating_sub(1) {
        if deleted[i] || !deleted[i - 1] || !deleted[i + 1] || is_word_token(source[i].1) {
            continue;
        }
        let mut end = i + 1;
        while end + 1 < source.len() && deleted[end + 1] {
            end += 1;
        }
        if compare(source[i].1, source[end].1) == Some(Same::Exact) && !is_word_token(source[end].1)
        {
            deleted[i] = true;
            deleted[end] = false;
        }
    }
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut run_of: Vec<Option<usize>> = vec![None; source.len()];
    for (i, &(at, token)) in source.iter().enumerate() {
        if !deleted[i] {
            continue;
        }
        match runs.last_mut() {
            Some(last) if last.end == at => last.end += token.len(),
            _ => runs.push(at..at + token.len()),
        }
        run_of[i] = Some(runs.len() - 1);
    }
    let mut case_fixes = Vec::new();
    for (i, text) in recased {
        let run = (0..i).rev().find_map(|b| run_of[b])?;
        let (at, token) = source[i];
        case_fixes.push(CaseFix {
            range: at..at + token.len(),
            text,
            run,
        });
    }
    case_fixes.sort_by_key(|f| f.range.start);
    Some(Cuts { runs, case_fixes })
}

fn join(left: String, right: &str, across: bool) -> String {
    if !across {
        return left + right;
    }
    if left.is_empty() {
        return right.trim_start().to_string();
    }
    if right.is_empty() {
        return left.trim_end().to_string();
    }
    if ends_ws(&left) && starts_ws(right) {
        return left + right.trim_start();
    }
    if ends_ws(&left) && right.starts_with([',', '.', ';', ':', '!', '?']) {
        return left.trim_end().to_string() + right;
    }
    left + right
}

/// `text` with `runs` cut and their case fixes made (`applyCuts`).
fn apply_cuts(text: &str, runs: &[Range<usize>], fixes: &[CaseFix]) -> String {
    let mut cuts: Vec<(usize, Range<usize>)> = runs.iter().cloned().enumerate().collect();
    cuts.sort_by_key(|(_, r)| r.start);
    let accepted: HashSet<usize> = cuts.iter().map(|(i, _)| *i).collect();
    let mut fixes: Vec<&CaseFix> = fixes.iter().filter(|f| accepted.contains(&f.run)).collect();
    fixes.sort_by_key(|f| f.range.start);
    let keep = |from: usize, to: usize| {
        let mut piece = String::new();
        let mut at = from;
        for fix in &fixes {
            if fix.range.start < from || fix.range.end > to {
                continue;
            }
            piece.push_str(&text[at..fix.range.start]);
            piece.push_str(&fix.text);
            at = fix.range.end;
        }
        piece + &text[at..to]
    };
    let mut result = String::new();
    let mut at = 0;
    for (_, cut) in &cuts {
        result = join(result, &keep(at, cut.start), at > 0);
        at = cut.end;
    }
    join(result, &keep(at, text.len()), at > 0)
}

// ---------------------------------------------------------------------------------------
// Trim: checking an answer (`parseLabResponse('trim')`)

/// What a model says of one numbered sentence in a trim: the sentence with what it can
/// lose deleted, and how much the piece needs it (1 to 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabSentence {
    pub s: i64,
    pub text: String,
    pub need: Option<i64>,
}

#[derive(Debug, Clone)]
struct Unit<'a> {
    s: usize,
    n: usize,
    start: usize,
    end: usize,
    text: &'a str,
}

#[derive(Debug, Clone)]
struct Found {
    s: usize,
    n: usize,
    start: usize,
    end: usize,
    need: u8,
    cuts: Cuts,
}

#[derive(Debug, Default)]
struct TrimAnswer {
    items: Vec<Found>,
    rejected: usize,
}

fn trim_units<'a>(paras: &[Para<'a>]) -> Vec<Unit<'a>> {
    let mut units = Vec::new();
    for p in paras {
        for r in sentences(p.text) {
            units.push(Unit {
                s: units.len() + 1,
                n: p.n,
                start: r.start,
                end: r.end,
                text: &p.text[r],
            });
        }
    }
    units
}

fn sentence_cuts(unit: &Unit, shorter: &str) -> Option<Cuts> {
    let made = align_deletion(unit.text, shorter)?;
    Some(Cuts {
        runs: made
            .runs
            .iter()
            .map(|r| unit.start + r.start..unit.start + r.end)
            .collect(),
        case_fixes: made
            .case_fixes
            .into_iter()
            .map(|f| CaseFix {
                range: unit.start + f.range.start..unit.start + f.range.end,
                ..f
            })
            .collect(),
    })
}

fn lost(unit: &Unit, entry: &LabSentence) -> Option<Cuts> {
    let shorter = entry.text.trim();
    let bare = shorter
        .strip_prefix(&format!("[{}]", entry.s))
        .map_or(shorter, str::trim_start);
    sentence_cuts(unit, shorter).or_else(|| {
        if bare == shorter {
            None
        } else {
            sentence_cuts(unit, bare)
        }
    })
}

fn word_tokens(text: &str) -> Vec<String> {
    let plain = plain_quotes(text).to_lowercase();
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = plain.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let inner_apostrophe = c == '\''
            && !current.is_empty()
            && chars.get(i + 1).is_some_and(|d| d.is_alphanumeric());
        if c.is_alphanumeric() || inner_apostrophe {
            current.push(c);
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        i += 1;
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn bare_words(text: &str) -> Vec<String> {
    plain_quotes(text)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether a reworded answer is still about this sentence: three in five of its words are
/// the sentence's.
fn alike(unit: &Unit, shorter: &str) -> bool {
    let mut has: HashMap<String, usize> = HashMap::new();
    for w in bare_words(unit.text) {
        *has.entry(w).or_default() += 1;
    }
    let said = bare_words(shorter);
    let mut shared = 0;
    for w in &said {
        if let Some(left) = has.get_mut(w)
            && *left > 0
        {
            *left -= 1;
            shared += 1;
        }
    }
    !said.is_empty() && shared * 5 >= said.len() * 3
}

const REACH: i64 = 6;

/// How far a model's sentence numbers have slipped from the sentences they quote.
fn slip_of(entries: &[&LabSentence], units: &HashMap<i64, Unit>) -> i64 {
    let fitting = |by: i64| {
        entries
            .iter()
            .filter(|e| units.get(&(e.s + by)).is_some_and(|u| lost(u, e).is_some()))
            .count()
    };
    let here = fitting(0);
    if here * 2 >= entries.len() {
        return 0;
    }
    let (mut slip, mut most) = (0, here);
    for step in 1..=REACH {
        for by in [step, -step] {
            let fits = fitting(by);
            if fits > most {
                slip = by;
                most = fits;
            }
        }
    }
    if most >= 2 && most > here * 2 {
        slip
    } else {
        0
    }
}

fn need_of(value: Option<i64>) -> u8 {
    value.map_or(5, |v| v.clamp(1, 5) as u8)
}

fn guard_trim(paras: &[Para], entries: &[LabSentence]) -> TrimAnswer {
    let units: HashMap<i64, Unit> = trim_units(paras)
        .into_iter()
        .map(|u| (u.s as i64, u))
        .collect();
    let non_empty: Vec<&LabSentence> = entries
        .iter()
        .filter(|e| !e.text.trim().is_empty())
        .collect();
    let slip = slip_of(&non_empty, &units);
    let mut answer = TrimAnswer::default();
    let mut done = HashSet::new();
    for entry in entries {
        let Some(unit) = units
            .get(&(entry.s + slip))
            .filter(|u| !done.contains(&u.s))
        else {
            answer.rejected += 1;
            continue;
        };
        let shorter = entry.text.trim();
        let cuts = if shorter.is_empty() {
            None
        } else {
            lost(unit, entry)
        };
        if cuts.is_none() && !shorter.is_empty() {
            answer.rejected += 1;
            if !alike(unit, shorter) {
                continue;
            }
        }
        done.insert(unit.s);
        answer.items.push(Found {
            s: unit.s,
            n: unit.n,
            start: unit.start,
            end: unit.end,
            need: need_of(entry.need),
            cuts: cuts.unwrap_or_default(),
        });
    }
    answer.items.sort_by_key(|f| f.s);
    answer
}

// ---------------------------------------------------------------------------------------
// Trim: choosing cuts for a level (`chooseCuts`)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Tight,
    Gone,
}

struct Chooser<'a> {
    said: Vec<&'a Found>,
    whole: Vec<usize>,
    tight: Vec<usize>,
    state: Vec<Option<Fate>>,
    cut: usize,
    offered: usize,
}

impl Chooser<'_> {
    fn now(&self, i: usize) -> usize {
        match self.state[i] {
            Some(Fate::Gone) => 0,
            Some(Fate::Tight) => self.tight[i],
            None => self.whole[i],
        }
    }

    fn step(&self, i: usize, to: Fate) -> Option<(Fate, usize)> {
        let how = if to == Fate::Gone && self.cut + self.now(i) >= self.offered {
            Fate::Tight
        } else {
            to
        };
        let left = if how == Fate::Gone { 0 } else { self.tight[i] };
        let cost = self.now(i).saturating_sub(left);
        (cost > 0).then_some((how, cost))
    }

    fn take(&mut self, i: usize, (to, cost): (Fate, usize)) {
        self.state[i] = Some(to);
        self.cut += cost;
    }
}

const SPARED: usize = 4;
const HALF: u32 = 50;
const EVEN: f64 = 1e-9;

fn choose_cuts<'a>(
    paras: &[Para],
    found: &'a [Found],
    percent: u32,
    after: &[u32],
    of: usize,
) -> Vec<(&'a Found, Fate)> {
    let texts: HashMap<usize, &str> = paras.iter().map(|p| (p.n, p.text)).collect();
    let mut said: Vec<&Found> = found.iter().filter(|f| texts.contains_key(&f.n)).collect();
    said.sort_by_key(|f| f.s);
    let offered = paras.iter().map(|p| count_words(p.text)).sum();
    let mut whole = Vec::new();
    let mut tight = Vec::new();
    for item in &said {
        let text = &texts[&item.n][item.start..item.end];
        let inside = |r: &Range<usize>| r.start - item.start..r.end - item.start;
        let runs: Vec<Range<usize>> = item.cuts.runs.iter().map(inside).collect();
        let fixes: Vec<CaseFix> = item
            .cuts
            .case_fixes
            .iter()
            .map(|f| CaseFix {
                range: inside(&f.range),
                ..f.clone()
            })
            .collect();
        whole.push(count_words(text));
        tight.push(count_words(&apply_cuts(text, &runs, &fixes)));
    }
    let mut stages: Vec<Vec<(usize, Fate)>> = vec![
        said.iter()
            .enumerate()
            .filter(|(_, f)| f.need == 1 || !f.cuts.runs.is_empty())
            .map(|(i, f)| (i, if f.need == 1 { Fate::Gone } else { Fate::Tight }))
            .collect(),
    ];
    for need in 2..=5 {
        stages.push(
            said.iter()
                .enumerate()
                .filter(|(_, f)| f.need == need)
                .map(|(i, _)| (i, Fate::Gone))
                .collect(),
        );
    }
    let mut c = Chooser {
        state: vec![None; said.len()],
        said,
        whole,
        tight,
        cut: 0,
        offered,
    };

    let take_up_to = |c: &mut Chooser, wanted: usize, most: usize| {
        for (index, stage) in stages.iter().enumerate().take(most) {
            if c.cut >= wanted {
                return;
            }
            let open: Vec<(usize, Fate)> = stage
                .iter()
                .copied()
                .filter(|&(i, to)| c.step(i, to).is_some())
                .collect();
            let all: usize = open
                .iter()
                .filter_map(|&(i, to)| c.step(i, to))
                .map(|(_, cost)| cost)
                .sum();
            if all == 0 {
                continue;
            }
            let share = ((wanted - c.cut) as f64 / all as f64).min(1.0);
            let part = if index == SPARED { 1.0 } else { 0.5 };
            let mut owed = 0.0;
            for &(i, to) in &open {
                let Some(made) = c.step(i, to) else { continue };
                owed += made.1 as f64 * share;
                if owed + EVEN < made.1 as f64 * part {
                    continue;
                }
                c.take(i, made);
                owed -= made.1 as f64;
            }
            if share < 1.0 {
                return;
            }
        }
    };

    let mut parts: Vec<u32> = after.iter().copied().chain([percent]).collect();
    parts.sort_unstable();
    for part in parts {
        let wanted = (of as f64 * part as f64 / 100.0).round() as usize;
        if wanted == 0 {
            continue;
        }
        take_up_to(
            &mut c,
            wanted,
            if part >= HALF { stages.len() } else { SPARED },
        );
        if c.cut > 0 {
            continue;
        }
        for stage in stages.iter().take(SPARED) {
            let least = stage
                .iter()
                .filter_map(|&(i, to)| c.step(i, to).map(|made| (i, made)))
                .min_by_key(|(_, (_, cost))| *cost);
            if let Some((i, made)) = least {
                c.take(i, made);
                break;
            }
        }
    }
    c.said
        .iter()
        .zip(&c.state)
        .filter_map(|(f, s)| s.map(|fate| (*f, fate)))
        .collect()
}

// ---------------------------------------------------------------------------------------
// Trim: suggestions

fn gone_reason(need: u8) -> &'static str {
    match need {
        1 => "The piece is better without this sentence.",
        2 => "Little would be lost without this sentence.",
        3 => "Adds something, but the piece stands without it.",
        4 => "The piece would be poorer without it; cut only to go deeper.",
        _ => "Essential sentence, cut only to halve the piece.",
    }
}

/// A cut of `run` in a paragraph as one suggestion, taking the space around it the way the
/// original joins text across a cut, and making any case fix that hangs on it.
fn removal(para: &Para, run: Range<usize>, fixes: &[&CaseFix], reason: &str) -> Suggestion {
    let t = para.text;
    let (mut a, mut b) = (run.start, run.end);
    let (left, right) = (&t[..a], &t[b..]);
    if left.is_empty() {
        b += leading_ws(right);
    } else if right.is_empty() {
        a -= trailing_ws(left);
    } else if ends_ws(left) && starts_ws(right) {
        b += leading_ws(right);
    } else if ends_ws(left) && right.starts_with([',', '.', ';', ':', '!', '?']) {
        a -= trailing_ws(left);
    }
    let mut replacement = String::new();
    let mut end = b;
    for fix in fixes.iter().filter(|f| f.range.start >= b) {
        replacement.push_str(&t[end..fix.range.start]);
        replacement.push_str(&fix.text);
        end = fix.range.end;
    }
    Suggestion {
        range: para.start + a..para.start + end,
        replacement,
        reason: reason.to_string(),
    }
}

fn without_overlaps(mut list: Vec<Suggestion>) -> Vec<Suggestion> {
    list.sort_by_key(|s| (s.range.start, s.range.end));
    let mut out: Vec<Suggestion> = Vec::new();
    for s in list {
        if out
            .last()
            .is_some_and(|last| s.range.start < last.range.end)
        {
            continue;
        }
        out.push(s);
    }
    out
}

/// Trim suggestions at `percent` (10, 20, 30 or 50), from the offline model.
pub fn trim(text: &str, percent: u32, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection.clone());
    let answer = mock_trim_answer(&offered(text, scope.as_ref()));
    trim_with_answer(text, percent, selection, &answer)
}

/// Trim suggestions from a model's answer, checked as a live answer is: anything that is
/// not the sentence with words deleted loses nothing (though it may still go whole).
pub fn trim_with_answer(
    text: &str,
    percent: u32,
    selection: Option<Range<usize>>,
    answer: &[LabSentence],
) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let of = if scope.is_some() {
        paras.iter().map(|p| count_words(p.text)).sum()
    } else {
        total_words(text)
    };
    let checked = guard_trim(&paras, answer);
    let lighter: Vec<u32> = TRIM_LEVELS
        .iter()
        .copied()
        .filter(|&p| p < percent)
        .collect();
    let by_n: HashMap<usize, &Para> = paras.iter().map(|p| (p.n, p)).collect();
    let mut out = Vec::new();
    for (item, fate) in choose_cuts(&paras, &checked.items, percent, &lighter, of) {
        let para = by_n[&item.n];
        match fate {
            Fate::Gone => out.push(removal(
                para,
                item.start..item.end,
                &[],
                gone_reason(item.need),
            )),
            Fate::Tight => {
                for (index, run) in item.cuts.runs.iter().enumerate() {
                    let fixes: Vec<&CaseFix> = item
                        .cuts
                        .case_fixes
                        .iter()
                        .filter(|f| f.run == index)
                        .collect();
                    out.push(removal(
                        para,
                        run.clone(),
                        &fixes,
                        "Padding this sentence can lose.",
                    ));
                }
            }
        }
    }
    without_overlaps(out)
}

// ---------------------------------------------------------------------------------------
// Typos: checking an answer (`parseLabResponse('typos')`)

/// What a model says of one typo: its paragraph, the passage as written, the corrected
/// passage and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabFix {
    pub n: i64,
    pub find: String,
    pub replace: String,
    pub reason: String,
}

/// Why fixes in an answer were left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rejected {
    pub unmatched: usize,
    pub rewrite: usize,
    pub no_change: usize,
}

/// Finds `quote` in `text` at or after `from`, also matching straight quotes to curly.
fn locate(text: &str, quote: &str, from: usize) -> Option<Range<usize>> {
    if from > text.len() || quote.is_empty() {
        return None;
    }
    if let Some(at) = text[from..].find(quote) {
        return Some(from + at..from + at + quote.len());
    }
    let want: Vec<char> = quote.chars().map(plain_quote).collect();
    let mut at = from;
    while at < text.len() {
        let mut chars = text[at..].char_indices();
        let mut matched = 0;
        let mut end = at;
        for &w in &want {
            match chars.next() {
                Some((i, c)) if plain_quote(c) == w => {
                    matched += 1;
                    end = at + i + c.len_utf8();
                }
                _ => break,
            }
        }
        if matched == want.len() {
            return Some(at..end);
        }
        at = next_boundary(text, at);
    }
    None
}

fn strip_line_breaks(text: &str) -> &str {
    text.trim_matches(['\r', '\n'])
}

/// The paragraph number in front of a passage: `[2]`, `(2)`, `2.`, `2)`, or alone on its line.
fn strip_number(text: &str, n: i64) -> Option<&str> {
    let num = n.to_string();
    let rest = [
        format!("[{num}]"),
        format!("({num})"),
        format!("{num}."),
        format!("{num})"),
    ]
    .iter()
    .find_map(|p| text.strip_prefix(p.as_str()))
    .or_else(|| {
        text.strip_prefix(num.as_str())
            .filter(|r| r.starts_with('\n'))
    })?;
    Some(rest.trim_start())
}

fn has_two_letters(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars
        .windows(2)
        .any(|w| w[0].is_alphabetic() && w[1].is_alphabetic())
}

/// Where a quoted passage is, or `None` if no one paragraph has it. Takes off a paragraph
/// number written in front of the passage, and corrects a wrong paragraph number when one
/// paragraph alone has the passage.
fn place(
    paras: &[Para],
    n: i64,
    given: &str,
    replacement: &str,
) -> Option<(usize, String, String)> {
    let quote = strip_line_breaks(given);
    let replace = strip_line_breaks(replacement);
    let mut tries = vec![(quote.to_string(), replace.to_string())];
    if let Some(bare) = strip_number(quote, n) {
        let bare_replace = strip_number(replace, n).unwrap_or(replace);
        tries.push((bare.to_string(), bare_replace.to_string()));
    }
    tries.retain(|(q, _)| !q.trim().is_empty());
    for (q, r) in &tries {
        if let Some(p) = paras.iter().find(|p| p.n as i64 == n)
            && locate(p.text, q, 0).is_some()
        {
            return Some((p.n, q.clone(), r.clone()));
        }
    }
    for (q, r) in tries.iter().filter(|(q, _)| has_two_letters(q)) {
        let holders: Vec<&Para> = paras
            .iter()
            .filter(|p| locate(p.text, q, 0).is_some())
            .collect();
        if let [only] = holders.as_slice() {
            return Some((only.n, q.clone(), r.clone()));
        }
    }
    None
}

const MOST_SIDE_CHANGED: usize = 3;
const MOST_TOTAL_CHANGED: usize = 5;

/// Whether `after` changes at most a few words of `before`.
fn is_small_fix(before: &str, after: &str) -> bool {
    let a = word_tokens(before);
    let b = word_tokens(after);
    let mut row = vec![0usize; b.len() + 1];
    for word in &a {
        let mut next = vec![0usize; b.len() + 1];
        for j in 1..=b.len() {
            next[j] = if *word == b[j - 1] {
                row[j - 1] + 1
            } else {
                row[j].max(next[j - 1])
            };
        }
        row = next;
    }
    let shared = row[b.len()];
    let (removed, added) = (a.len() - shared, b.len() - shared);
    removed.max(added) <= MOST_SIDE_CHANGED && removed + added <= MOST_TOTAL_CHANGED
}

#[derive(Debug, Clone)]
struct FixMark {
    n: usize,
    range: Range<usize>,
    replace: String,
    reason: String,
}

fn guard_fixes(paras: &[Para], fixes: &[LabFix]) -> (Vec<FixMark>, Rejected) {
    let mut items = Vec::new();
    let mut rejected = Rejected::default();
    let mut taken: HashMap<usize, Vec<Range<usize>>> = HashMap::new();
    for entry in fixes {
        let Some((n, quote, replace)) = place(paras, entry.n, &entry.find, &entry.replace) else {
            rejected.unmatched += 1;
            continue;
        };
        let text = paras.iter().find(|p| p.n == n).map_or("", |p| p.text);
        let ranges = taken.entry(n).or_default();
        let mut found = locate(text, &quote, 0);
        while let Some(r) = found.clone() {
            if !ranges.contains(&r) {
                break;
            }
            found = locate(text, &quote, next_boundary(text, r.start));
        }
        let Some(range) = found else {
            rejected.unmatched += 1;
            continue;
        };
        let actual = &text[range.clone()];
        if replace.contains(['\r', '\n']) || !is_small_fix(&quote, &replace) {
            rejected.rewrite += 1;
            continue;
        }
        if replace == quote || replace == actual {
            rejected.no_change += 1;
            continue;
        }
        if ranges
            .iter()
            .any(|r| range.start < r.end && range.end > r.start)
        {
            continue;
        }
        ranges.push(range.clone());
        items.push(FixMark {
            n,
            range,
            replace,
            reason: entry.reason.trim().to_string(),
        });
    }
    (items, rejected)
}

/// Typo fixes from the offline model, scoped as the Lab scopes.
pub fn typos(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection.clone());
    let answer = mock_typo_answer(&offered(text, scope.as_ref()));
    typos_with_answer(text, selection, &answer).0
}

/// Typo fixes from a model's answer, with what was left out and why.
pub fn typos_with_answer(
    text: &str,
    selection: Option<Range<usize>>,
    answer: &[LabFix],
) -> (Vec<Suggestion>, Rejected) {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let (marks, rejected) = guard_fixes(&paras, answer);
    let starts: HashMap<usize, usize> = paras.iter().map(|p| (p.n, p.start)).collect();
    let list = marks
        .into_iter()
        .map(|m| {
            let at = starts[&m.n];
            let reason = if m.reason.is_empty() {
                "Typo.".to_string()
            } else {
                m.reason
            };
            Suggestion {
                range: at + m.range.start..at + m.range.end,
                replacement: m.replace,
                reason,
            }
        })
        .collect();
    (without_overlaps(list), rejected)
}

// ---------------------------------------------------------------------------------------
// Alternatives (`cleanSuggestion`, `suggestionFilter`)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Word,
    Sentence,
    Paragraph,
}

impl Scope {
    pub fn count(self) -> usize {
        match self {
            Scope::Word => WORD_ALTERNATIVES,
            Scope::Sentence | Scope::Paragraph => SENTENCE_ALTERNATIVES,
        }
    }
}

const WRAPPERS: [(&str, &str); 9] = [
    ("\"", "\""),
    ("\u{201C}", "\u{201D}"),
    ("'", "'"),
    ("\u{2018}", "\u{2019}"),
    ("`", "`"),
    ("**", "**"),
    ("*", "*"),
    ("_", "_"),
    ("[[", "]]"),
];

fn strip_list_marker(text: &str) -> &str {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let after = if digits > 0 && text[digits..].starts_with(['.', ')']) {
        Some(&text[digits + 1..])
    } else {
        ['-', '*', '\u{2022}', '\u{2013}', '\u{2014}']
            .iter()
            .find_map(|m| text.strip_prefix(*m))
    };
    match after {
        Some(rest) if starts_ws(rest) => rest.trim_start(),
        _ => text,
    }
}

/// One line of a model's answer as a usable alternative, or `""` if it is not one.
pub fn clean_suggestion(line: &str, scope: Scope) -> String {
    let mut text = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.starts_with("```") {
        return String::new();
    }
    text = strip_list_marker(&text).to_string();
    if text.ends_with(':') {
        return String::new();
    }
    let mut changed = true;
    while changed {
        changed = false;
        if scope == Scope::Word {
            let bare = text.trim_end_matches(['.', ',', ';', ':']);
            if bare.len() != text.len() {
                text = bare.to_string();
                changed = true;
            }
        }
        for (open, close) in WRAPPERS {
            if text.len() > open.len() + close.len()
                && text.starts_with(open)
                && text.ends_with(close)
            {
                let inner = &text[open.len()..text.len() - close.len()];
                if open != close && inner.contains(open) {
                    continue;
                }
                if open == close && open.len() == 1 && inner.contains(open) {
                    continue;
                }
                text = inner.trim().to_string();
                changed = true;
            }
        }
    }
    text
}

/// The lines of an answer that make alternatives: cleaned, without what the writer already
/// has (ignoring case), without repeats or over-long "words", and at most `count`.
pub fn accept_suggestions(
    lines: &[&str],
    existing: &[&str],
    count: usize,
    scope: Scope,
) -> Vec<String> {
    let mut seen: HashSet<String> = existing.iter().map(|v| v.trim().to_lowercase()).collect();
    let mut out = Vec::new();
    for line in lines {
        if out.len() >= count {
            break;
        }
        let text = clean_suggestion(line, scope);
        if text.is_empty() || (scope == Scope::Word && count_words(&text) > 12) {
            continue;
        }
        if seen.insert(text.to_lowercase()) {
            out.push(text);
        }
    }
    out
}

/// The scope a selection makes in its paragraph (`scopeOfSelection`).
pub fn scope_of_selection(paragraph: &str, start: usize, end: usize) -> Scope {
    let selected = &paragraph[start..end];
    let s = start + leading_ws(selected);
    let e = s + selected.trim().len();
    if e <= s {
        return Scope::Word;
    }
    let all = sentences(paragraph);
    let (Some(first), Some(last)) = (all.first(), all.last()) else {
        return Scope::Word;
    };
    if s == first.start && e == last.end {
        return if all.len() > 1 {
            Scope::Paragraph
        } else {
            Scope::Sentence
        };
    }
    if all.iter().any(|r| r.start == s) && all.iter().any(|r| r.end == e) {
        Scope::Sentence
    } else {
        Scope::Word
    }
}

fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    tokenize(text)
        .into_iter()
        .filter(|(_, t)| is_word_token(t))
        .map(|(at, t)| at..at + t.len())
        .find(|r| r.start <= offset && offset <= r.end)
}

/// `a` or `an` for a phrase (`articleFor`).
fn article_for(phrase: &str) -> &'static str {
    let Some(first) = phrase
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '-')))
        .find(|w| w.chars().next().is_some_and(char::is_alphanumeric))
    else {
        return "a";
    };
    if first.starts_with(|c: char| c.is_ascii_digit()) {
        let digits: String = first.chars().take_while(char::is_ascii_digit).collect();
        let an = digits.starts_with('8') || digits == "11" || digits == "18";
        return if an { "an" } else { "a" };
    }
    let letters: String = first.chars().take_while(|c| c.is_alphabetic()).collect();
    let count = letters.chars().count();
    if count <= 5
        && letters == letters.to_uppercase()
        && letters != letters.to_lowercase()
        && (count > 1 || first.chars().count() == 1)
    {
        return if letters.starts_with(|c: char| "AEFHILMNORSX".contains(c)) {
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
    let uni = lower.starts_with("uni") && !lower[3..].starts_with(['n', 'm', 'd']);
    let pairs = |p: &str, next: &str| {
        lower.starts_with(p) && lower[p.len()..].starts_with(|c: char| next.contains(c))
    };
    let consonant = uni
        || pairs("us", "aeiu")
        || pairs("ut", "eio")
        || pairs("ur", "aeio")
        || ["ubi", "uk", "eu", "ewe"]
            .iter()
            .any(|p| lower.starts_with(p))
        || lower == "one"
        || lower == "once";
    if consonant {
        return "a";
    }
    if lower.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// An alternative for `range` in a paragraph, changing an `a`/`an` just before it when the
/// new word needs the other one (`fixArticle`).
fn with_article(para: &Para, range: Range<usize>, variant: &str, reason: &str) -> Suggestion {
    let before = &para.text[..range.start];
    let plain = |r: Range<usize>| Suggestion {
        range: para.start + r.start..para.start + r.end,
        replacement: variant.to_string(),
        reason: reason.to_string(),
    };
    let Some(head) = before.strip_suffix(' ') else {
        return plain(range);
    };
    let current = ["AN", "An", "an", "A", "a"].iter().find(|a| {
        head.strip_suffix(**a).is_some_and(|rest| {
            !rest
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '\'' || c == '\u{2019}')
        })
    });
    let Some(current) = current else {
        return plain(range);
    };
    let mut wanted = article_for(variant).to_string();
    if *current == "AN" {
        wanted = wanted.to_uppercase();
    } else if current.starts_with('A') {
        wanted = upper_first(&wanted);
    }
    if wanted == *current {
        return plain(range);
    }
    let at = range.start - 1 - current.len();
    Suggestion {
        range: para.start + at..para.start + range.end,
        replacement: format!("{wanted} {variant}"),
        reason: reason.to_string(),
    }
}

/// Alternatives for every word the offline model knows, five for each.
pub fn alternatives(text: &str) -> Vec<Suggestion> {
    let mut out = Vec::new();
    for para in offered(text, None) {
        for (at, token) in tokenize(para.text) {
            if !is_word_token(token) {
                continue;
            }
            let lines = mock_alternative_lines(token, Scope::Word);
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let reason = format!("AI alternative for \u{201C}{token}\u{201D}.");
            for variant in accept_suggestions(&lines, &[token], WORD_ALTERNATIVES, Scope::Word) {
                out.push(with_article(&para, at..at + token.len(), &variant, &reason));
            }
        }
    }
    out
}

/// Alternatives for the selected word, sentence or paragraph, or the word at a caret.
pub fn alternatives_at(text: &str, selection: Range<usize>) -> Vec<Suggestion> {
    let a = floor_boundary(text, selection.start.min(selection.end));
    let b = floor_boundary(text, selection.start.max(selection.end));
    let paras = offered(text, None);
    let Some(para) = paras
        .iter()
        .find(|p| p.start <= a && b <= p.start + p.text.len())
    else {
        return Vec::new();
    };
    let (mut s, mut e) = (a - para.start, b - para.start);
    if s == e {
        let Some(word) = word_at(para.text, s) else {
            return Vec::new();
        };
        (s, e) = (word.start, word.end);
    }
    let selected = &para.text[s..e];
    s += leading_ws(selected);
    e = s + selected.trim().len();
    if s >= e {
        return Vec::new();
    }
    let scope = scope_of_selection(para.text, s, e);
    let target = &para.text[s..e];
    let lines = mock_alternative_lines(target, scope);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let reason = match scope {
        Scope::Word => format!("AI alternative for \u{201C}{target}\u{201D}."),
        Scope::Sentence => "AI alternative for the sentence.".to_string(),
        Scope::Paragraph => "AI alternative for the paragraph.".to_string(),
    };
    accept_suggestions(&lines, &[target], scope.count(), scope)
        .into_iter()
        .map(|variant| {
            if scope == Scope::Word {
                with_article(para, s..e, &variant, &reason)
            } else {
                Suggestion {
                    range: para.start + s..para.start + e,
                    replacement: variant,
                    reason: reason.clone(),
                }
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Review: in-place suggestions (`resolveAnchor`, `canApplySuggestion`)

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewError {
    MissingAnchor,
    QuoteNotFound,
    InvalidOccurrence,
    OccurrenceOutOfRange { matches: usize },
    AmbiguousQuote { matches: Vec<Range<usize>> },
    NoChange,
}

/// An in-place suggestion anchored by quote, as `writeon review suggest --quote --replace`
/// makes one: the quote must be in the text, once, or picked by `occurrence` (from 1).
pub fn review_suggest(
    text: &str,
    quote: &str,
    replace: &str,
    reason: &str,
    occurrence: Option<usize>,
) -> Result<Suggestion, ReviewError> {
    if quote.is_empty() {
        return Err(ReviewError::MissingAnchor);
    }
    if occurrence == Some(0) {
        return Err(ReviewError::InvalidOccurrence);
    }
    let mut matches = Vec::new();
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(quote)) {
        matches.push(from + at..from + at + quote.len());
        from = next_boundary(text, from + at);
    }
    let range = match (occurrence, matches.len()) {
        (_, 0) => return Err(ReviewError::QuoteNotFound),
        (Some(k), found) if k > found => {
            return Err(ReviewError::OccurrenceOutOfRange { matches: found });
        }
        (Some(k), _) => matches[k - 1].clone(),
        (None, 1) => matches[0].clone(),
        (None, _) => return Err(ReviewError::AmbiguousQuote { matches }),
    };
    if replace == quote {
        return Err(ReviewError::NoChange);
    }
    Ok(Suggestion {
        range,
        replacement: replace.to_string(),
        reason: reason.to_string(),
    })
}

/// The offline reviewer's in-place suggestions: wordy phrases and weak intensifiers.
pub fn review(text: &str) -> Vec<Suggestion> {
    let mut rules: Vec<&(&str, &str, &str)> = REVIEW_RULES.iter().collect();
    rules.sort_by_key(|(phrase, _, _)| std::cmp::Reverse(phrase.len()));
    let mut out: Vec<Suggestion> = Vec::new();
    for (line_start, line) in lines(text) {
        if is_comment(line) {
            continue;
        }
        for (phrase, better, reason) in &rules {
            for hit in find_phrase(line, phrase) {
                if out.iter().any(|s| {
                    s.range.start < line_start + hit.end && line_start + hit.start < s.range.end
                }) {
                    continue;
                }
                let quote = &line[hit.clone()];
                let occurrence = text[..line_start + hit.start].matches(quote).count() + 1;
                if let Ok(s) = review_suggest(
                    text,
                    quote,
                    &match_case(quote, better),
                    reason,
                    Some(occurrence),
                ) {
                    out.push(s);
                }
            }
        }
    }
    out.sort_by_key(|s| s.range.start);
    out
}

/// Whole-word, case-blind occurrences of an ASCII phrase.
fn find_phrase(text: &str, phrase: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + phrase.len() <= text.len() {
        let end = at + phrase.len();
        let hit = text
            .get(at..end)
            .is_some_and(|w| w.eq_ignore_ascii_case(phrase))
            && !text[..at].chars().next_back().is_some_and(is_wordish)
            && !text[end..].chars().next().is_some_and(is_wordish);
        if hit {
            out.push(at..end);
            at = end;
        } else {
            at = next_boundary(text, at);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// Guarded apply

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The range is not inside the text the suggestion was made against, or the current text.
    OutOfRange,
    /// The range splits a UTF-8 character.
    NotCharBoundary,
    /// The text under the range changed since the suggestion was made; it will not overwrite it.
    Stale,
    /// The replacement is what is already there.
    NoChange,
    /// Another suggestion applied in the same batch covers part of this range.
    Overlap,
}

/// FNV-1a 32-bit hash over UTF-16 code units, as 8 hex digits (`contentHash`).
pub fn content_hash(text: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

/// What a suggestion replaces, in the text it was made against.
pub fn quote<'a>(original: &'a str, suggestion: &Suggestion) -> Option<&'a str> {
    original.get(suggestion.range.clone())
}

fn check(current: &str, original: &str, s: &Suggestion) -> Result<(), ApplyError> {
    let r = s.range.clone();
    if r.start > r.end || r.end > original.len() || r.end > current.len() {
        return Err(ApplyError::OutOfRange);
    }
    let (Some(was), Some(now)) = (original.get(r.clone()), current.get(r)) else {
        return Err(ApplyError::NotCharBoundary);
    };
    if now != was || content_hash(now) != content_hash(was) {
        return Err(ApplyError::Stale);
    }
    if s.replacement == now {
        return Err(ApplyError::NoChange);
    }
    Ok(())
}

/// Applies one suggestion made against `original` to `current`, refusing when the text
/// under it is no longer what it was.
pub fn apply(current: &str, original: &str, suggestion: &Suggestion) -> Result<String, ApplyError> {
    check(current, original, suggestion)?;
    let mut out = String::with_capacity(current.len() + suggestion.replacement.len());
    out.push_str(&current[..suggestion.range.start]);
    out.push_str(&suggestion.replacement);
    out.push_str(&current[suggestion.range.end..]);
    Ok(out)
}

/// The result of applying a batch: the new text, the indexes applied and those skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub text: String,
    pub applied: Vec<usize>,
    pub skipped: Vec<(usize, ApplyError)>,
}

/// Applies every suggestion that still fits, as one edit (**Fix all**, **Ghost all**).
/// A stale or overlapping suggestion is skipped, not forced.
pub fn apply_all(current: &str, original: &str, list: &[Suggestion]) -> Applied {
    let mut order: Vec<usize> = (0..list.len()).collect();
    order.sort_by_key(|&i| (list[i].range.start, list[i].range.end));
    let mut chosen: Vec<usize> = Vec::new();
    let mut skipped = Vec::new();
    for i in order {
        if let Err(e) = check(current, original, &list[i]) {
            skipped.push((i, e));
        } else if chosen
            .last()
            .is_some_and(|&last| list[i].range.start < list[last].range.end)
        {
            skipped.push((i, ApplyError::Overlap));
        } else {
            chosen.push(i);
        }
    }
    let mut text = current.to_string();
    for &i in chosen.iter().rev() {
        text.replace_range(list[i].range.clone(), &list[i].replacement);
    }
    skipped.sort_by_key(|(i, _)| *i);
    let mut applied = chosen;
    applied.sort_unstable();
    Applied {
        text,
        applied,
        skipped,
    }
}

// ---------------------------------------------------------------------------------------
// The offline model. Deterministic stand-in for the provider: it answers in the same
// shapes a live model does, and its answers go through the same guards.

const FILLERS: [&str; 20] = [
    "in my view",
    "to be honest",
    "i think",
    "kind of",
    "sort of",
    "of course",
    "in fact",
    "basically",
    "actually",
    "really",
    "quite",
    "very",
    "just",
    "simply",
    "totally",
    "literally",
    "obviously",
    "honestly",
    "definitely",
    "certainly",
];

const THROWAWAY: [&str; 6] = [
    "nothing much",
    "filler",
    "anyway",
    "needless to say",
    "for what it's worth",
    "as i said",
];

/// The first filler in `s`, as the byte range to delete and whether it opened the sentence.
fn next_filler(s: &str) -> Option<(Range<usize>, bool)> {
    let mut best: Option<Range<usize>> = None;
    for phrase in FILLERS {
        if let Some(hit) = find_phrase(s, phrase).into_iter().next()
            && best.as_ref().is_none_or(|b| hit.start < b.start)
        {
            best = Some(hit);
        }
    }
    let hit = best?;
    let (before, after) = (&s[..hit.start], &s[hit.end..]);
    let at_start = before.trim().is_empty();
    let range = if before.trim_end().ends_with(',') && after.starts_with(',') {
        before.trim_end().len() - 1..hit.end + 1
    } else if at_start {
        let tail = after.strip_prefix(',').unwrap_or(after);
        hit.start..s.len() - tail.trim_start().len()
    } else if starts_ws(after) {
        hit.start..hit.end + leading_ws(after)
    } else {
        hit.start - trailing_ws(before)..hit.end
    };
    Some((range, at_start))
}

/// The sentence with its filler deleted, and nothing else changed but the capital of a new
/// first word.
fn mock_shorten(sentence: &str) -> String {
    let mut s = sentence.to_string();
    let capital = sentence.trim_start().starts_with(char::is_uppercase);
    while let Some((range, at_start)) = next_filler(&s) {
        let mut next = String::new();
        next.push_str(&s[..range.start]);
        next.push_str(&s[range.end..]);
        if at_start && capital {
            let lead = leading_ws(&next);
            next = next[..lead].to_string() + &upper_first(&next[lead..]);
        }
        if count_words(&next) == 0 {
            break;
        }
        s = next;
    }
    s
}

fn mock_need(unit: &Unit, first_of_piece: bool, first_of_paragraph: bool, shorter: &str) -> i64 {
    let lower = unit.text.to_lowercase();
    if THROWAWAY.iter().any(|t| !find_phrase(&lower, t).is_empty()) {
        1
    } else if first_of_piece {
        5
    } else if first_of_paragraph {
        4
    } else if count_words(shorter) <= 4 || shorter != unit.text {
        2
    } else {
        3
    }
}

fn mock_trim_answer(paras: &[Para]) -> Vec<LabSentence> {
    let units = trim_units(paras);
    let mut last_n = 0;
    units
        .iter()
        .map(|u| {
            let shorter = mock_shorten(u.text);
            let need = mock_need(u, u.s == 1, u.n != last_n, &shorter);
            last_n = u.n;
            LabSentence {
                s: u.s as i64,
                text: shorter,
                need: Some(need),
            }
        })
        .collect()
}

const MISSPELLINGS: [(&str, &str); 44] = [
    ("teh", "the"),
    ("hte", "the"),
    ("adn", "and"),
    ("taht", "that"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("seperate", "separate"),
    ("definately", "definitely"),
    ("occured", "occurred"),
    ("untill", "until"),
    ("wich", "which"),
    ("thier", "their"),
    ("becuase", "because"),
    ("beleive", "believe"),
    ("freind", "friend"),
    ("wierd", "weird"),
    ("accomodate", "accommodate"),
    ("goverment", "government"),
    ("enviroment", "environment"),
    ("tommorow", "tomorrow"),
    ("existance", "existence"),
    ("acheive", "achieve"),
    ("alot", "a lot"),
    ("truely", "truly"),
    ("arguement", "argument"),
    ("calender", "calendar"),
    ("concious", "conscious"),
    ("embarass", "embarrass"),
    ("foward", "forward"),
    ("grammer", "grammar"),
    ("independant", "independent"),
    ("neccessary", "necessary"),
    ("occassion", "occasion"),
    ("persue", "pursue"),
    ("posession", "possession"),
    ("publically", "publicly"),
    ("refered", "referred"),
    ("succesful", "successful"),
    ("suprise", "surprise"),
    ("writting", "writing"),
    ("doesnt", "doesn't"),
    ("didnt", "didn't"),
    ("isnt", "isn't"),
    ("wouldnt", "wouldn't"),
];

/// Whether the guard, reading `quote`, lands on `range`: every earlier place the quote
/// appears must already be taken by an earlier fix.
fn lands_on(text: &str, quote: &str, range: &Range<usize>, taken: &[Range<usize>]) -> bool {
    let mut found = locate(text, quote, 0);
    while let Some(r) = found {
        if r == *range {
            return true;
        }
        if r.start > range.start || !taken.contains(&r) {
            return false;
        }
        found = locate(text, quote, next_boundary(text, r.start));
    }
    false
}

/// A fix of tokens `from..to` (exclusive) whose quote the guard will place where it is
/// meant: the passage grows a word at a time, to the right first, until it does.
fn quoted_fix(
    p: &Para,
    tokens: &[(usize, &str)],
    from: usize,
    to: usize,
    fixed: &str,
    reason: &str,
    taken: &mut Vec<Range<usize>>,
) -> LabFix {
    let span = |a: usize, b: usize| tokens[a].0..tokens[b - 1].0 + tokens[b - 1].1.len();
    let core = span(from, to);
    let (mut a, mut b) = (from, to);
    let grow_right = |b: usize| {
        let mut b = b + 1;
        while b < tokens.len() && is_space_token(tokens[b - 1].1) {
            b += 1;
        }
        b.min(tokens.len())
    };
    let grow_left = |a: usize| {
        let mut a = a - 1;
        while a > 0 && is_space_token(tokens[a].1) {
            a -= 1;
        }
        a
    };
    loop {
        let range = span(a, b);
        if lands_on(p.text, &p.text[range.clone()], &range, taken) || (a == 0 && b == tokens.len())
        {
            taken.push(range.clone());
            let replace = format!(
                "{}{fixed}{}",
                &p.text[range.start..core.start],
                &p.text[core.end..range.end]
            );
            return LabFix {
                n: p.n as i64,
                find: p.text[range].to_string(),
                replace,
                reason: reason.to_string(),
            };
        }
        if b < tokens.len() && (b - to) <= (from - a) {
            b = grow_right(b);
        } else if a > 0 {
            a = grow_left(a);
        } else {
            b = grow_right(b);
        }
    }
}

fn mock_typo_answer(paras: &[Para]) -> Vec<LabFix> {
    let mut out = Vec::new();
    for p in paras {
        let tokens = tokenize(p.text);
        let mut taken: Vec<Range<usize>> = Vec::new();
        let mut fix = |from: usize, to: usize, fixed: String, reason: &str| {
            quoted_fix(p, &tokens, from, to, &fixed, reason, &mut taken)
        };
        let mut i = 0;
        while i < tokens.len() {
            let token = tokens[i].1;
            let lower = token.to_lowercase();
            if is_word_token(token) {
                // "had had" and "that that" are often meant.
                let doubled = matches!(
                    (tokens.get(i + 1), tokens.get(i + 2)),
                    (Some((_, " ")), Some((_, next))) if is_word_token(next) && next.to_lowercase() == lower && lower != "had" && lower != "that"
                );
                if doubled {
                    out.push(fix(i, i + 3, token.to_string(), "Doubled word."));
                    i += 3;
                    continue;
                }
                if let Some((_, right)) = MISSPELLINGS.iter().find(|(wrong, _)| *wrong == lower) {
                    out.push(fix(i, i + 1, match_case(token, right), "Misspelled."));
                } else if token == "i"
                    && tokens
                        .get(i + 1)
                        .is_none_or(|(_, t)| *t != "." && *t != "'" && *t != "\u{2019}")
                {
                    out.push(fix(
                        i,
                        i + 1,
                        "I".to_string(),
                        "Capitalize \u{201C}I\u{201D}.",
                    ));
                }
            } else if is_space_token(token)
                && i > 0
                && is_word_token(tokens[i - 1].1)
                && !token.contains('\n')
                && let Some((_, mark)) = tokens
                    .get(i + 1)
                    .filter(|(_, t)| matches!(*t, "," | "." | ";" | ":" | "!" | "?"))
                    .filter(|_| tokens.get(i + 2).is_none_or(|(_, t)| is_space_token(t)))
            {
                out.push(fix(
                    i - 1,
                    i + 2,
                    format!("{}{mark}", tokens[i - 1].1),
                    "Space before punctuation.",
                ));
            }
            i += 1;
        }
    }
    out
}

const THESAURUS: [(&str, [&str; 5]); 22] = [
    ("keeps", ["retains", "stores", "guards", "saves", "hoards"]),
    ("corner", ["nook", "edge", "angle", "bend", "spot"]),
    ("good", ["fine", "solid", "strong", "sound", "decent"]),
    ("bad", ["poor", "weak", "rough", "grim", "awful"]),
    ("big", ["large", "huge", "vast", "major", "broad"]),
    ("small", ["little", "tiny", "modest", "slight", "minor"]),
    (
        "important",
        ["key", "vital", "central", "essential", "major"],
    ),
    (
        "use",
        ["apply", "employ", "rely on", "draw on", "work with"],
    ),
    ("make", ["build", "create", "form", "shape", "produce"]),
    (
        "show",
        ["reveal", "display", "present", "point out", "prove"],
    ),
    ("help", ["aid", "assist", "support", "serve", "back"]),
    ("start", ["begin", "launch", "open", "kick off", "set out"]),
    ("idea", ["thought", "notion", "plan", "concept", "angle"]),
    ("fast", ["quick", "rapid", "swift", "brisk", "speedy"]),
    (
        "hard",
        ["tough", "difficult", "demanding", "rough", "tricky"],
    ),
    ("easy", ["simple", "plain", "smooth", "light", "painless"]),
    ("think", ["believe", "suspect", "reckon", "feel", "figure"]),
    ("stay", ["remain", "last", "hold", "persist", "linger"]),
    (
        "trouble",
        ["problem", "difficulty", "bother", "snag", "strain"],
    ),
    ("piece", ["essay", "text", "draft", "article", "work"]),
    ("draft", ["version", "sketch", "outline", "attempt", "take"]),
    (
        "writer",
        ["author", "scribe", "essayist", "wordsmith", "penman"],
    ),
];

fn synonyms(word: &str) -> Option<&'static [&'static str; 5]> {
    let lower = word.to_lowercase();
    THESAURUS
        .iter()
        .find(|(w, _)| *w == lower)
        .map(|(_, alts)| alts)
}

/// Every known word of `text` swapped for its first synonym, matching case.
fn mock_swap(text: &str) -> String {
    tokenize(text)
        .into_iter()
        .map(|(_, t)| match synonyms(t) {
            Some(alts) if is_word_token(t) => match_case(t, alts[0]),
            _ => t.to_string(),
        })
        .collect()
}

/// The offline model's answer for alternatives: one per line, as a provider streams them.
fn mock_alternative_lines(target: &str, scope: Scope) -> Vec<String> {
    match scope {
        Scope::Word => synonyms(target).map_or_else(Vec::new, |alts| {
            alts.iter().map(|a| match_case(target, a)).collect()
        }),
        Scope::Sentence | Scope::Paragraph => {
            let shorter: String = {
                let mut out = String::new();
                let mut at = 0;
                for r in sentences(target) {
                    out.push_str(&target[at..r.start]);
                    out.push_str(&mock_shorten(&target[r.clone()]));
                    at = r.end;
                }
                out + &target[at..]
            };
            vec![shorter.clone(), mock_swap(target), mock_swap(&shorter)]
        }
    }
}

const REVIEW_RULES: [(&str, &str, &str); 18] = [
    ("in order to", "to", "Shorter, same meaning."),
    ("due to the fact that", "because", "Shorter, same meaning."),
    ("at this point in time", "now", "Shorter, same meaning."),
    ("in the event that", "if", "Shorter, same meaning."),
    ("for the purpose of", "for", "Shorter, same meaning."),
    ("a large number of", "many", "Shorter, same meaning."),
    ("the majority of", "most", "Shorter, same meaning."),
    ("is able to", "can", "Shorter, same meaning."),
    ("are able to", "can", "Shorter, same meaning."),
    ("has the ability to", "can", "Shorter, same meaning."),
    (
        "make a decision",
        "decide",
        "Use the verb, not a noun phrase.",
    ),
    (
        "in spite of the fact that",
        "although",
        "Shorter, same meaning.",
    ),
    ("very good", "crisp", "Stronger adjective."),
    ("very big", "huge", "Stronger adjective."),
    ("very small", "tiny", "Stronger adjective."),
    ("very important", "essential", "Stronger adjective."),
    ("very bad", "awful", "Stronger adjective."),
    ("very tired", "exhausted", "Stronger adjective."),
];

// ---------------------------------------------------------------------------------------
// Lab marking passes: weak, long, convoluted, tone, filler

const FILLER_PHRASES: &[&str] = &[
    "as a matter of fact",
    "at the end of the day",
    "in order to",
    "it seems that",
    "it is worth noting that",
    "for all intents and purposes",
    "in my view",
    "in my opinion",
    "kind of",
    "sort of",
    "i think",
    "i guess",
    "actually",
    "basically",
    "essentially",
    "literally",
    "really",
    "quite",
    "somewhat",
    "perhaps",
    "just",
    "very",
];

const CONVOLUTED_PHRASES: &[&str] = &[
    "with respect to",
    "in terms of",
    "in spite of the fact that",
    "due to the fact that",
    "for the purpose of",
    "at this point in time",
    "in the event that",
    "utilize",
    "facilitate",
    "implementation of",
];

const TONE_OUTLIERS: &[(&str, &str)] = &[
    ("utilize", "More formal than surrounding prose; try 'use'."),
    ("leverage", "Corporate jargon; clashes with plain prose."),
    ("synergy", "Corporate jargon; clashes with plain prose."),
    ("paradigm", "Academic/corporate register clash."),
    ("henceforth", "Archaic formal register."),
    ("aforementioned", "Legalistic register."),
    ("endeavor", "Formal register; try 'try'."),
    ("moreover", "Formal transition; try 'also' or split."),
    ("furthermore", "Formal transition; try 'also' or split."),
    ("gonna", "Casual speech in written prose."),
    ("wanna", "Casual speech in written prose."),
    ("kinda", "Casual speech in written prose."),
    ("lol", "Chat slang in written prose."),
    ("super", "Casual intensifier."),
    ("awesome", "Casual intensifier."),
    ("stuff", "Vague casual noun."),
];

fn find_word_phrase(haystack: &str, phrase: &str) -> Vec<Range<usize>> {
    let lower = haystack.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(phrase) {
        let start = from + rel;
        let end = start + phrase.len();
        if haystack.is_char_boundary(start) && haystack.is_char_boundary(end) {
            let before_ok = haystack[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !is_wordish(c));
            let after_ok = haystack[end..]
                .chars()
                .next()
                .is_none_or(|c| !is_wordish(c));
            if before_ok && after_ok {
                out.push(start..end);
            }
        }
        from = end;
    }
    out
}

/// Marks hedges and filler phrases inside offered body paragraphs.
pub fn mark_filler(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let mut out = Vec::new();
    for p in paras {
        let mut occupied: Vec<Range<usize>> = Vec::new();
        for phrase in FILLER_PHRASES {
            for r in find_word_phrase(p.text, phrase) {
                let abs = p.start + r.start..p.start + r.end;
                if occupied
                    .iter()
                    .any(|o| abs.start < o.end && o.start < abs.end)
                {
                    continue;
                }
                occupied.push(abs.clone());
                out.push(Suggestion {
                    range: abs,
                    replacement: String::new(),
                    reason: format!("Filler / hedge: \"{}\"", &p.text[r]),
                });
            }
        }
    }
    out.sort_by_key(|s| s.range.start);
    out
}

/// Marks sentences that run long (24+ words, or 18+ words with 3+ commas/semicolons).
pub fn mark_long(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let mut out = Vec::new();
    for p in paras {
        for r in sentences(p.text) {
            let s = &p.text[r.clone()];
            let words = count_words(s);
            let clauses = s.chars().filter(|&c| matches!(c, ',' | ';' | '—')).count();
            if words >= 24 || (words >= 18 && clauses >= 3) {
                out.push(Suggestion {
                    range: p.start + r.start..p.start + r.end,
                    replacement: s.to_string(),
                    reason: format!("Long sentence ({words} words); consider splitting."),
                });
            }
        }
    }
    out
}

/// Marks convoluted sentences (nested clauses, parentheticals, or heavy nominalizations).
pub fn mark_convoluted(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let mut out = Vec::new();
    for p in paras {
        for r in sentences(p.text) {
            let s = &p.text[r.clone()];
            let commas = s.chars().filter(|&c| c == ',').count();
            let semis = s.chars().filter(|&c| c == ';').count();
            let parens = s.chars().filter(|&c| c == '(').count();
            let has_jargon = CONVOLUTED_PHRASES
                .iter()
                .any(|ph| !find_word_phrase(s, ph).is_empty());
            if has_jargon || commas >= 3 || semis >= 1 || parens >= 1 {
                out.push(Suggestion {
                    range: p.start + r.start..p.start + r.end,
                    replacement: s.to_string(),
                    reason: "Convoluted phrasing; untangle into direct clauses.".into(),
                });
            }
        }
    }
    out
}

/// Marks weak, hedged, or repetitive sentences.
pub fn mark_weak(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let mut out = Vec::new();
    let mut prev_words: HashSet<String> = HashSet::new();
    for p in paras {
        for r in sentences(p.text) {
            let s = &p.text[r.clone()];
            let lower = s.to_ascii_lowercase();
            let words: Vec<String> = bare_words(s).into_iter().filter(|w| w.len() > 3).collect();
            let filler_hits = FILLER_PHRASES
                .iter()
                .filter(|ph| !find_word_phrase(s, ph).is_empty())
                .count();
            let generic_lead = lower.starts_with("there is ")
                || lower.starts_with("there are ")
                || lower.starts_with("it is important")
                || lower.starts_with("this is ");
            let overlap = if words.is_empty() || prev_words.is_empty() {
                0
            } else {
                words.iter().filter(|w| prev_words.contains(*w)).count()
            };
            let repetitive = !words.is_empty() && overlap * 2 >= words.len() && words.len() >= 4;
            if filler_hits >= 2 || generic_lead || repetitive {
                let reason = if repetitive {
                    "Repeats earlier sentence; consider cutting."
                } else if generic_lead {
                    "Weak opener; lead with the real subject."
                } else {
                    "Hedged sentence; tighten or cut."
                };
                out.push(Suggestion {
                    range: p.start + r.start..p.start + r.end,
                    replacement: s.to_string(),
                    reason: reason.into(),
                });
            }
            prev_words = words.into_iter().collect();
        }
    }
    out
}

/// Marks words that clash with the surrounding register / tone.
pub fn mark_tone(text: &str, selection: Option<Range<usize>>) -> Vec<Suggestion> {
    let scope = lab_scope(text, selection);
    let paras = offered(text, scope.as_ref());
    let mut out = Vec::new();
    for p in paras {
        for &(word, why) in TONE_OUTLIERS {
            for r in find_word_phrase(p.text, word) {
                out.push(Suggestion {
                    range: p.start + r.start..p.start + r.end,
                    replacement: p.text[r].to_string(),
                    reason: why.into(),
                });
            }
        }
    }
    out.sort_by_key(|s| s.range.start);
    out
}

// ---------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn quotes<'a>(text: &'a str, list: &[Suggestion]) -> Vec<&'a str> {
        list.iter().map(|s| &text[s.range.clone()]).collect()
    }

    fn applied(text: &str, list: &[Suggestion]) -> String {
        let done = apply_all(text, text, list);
        assert!(done.skipped.is_empty(), "skipped: {:?}", done.skipped);
        done.text
    }

    fn said(entries: &[(i64, &str, i64)]) -> Vec<LabSentence> {
        entries
            .iter()
            .map(|&(s, text, need)| LabSentence {
                s,
                text: text.to_string(),
                need: Some(need),
            })
            .collect()
    }

    // The piece from tests/ui/lab-trim.js, without its ghosted aside.
    const S1: &str = "Much of the trouble, in my view, comes from wanting every line to stay.";
    const P2: &str = "Keep what earns its place and really nothing else, then stop.";
    const P3: [&str; 7] = [
        "A last paragraph that the trim leaves alone, at least to begin with.",
        "It is here so that the piece is long enough for a tenth of it to be worth the taking.",
        "What goes first is padding, and this has none.",
        "What goes next is whatever the piece could do without, like this sentence about nothing much.",
        "Then come the sentences that add a little, of which this is one, though only just.",
        "And last the ones a reader would miss, if not by much.",
        "The rest stays whatever is asked, because without it there would be no piece left to speak of.",
    ];

    fn trim_doc() -> String {
        format!(
            "# The short version\n\n{S1} It rarely works out that way.\n\n{P2}\n\n{}\n",
            P3.join(" ")
        )
    }

    fn trim_said() -> Vec<LabSentence> {
        let mut out = said(&[
            (1, "The trouble comes from wanting every line to stay.", 5),
            (2, "It rarely works out that way.", 1),
            (3, "Keep what earns its place and nothing else.", 5),
        ]);
        for (i, need) in [5, 4, 5, 2, 3, 4, 5].into_iter().enumerate() {
            out.push(LabSentence {
                s: 4 + i as i64,
                text: P3[i].to_string(),
                need: Some(need),
            });
        }
        out
    }

    #[test]
    fn splits_sentences_like_the_original() {
        let text = "Dr. Smith came home. It was late! Was it? \"Yes.\" The end";
        let got: Vec<&str> = sentences(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(
            got,
            [
                "Dr. Smith came home.",
                "It was late!",
                "Was it?",
                "\"Yes.\"",
                "The end"
            ]
        );
        let text = "Version 2.5 ships. e.g. this stays together.";
        assert_eq!(sentences(text).len(), 1);
    }

    #[test]
    fn aligns_a_deletion_with_its_case_fix() {
        let cuts =
            align_deletion(S1, "The trouble comes from wanting every line to stay.").unwrap();
        let runs: Vec<&str> = cuts.runs.iter().map(|r| &S1[r.clone()]).collect();
        assert_eq!(runs, ["Much of ", ", in my view,"]);
        assert_eq!(
            cuts.case_fixes,
            [CaseFix {
                range: 8..11,
                text: "The".into(),
                run: 0
            }]
        );
    }

    #[test]
    fn refuses_anything_but_a_deletion() {
        assert!(align_deletion(S1, "The trouble comes from wanting every word to stay.").is_none());
        assert!(align_deletion(S1, "Trouble much of the comes.").is_none());
        assert!(align_deletion(S1, "   ").is_none());
        // A case change is allowed only on the first word kept after a cut.
        assert!(align_deletion("Keep it here.", "keep it here.").is_none());
    }

    #[test]
    fn trim_levels_match_the_lab_fixture() {
        let doc = trim_doc();
        assert_eq!(total_words(&doc), 138);
        let answer = trim_said();
        for (percent, cut, also) in [
            (10, 14, vec![]),
            (20, 30, vec![P3[3]]),
            (30, 46, vec![P3[3], P3[4]]),
            (50, 66, vec![P3[1], P3[3], P3[4]]),
        ] {
            let list = trim_with_answer(&doc, percent, None, &answer);
            let after = applied(&doc, &list);
            assert_eq!(
                total_words(&doc) - total_words(&after),
                cut,
                "level {percent}%"
            );
            let got = quotes(&doc, &list);
            for expected in [
                "Much of the",
                ", in my view,",
                " It rarely works out that way.",
                "really ",
                ", then stop",
            ] {
                assert!(
                    got.contains(&expected),
                    "{percent}% misses {expected:?} in {got:?}"
                );
            }
            for sentence in also {
                assert!(
                    got.iter().any(|q| q.trim() == sentence),
                    "{percent}% misses {sentence:?}"
                );
            }
            assert_eq!(
                got.len(),
                5 + if percent == 10 {
                    0
                } else {
                    [0, 0, 1, 2, 0, 3][(percent / 10) as usize]
                }
            );
        }
        let slight = applied(&doc, &trim_with_answer(&doc, 10, None, &answer));
        assert!(slight.contains("The trouble comes from wanting every line to stay.\n"));
        assert!(slight.contains("Keep what earns its place and nothing else.\n"));
    }

    #[test]
    fn heavier_levels_hold_everything_the_lighter_took() {
        let doc = trim_doc();
        let answer = trim_said();
        let mut before: Vec<Suggestion> = Vec::new();
        for percent in TRIM_LEVELS {
            let now = trim_with_answer(&doc, percent, None, &answer);
            for s in &before {
                assert!(
                    now.iter()
                        .any(|n| n.range.start <= s.range.start && s.range.end <= n.range.end),
                    "{percent}% dropped {s:?}"
                );
            }
            before = now;
        }
    }

    #[test]
    fn essential_sentences_go_only_at_half() {
        let doc = "One two three four five six seven. Eight nine ten eleven twelve.\n";
        let answer = said(&[
            (1, "One two three four five six seven.", 5),
            (2, "Eight nine ten eleven twelve.", 5),
        ]);
        assert!(trim_with_answer(doc, 30, None, &answer).is_empty());
        let half = trim_with_answer(doc, 50, None, &answer);
        assert_eq!(quotes(doc, &half), [" Eight nine ten eleven twelve."]);
        // The piece itself never goes whole.
        assert!(applied(doc, &half).contains("One two"));
    }

    #[test]
    fn trim_answer_guards_reject_rewrites_and_follow_slipped_numbers() {
        let doc = trim_doc();
        let paras = offered(&doc, None);
        // A rewrite is rejected; reworded but alike still counts for its need, losing nothing.
        let checked = guard_trim(
            &paras,
            &said(&[
                (1, "The trouble is wanting every line kept.", 1),
                (2, "Something else entirely about cats.", 1),
            ]),
        );
        assert_eq!(checked.rejected, 2);
        assert_eq!(checked.items.len(), 1);
        assert!(checked.items[0].cuts.runs.is_empty());
        // Every number one too high: the slip is found and the cuts land on the right sentences.
        let slipped: Vec<LabSentence> = trim_said()
            .into_iter()
            .map(|e| LabSentence { s: e.s + 1, ..e })
            .collect();
        let checked = guard_trim(&paras, &slipped);
        assert_eq!(checked.items.first().map(|f| f.s), Some(1));
        assert!(!checked.items[0].cuts.runs.is_empty());
        // A sentence number given again in front of the text is taken off.
        let checked = guard_trim(
            &paras,
            &said(&[(2, "[2] It rarely works out that way.", 3)]),
        );
        assert_eq!((checked.rejected, checked.items.len()), (0, 1));
    }

    const P0: &str = "Above paragraph has teh decoy typo and really quite lots of decoy padding that must never be touched when scoped.";
    const TARGET: &str = "In my view, this first selected sentence has really quite obvious teh padding here. This second selected sentence carries real weight and must stay completely intact. This third selected sentence is extra filler that can easily go right now.";
    const BELOW: &str = "Below paragraph is intentionally long so that a whole-piece trim has a much larger word count than the selection alone. Every sentence down here adds weight to the document and includes teh decoy word plus really quite obvious padding. Nothing in this closing paragraph should be scanned, marked, fixed, or faded during a scoped Lab pass.";

    fn scoped_doc() -> (String, Range<usize>) {
        let doc = format!(
            "# Scoped Lab test\n\n{P0}\n\nLead teh untouched. {TARGET} Tail teh untouched.\n\n{BELOW}\n"
        );
        let start = doc.find(TARGET).unwrap();
        (doc, start..start + TARGET.len())
    }

    #[test]
    fn scoped_trim_matches_the_lab_fixture() {
        let (doc, sel) = scoped_doc();
        assert_eq!(selection_words(&doc, sel.clone()), 39);
        let answer = said(&[
            (
                1,
                "This first selected sentence has obvious teh padding here.",
                5,
            ),
            (
                2,
                "This second selected sentence carries real weight and must stay completely intact.",
                5,
            ),
            (
                3,
                "This third selected sentence is extra filler that can easily go right now.",
                2,
            ),
        ]);
        let list = trim_with_answer(&doc, 10, Some(sel.clone()), &answer);
        assert_eq!(quotes(&doc, &list), ["In my view, this", "really quite "]);
        assert_eq!(list[0].replacement, "This");
        let after = applied(&doc, &list);
        let trimmed_target =
            &after[sel.start..sel.start + TARGET.len() - (doc.len() - after.len())];
        assert_eq!(count_words(trimmed_target), 34);
        assert!(after.contains(
            "Lead teh untouched. This first selected sentence has obvious teh padding here."
        ));
        assert!(
            after.contains(P0) && after.contains(BELOW) && after.contains("Tail teh untouched.")
        );
        // Tighten more stays scoped too: 20% of 39 is 8, which whole sentences cannot meet better.
        let tighter = trim_with_answer(&doc, 20, Some(sel.clone()), &answer);
        assert!(
            tighter
                .iter()
                .all(|s| sel.start <= s.range.start && s.range.end <= sel.end)
        );
    }

    #[test]
    fn offline_trim_stays_inside_an_eligible_selection() {
        let (doc, sel) = scoped_doc();
        let list = scoped_suggestions(&doc, "trim", sel.clone());
        assert!(!list.is_empty());
        assert!(
            list.iter()
                .all(|s| sel.start <= s.range.start && s.range.end <= sel.end),
            "{list:?}"
        );
        assert_eq!(quotes(&doc, &list)[0], "In my view, this");
        let after = applied(&doc, &list);
        assert!(after.contains("This first selected sentence has obvious teh padding here."));
        assert!(after.contains(P0) && after.contains(BELOW));
    }

    #[test]
    fn short_selections_fall_back_to_the_whole_piece() {
        let (doc, _) = scoped_doc();
        let lead = doc.find("Lead teh untouched.").unwrap();
        let sel = lead..lead + "Lead teh untouched.".len();
        assert_eq!(selection_words(&doc, sel.clone()), 3);
        assert_eq!(lab_scope(&doc, Some(sel.clone())), None);
        assert_eq!(
            scoped_suggestions(&doc, "typos", sel),
            suggestions(&doc, "typos")
        );
        assert_eq!(lab_scope(&doc, Some(5..5)), None);
    }

    #[test]
    fn offline_typos_fix_only_the_scoped_slice() {
        let (doc, sel) = scoped_doc();
        let list = scoped_suggestions(&doc, "typos", sel.clone());
        assert_eq!(quotes(&doc, &list), ["teh"]);
        assert_eq!(list[0].replacement, "the");
        assert_eq!(list[0].reason, "Misspelled.");
        let after = applied(&doc, &list);
        assert_eq!(
            after,
            doc.replacen(TARGET, &TARGET.replace("teh", "the"), 1)
        );
        // The whole piece has five, in order, and never touches the heading.
        let all = suggestions(&doc, "typos");
        assert_eq!(all.len(), 5);
        assert!(all.windows(2).all(|w| w[0].range.end <= w[1].range.start));
    }

    #[test]
    fn offline_typos_cover_doubled_words_spacing_and_case() {
        let doc = "I beleive the the plan works , and i agree. Teh END.";
        let list = suggestions(doc, "typos");
        let got: Vec<(&str, &str)> = list
            .iter()
            .map(|s| (&doc[s.range.clone()], s.replacement.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("beleive", "believe"),
                ("the the", "the"),
                ("works ,", "works,"),
                ("i agree", "I agree"),
                ("Teh", "The")
            ]
        );
        assert_eq!(
            applied(doc, &list),
            "I believe the plan works, and I agree. The END."
        );
        // A misspelling inside a longer word is never what the quote lands on.
        let doc = "A sandwich, wich one?";
        let list = suggestions(doc, "typos");
        assert_eq!(quotes(doc, &list), ["wich one"]);
        assert_eq!(applied(doc, &list), "A sandwich, which one?");
        // Repeats map to successive places, even with other fixes between them.
        let doc = "teh one adn teh two teh";
        assert_eq!(
            applied(doc, &suggestions(doc, "typos")),
            "the one and the two the"
        );
        // Literal marks such as "type ?? here" are not a spacing mistake.
        assert!(suggestions("Or type ?? in the panel.", "typos").is_empty());
    }

    #[test]
    fn typo_answer_guards_match_parse_ts() {
        let doc = "Lead teh untouched. In my view teh rest goes, “quoted” here.\n\nSecond teh paragraph.\n";
        let fixes = |list: &[(i64, &str, &str)]| -> Vec<LabFix> {
            list.iter()
                .map(|&(n, find, replace)| LabFix {
                    n,
                    find: find.into(),
                    replace: replace.into(),
                    reason: " Misspelled. ".into(),
                })
                .collect()
        };
        // Repeated quotes mark the next occurrence each time; reasons are trimmed.
        let (list, rejected) =
            typos_with_answer(doc, None, &fixes(&[(1, "teh", "the"), (1, "teh", "the")]));
        assert_eq!(rejected, Rejected::default());
        assert_eq!(
            list.iter().map(|s| s.range.start).collect::<Vec<_>>(),
            [5, 31]
        );
        assert_eq!(list[0].reason, "Misspelled.");
        // Rewrites, no-ops and quotes that are not there are rejected and counted.
        let (list, rejected) = typos_with_answer(
            doc,
            None,
            &fixes(&[
                (
                    1,
                    "In my view teh rest goes",
                    "Honestly everything else leaves quickly now",
                ),
                (1, "teh", "teh"),
                (1, "zzz", "z"),
                (1, "teh", "the\nx"),
            ]),
        );
        assert!(list.is_empty());
        assert_eq!(
            rejected,
            Rejected {
                unmatched: 1,
                rewrite: 2,
                no_change: 1
            }
        );
        // A wrong paragraph number is corrected when one paragraph alone has the passage,
        // and a number in front of the passage is taken off.
        let (list, _) = typos_with_answer(
            doc,
            None,
            &fixes(&[
                (1, "Second teh", "Second the"),
                (2, "[2] paragraph", "[2] paragraphs"),
            ]),
        );
        assert_eq!(quotes(doc, &list), ["Second teh", "paragraph"]);
        // Straight quotes find curly ones, with byte offsets that hold.
        let (list, _) = typos_with_answer(
            doc,
            None,
            &fixes(&[(1, "\"quoted\" here", "\"quoted\" there")]),
        );
        assert_eq!(quotes(doc, &list), ["“quoted” here"]);
        assert_eq!(
            apply(doc, doc, &list[0]).unwrap(),
            doc.replace("“quoted” here", "\"quoted\" there")
        );
    }

    #[test]
    fn cleans_alternatives_like_the_ai_alts_fixture() {
        let lines = [
            "retains",
            "keeps",
            "- stores",
            "\"guards\"",
            "1. saves",
            "hoards",
            "extra one",
        ];
        assert_eq!(
            accept_suggestions(
                &lines,
                &["keeps", "remembers", "holds on to"],
                5,
                Scope::Word
            ),
            ["retains", "stores", "guards", "saves", "hoards"]
        );
        assert_eq!(
            clean_suggestion("Here are five alternatives:", Scope::Word),
            ""
        );
        assert_eq!(clean_suggestion("```", Scope::Word), "");
        assert_eq!(clean_suggestion("  **“nook.”**  ", Scope::Word), "nook");
        assert_eq!(
            clean_suggestion("\"He said \"no\" twice\"", Scope::Sentence),
            "\"He said \"no\" twice\""
        );
        assert_eq!(
            clean_suggestion("A sentence ends here.", Scope::Sentence),
            "A sentence ends here."
        );
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen";
        assert!(accept_suggestions(&[long], &[], 5, Scope::Word).is_empty());
    }

    #[test]
    fn offline_alternatives_for_words_with_case_and_articles() {
        let doc =
            "# Title\n\nThis one keeps the others too. Turn at a corner. Corner shops stay.\n";
        let list = suggestions(doc, "alternatives");
        let keeps: Vec<&str> = list
            .iter()
            .filter(|s| &doc[s.range.clone()] == "keeps")
            .map(|s| s.replacement.as_str())
            .collect();
        assert_eq!(keeps, ["retains", "stores", "guards", "saves", "hoards"]);
        let caret = doc.find("corner").unwrap() + 2;
        let at = scoped_suggestions(doc, "alternatives", caret..caret);
        let got: Vec<(&str, &str)> = at
            .iter()
            .map(|s| (&doc[s.range.clone()], s.replacement.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("corner", "nook"),
                ("a corner", "an edge"),
                ("a corner", "an angle"),
                ("corner", "bend"),
                ("corner", "spot")
            ]
        );
        assert!(
            list.iter()
                .any(|s| &doc[s.range.clone()] == "Corner" && s.replacement == "Nook")
        );
        assert!(
            list.iter()
                .all(|s| s.range.start > doc.find("Title").unwrap() + 5),
            "headings are left alone"
        );
        assert_eq!(
            apply(doc, doc, &at[2]).unwrap(),
            doc.replace("a corner", "an angle")
        );
    }

    #[test]
    fn offline_alternatives_for_sentences_and_paragraphs() {
        let para = "I think the trouble is really simple. It keeps coming back.";
        let doc = format!("{para}\n");
        let first = 0..para.find(" It").unwrap();
        let list = scoped_suggestions(&doc, "alternatives", first.clone());
        assert_eq!(list.len(), 3);
        assert!(
            list.iter()
                .all(|s| s.range == first && s.reason.contains("sentence"))
        );
        assert_eq!(list[0].replacement, "The trouble is simple.");
        assert_eq!(
            list[1].replacement,
            "I believe the problem is really simple."
        );
        let whole = scoped_suggestions(&doc, "alternatives", 0..para.len());
        assert_eq!(whole.len(), 3);
        assert!(whole[0].reason.contains("paragraph"));
        assert_eq!(
            whole[0].replacement,
            "The trouble is simple. It keeps coming back."
        );
        // An unknown word gets nothing rather than a made-up answer.
        let caret = doc.find("coming").unwrap();
        assert!(scoped_suggestions(&doc, "alternatives", caret..caret).is_empty());
    }

    #[test]
    fn review_suggestions_are_quote_anchored() {
        let doc = "We met in order to make a decision.\n\nIt was Very good. It was very good.\n";
        let list = suggestions(doc, "review");
        let got: Vec<(&str, &str)> = list
            .iter()
            .map(|s| (&doc[s.range.clone()], s.replacement.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("in order to", "to"),
                ("make a decision", "decide"),
                ("Very good", "Crisp"),
                ("very good", "crisp")
            ]
        );
        assert_eq!(
            applied(doc, &list),
            "We met to decide.\n\nIt was Crisp. It was crisp.\n"
        );
        let start = doc.find("It was").unwrap();
        let scoped = scoped_suggestions(doc, "review", start..doc.len());
        assert_eq!(scoped.len(), 2);
    }

    #[test]
    fn review_suggest_mirrors_resolve_anchor() {
        let doc = "very good and very good";
        assert_eq!(
            review_suggest(doc, "", "x", "", None),
            Err(ReviewError::MissingAnchor)
        );
        assert_eq!(
            review_suggest(doc, "great", "x", "", None),
            Err(ReviewError::QuoteNotFound)
        );
        assert_eq!(
            review_suggest(doc, "very good", "crisp", "", None),
            Err(ReviewError::AmbiguousQuote {
                matches: vec![0..9, 14..23]
            })
        );
        assert_eq!(
            review_suggest(doc, "very good", "crisp", "", Some(3)),
            Err(ReviewError::OccurrenceOutOfRange { matches: 2 })
        );
        assert_eq!(
            review_suggest(doc, "very good", "crisp", "", Some(0)),
            Err(ReviewError::InvalidOccurrence)
        );
        assert_eq!(
            review_suggest(doc, "and", "and", "", None),
            Err(ReviewError::NoChange)
        );
        let s = review_suggest(doc, "very good", "crisp", "Stronger adjective", Some(2)).unwrap();
        assert_eq!(apply(doc, doc, &s).unwrap(), "very good and crisp");
    }

    #[test]
    fn apply_refuses_stale_or_broken_ranges() {
        let original = "Café teh menu. Nice.";
        let list = suggestions(original, "typos");
        assert_eq!(quotes(original, &list), ["teh"]);
        assert_eq!(
            list[0].range,
            6..9,
            "byte offsets past a multibyte character"
        );
        assert_eq!(
            apply(original, original, &list[0]).unwrap(),
            "Café the menu. Nice."
        );
        // Someone edited the word: the guard will not overwrite it.
        let edited = original.replace("teh", "tha");
        assert_eq!(apply(&edited, original, &list[0]), Err(ApplyError::Stale));
        let short = "Café";
        assert_eq!(
            apply(short, original, &list[0]),
            Err(ApplyError::OutOfRange)
        );
        let split = Suggestion {
            range: 4..5,
            replacement: "e".into(),
            reason: String::new(),
        };
        assert_eq!(
            apply(original, original, &split),
            Err(ApplyError::NotCharBoundary)
        );
        let same = Suggestion {
            range: 6..9,
            replacement: "teh".into(),
            reason: String::new(),
        };
        assert_eq!(apply(original, original, &same), Err(ApplyError::NoChange));
        assert_eq!(content_hash(""), "811c9dc5");
        assert_eq!(content_hash("a"), "e40c292c");
    }

    #[test]
    fn apply_all_skips_what_no_longer_fits() {
        let original = "teh one adn teh two";
        let mut list = suggestions(original, "typos");
        assert_eq!(list.len(), 3);
        list.push(Suggestion {
            range: 0..7,
            replacement: "x".into(),
            reason: String::new(),
        });
        let current = original.replacen("adn", "and", 1);
        let done = apply_all(&current, original, &list);
        assert_eq!(done.text, "the one and the two");
        assert_eq!(done.applied, [0, 2]);
        assert_eq!(
            done.skipped,
            [(1, ApplyError::Stale), (3, ApplyError::Overlap)]
        );
    }

    #[test]
    fn modes_are_deterministic_and_unknown_modes_are_empty() {
        let (doc, _) = scoped_doc();
        for mode in ["trim", "typos", "alternatives", "review", " Trim "] {
            assert_eq!(suggestions(&doc, mode), suggestions(&doc, mode));
        }
        assert!(suggestions(&doc, "rewrite").is_empty());
        assert!(suggestions("", "trim").is_empty());
        assert!(suggestions("# Only a heading\n", "typos").is_empty());
        for mode in ["trim", "typos", "alternatives", "review"] {
            for s in suggestions(&doc, mode) {
                assert!(doc.get(s.range.clone()).is_some(), "{mode}: {s:?}");
            }
        }
    }

    #[test]
    fn offline_trim_whole_piece_never_empties_the_piece() {
        let doc = "Really. Just quite.\n";
        for percent in TRIM_LEVELS {
            let after = applied(doc, &trim(doc, percent, None));
            assert!(count_words(&after) > 0, "{percent}%: {after:?}");
        }
        // At 10% (1 word of 14) no stage can be taken in part, so the cheapest cut goes:
        // the throwaway sentence, whole.
        let doc = "I think it is, in my view, kind of fine. The rest is filler anyway.\n";
        assert_eq!(
            quotes(doc, &suggestions(doc, "trim")),
            [" The rest is filler anyway."]
        );
        // Levels build on each other: having taken that sentence at 10%, half has no stage
        // it can take enough of, so it holds there too.
        assert_eq!(trim(doc, 50, None), suggestions(doc, "trim"));
        // Without a throwaway sentence, padding goes first, the new first word capitalized.
        let doc =
            "I think it is, in my view, kind of fine. The rest stands on its own two feet today.\n";
        let list = suggestions(doc, "trim");
        let after = applied(doc, &list);
        assert_eq!(
            after,
            "It is fine. The rest stands on its own two feet today.\n"
        );
        assert!(
            list.iter()
                .all(|s| s.replacement.is_empty() || s.replacement == "It")
        );
    }

    #[test]
    fn lab_marking_passes_cover_filler_long_convoluted_weak_and_tone() {
        let doc = "There is really basically a kind of slow sentence here. We must utilize synergy to build a sentence that keeps adding clause after clause, and even more extra words, until the reader finally loses the thread before the end of the thought. In terms of clarity, this sentence, although short, uses commas, clauses, and extras.";

        let fillers = suggestions(doc, "filler");
        assert!(fillers.iter().any(|s| &doc[s.range.clone()] == "really"));
        assert!(fillers.iter().any(|s| &doc[s.range.clone()] == "kind of"));

        let longs = suggestions(doc, "long");
        assert_eq!(longs.len(), 1);
        assert!(doc[longs[0].range.clone()].contains("loses the thread"));

        let conv = suggestions(doc, "convoluted");
        assert!(!conv.is_empty());

        let weak = suggestions(doc, "weak");
        assert!(!weak.is_empty());
        assert!(doc[weak[0].range.clone()].starts_with("There is"));

        let tone = suggestions(doc, "tone");
        let tone_words: Vec<&str> = tone.iter().map(|s| &doc[s.range.clone()]).collect();
        assert_eq!(tone_words, vec!["utilize", "synergy"]);
    }
}
