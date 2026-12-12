//! Character classes the original reads with Unicode regular expressions, without a
//! Unicode database: close approximations built on `char`'s own properties.

/// JavaScript's `\s`.
pub fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// Combining marks (`\p{M}`), for the common blocks.
pub fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED
        | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963 | 0x0981..=0x0983 | 0x09BC..=0x09D7
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C..=0x200D
        | 0x20D0..=0x20FF | 0x302A..=0x302F | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF
        | 0xE0100..=0xE01EF)
}

/// `\p{L}` or `\p{N}`.
pub fn is_letter_or_number(c: char) -> bool {
    c.is_alphanumeric() && !is_mark(c)
}

/// `[\p{L}\p{N}\p{M}]`.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

/// `\p{L}`.
pub fn is_letter(c: char) -> bool {
    c.is_alphabetic() && !is_mark(c)
}

/// `[\p{P}\p{S}]`: anything printable that is neither a letter, a number, a mark nor a space.
pub fn is_punctuation(c: char) -> bool {
    !c.is_alphanumeric() && !is_space(c) && !c.is_control() && !is_mark(c)
}

/// The Vim word class `[\p{L}\p{N}_]`.
pub fn is_vim_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn extends(c: char) -> bool {
    is_mark(c) || matches!(c as u32, 0x200D | 0xFE0F | 0xE0020..=0xE007F)
}

fn regional(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

/// Byte offsets where user-perceived characters start: a base character with its combining
/// marks, variation selectors, skin tones and zero-width-joined emoji, flags as pairs, and
/// CR LF as one.
pub fn grapheme_starts(text: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        starts.push(chars[i].0);
        let first = chars[i].1;
        i += 1;
        if first == '\r' && i < chars.len() && chars[i].1 == '\n' {
            i += 1;
            continue;
        }
        if regional(first) && i < chars.len() && regional(chars[i].1) {
            i += 1;
        }
        while i < chars.len() {
            let c = chars[i].1;
            if extends(c) {
                let joiner = c == '\u{200D}';
                i += 1;
                if joiner && i < chars.len() && !is_space(chars[i].1) {
                    i += 1;
                }
            } else {
                break;
            }
        }
    }
    starts
}

/// One grapheme: its byte span and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grapheme<'a> {
    pub start: usize,
    pub end: usize,
    pub text: &'a str,
}

pub fn graphemes(text: &str) -> Vec<Grapheme<'_>> {
    let starts = grapheme_starts(text);
    starts
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let e = starts.get(i + 1).copied().unwrap_or(text.len());
            Grapheme {
                start: s,
                end: e,
                text: &text[s..e],
            }
        })
        .collect()
}

/// The nearest char boundary at or before `at`.
pub fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// JavaScript's `trimStart` / `trimEnd` / `trim`.
pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}
pub fn trim(s: &str) -> &str {
    trim_end(trim_start(s))
}
pub fn has_non_space(s: &str) -> bool {
    s.chars().any(|c| !is_space(c))
}

/// Length in UTF-16 code units, which the original counts in a few places.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_keep_emoji_and_marks_whole() {
        let text = "e\u{301}👍🏽🇩🇪x\r\ny👨‍👩‍👧";
        let g: Vec<&str> = graphemes(text).iter().map(|g| g.text).collect();
        assert_eq!(g, vec!["e\u{301}", "👍🏽", "🇩🇪", "x", "\r\n", "y", "👨‍👩‍👧"]);
    }
}
