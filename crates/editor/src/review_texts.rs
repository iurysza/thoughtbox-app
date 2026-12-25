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
}
