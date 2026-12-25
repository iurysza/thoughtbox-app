//! Block texts as review anchors read them, encoded to UTF-16 only for the blocks an anchor
//! actually needs. Most edits touch one block, so most of a document is never encoded.

use std::cell::OnceCell;
use std::ops::Index;

pub(crate) type Units = Vec<u16>;

/// Where `quote` starts in block `block`, in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QuoteStart {
    pub block: usize,
    pub start: usize,
}

pub(crate) struct Texts<'a> {
    strs: Vec<&'a str>,
    units: Vec<OnceCell<Units>>,
}

impl<'a> Texts<'a> {
    pub fn new(strs: Vec<&'a str>) -> Texts<'a> {
        let units = strs.iter().map(|_| OnceCell::new()).collect();
        Texts { strs, units }
    }

    pub fn len(&self) -> usize {
        self.strs.len()
    }

    pub fn str(&self, block: usize) -> &'a str {
        self.strs[block]
    }

    pub fn strs(&self) -> &[&'a str] {
        &self.strs
    }

    pub fn get(&self, block: usize) -> Option<&Units> {
        (block < self.len()).then(|| &self[block])
    }

    /// Every place `quote` appears in blocks `from..to`, overlapping matches included.
    pub fn find(&self, quote: &str, from: usize, to: usize) -> Vec<QuoteStart> {
        let mut hits = Vec::new();
        let Some(step) = quote.chars().next().map(char::len_utf8) else {
            return hits;
        };
        for (block, text) in self.strs.iter().enumerate().take(to).skip(from) {
            let (mut search, mut counted, mut start) = (0, 0, 0);
            while let Some(found) = text[search..].find(quote) {
                let at = search + found;
                start += text[counted..at].encode_utf16().count();
                counted = at;
                hits.push(QuoteStart { block, start });
                search = at + step;
            }
        }
        hits
    }
}

impl Index<usize> for Texts<'_> {
    type Output = Units;

    fn index(&self, block: usize) -> &Units {
        self.units[block].get_or_init(|| self.strs[block].encode_utf16().collect())
    }
}

/// Converts a UTF-16 code-unit offset inside `text` to its exact UTF-8 byte offset,
/// returning `None` if out of bounds or landing inside a surrogate pair.
pub(crate) fn utf16_to_byte(text: &str, target_u16: usize) -> Option<usize> {
    // Each character's units are counted at its first byte, so whole chunks can be skipped.
    let units = |b: &u8| usize::from(b & 0xC0 != 0x80) + usize::from(*b >= 0xF0);
    let bytes = text.as_bytes();
    let (mut at, mut seen) = (0, 0);
    for chunk in bytes.chunks(128) {
        let next = seen + chunk.iter().map(units).sum::<usize>();
        if next >= target_u16 {
            break;
        }
        seen = next;
        at += chunk.len();
    }
    while at < bytes.len() && (seen < target_u16 || !text.is_char_boundary(at)) {
        seen += units(&bytes[at]);
        at += 1;
    }
    (seen == target_u16).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_matches_a_plain_utf16_scan() {
        let strs = vec!["aaaa", "", "é👍aé👍a", "no", "👍👍👍", "aa👍aa"];
        let texts = Texts::new(strs.clone());
        for quote in ["a", "aa", "é👍", "👍", "👍👍", "👍a", "missing"] {
            let want: Units = quote.encode_utf16().collect();
            let mut scanned = Vec::new();
            for (block, text) in strs.iter().enumerate() {
                let text: Units = text.encode_utf16().collect();
                for start in 0..(text.len() + 1).saturating_sub(want.len()) {
                    if text[start..start + want.len()] == *want {
                        scanned.push(QuoteStart { block, start });
                    }
                }
            }
            assert_eq!(texts.find(quote, 0, strs.len()), scanned, "{quote}");
        }
        assert!(texts.find("", 0, strs.len()).is_empty());
        assert_eq!(texts.find("aa", 1, 5), Vec::new());
    }

    #[test]
    fn utf16_offsets_match_a_walk_over_every_character() {
        fn walk(text: &str, target: usize) -> Option<usize> {
            let mut units = 0;
            for (at, ch) in text.char_indices() {
                if units == target {
                    return Some(at);
                }
                units += ch.len_utf16();
            }
            (units == target).then_some(text.len())
        }
        let chars = ['a', '\u{e9}', '\u{4e2d}', '\u{1f600}', '\u{301}', ' '];
        let mut seed = 7u64;
        for len in 0..400 {
            let text: String = (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    chars[(seed >> 33) as usize % chars.len()]
                })
                .collect();
            for target in 0..text.encode_utf16().count() + 3 {
                assert_eq!(
                    super::utf16_to_byte(&text, target),
                    walk(&text, target),
                    "{text:?} {target}"
                );
            }
        }
    }
}
