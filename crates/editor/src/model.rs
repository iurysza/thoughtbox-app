//! The document as data (the original's `types/doc.ts` and `doc/model.ts`).
//!
//! A document is a list of blocks, one per line. A block holds runs of text with their
//! marks. Offsets into a block are UTF-8 byte offsets into the block's text.

use crate::json::Json;

/// One run of text and its marks. `vid` is the word-scope inline alternative group it belongs to
/// (or legacy single-level inline group), and `sentence_vid` is an enclosing sentence-scope group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub vid: Option<String>,
    pub sentence_vid: Option<String>,
    pub ghost: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
    pub href: Option<String>,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Run {
        Run {
            text: text.into(),
            ..Run::default()
        }
    }
    /// This run's marks on other text.
    pub fn with_text(&self, text: impl Into<String>) -> Run {
        Run {
            text: text.into(),
            ..self.clone()
        }
    }
    pub fn has_vid(&self, vid: &str) -> bool {
        self.vid.as_deref() == Some(vid) || self.sentence_vid.as_deref() == Some(vid)
    }
    pub fn any_vid(&self) -> bool {
        self.vid.is_some() || self.sentence_vid.is_some()
    }
    pub fn same_marks(&self, other: &Run) -> bool {
        self.vid == other.vid
            && self.sentence_vid == other.sentence_vid
            && self.href == other.href
            && self.ghost == other.ghost
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.code == other.code
    }
    pub fn is_marked(&self) -> bool {
        self.vid.is_some()
            || self.sentence_vid.is_some()
            || self.href.is_some()
            || self.ghost
            || self.bold
            || self.italic
            || self.underline
            || self.code
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    P,
    H(u8),
    Code,
    Quote,
    Ul,
    Ol,
    Task(bool),
    TableHeader,
    TableRow,
    Blank,
}

impl BlockKind {
    pub fn is_rich(self) -> bool {
        matches!(
            self,
            BlockKind::Code | BlockKind::Quote | BlockKind::Ul | BlockKind::Ol | BlockKind::Task(_)
        )
    }
    pub fn is_table(self) -> bool {
        matches!(self, BlockKind::TableHeader | BlockKind::TableRow)
    }
}

/// One line of the document. `vid` is set on a paragraph group.
/// For `BlockKind::TableHeader`, `table_aligns` holds one `TableAlign` per column; for all other
/// blocks it is empty. Cells inside table blocks are separated by plain `'\t'` runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub vid: Option<String>,
    pub runs: Vec<Run>,
    pub table_aligns: Vec<TableAlign>,
}

impl Block {
    pub fn blank() -> Block {
        Block {
            kind: BlockKind::Blank,
            vid: None,
            runs: Vec::new(),
            table_aligns: Vec::new(),
        }
    }
    pub fn new(kind: BlockKind, runs: Vec<Run>) -> Block {
        Block {
            kind,
            vid: None,
            runs,
            table_aligns: Vec::new(),
        }
    }
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.len()).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Word,
    Phrase,
    Sentence,
    Paragraph,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::Word => "word",
            Scope::Phrase => "phrase",
            Scope::Sentence => "sentence",
            Scope::Paragraph => "paragraph",
        }
    }
    pub fn from_name(name: &str) -> Option<Scope> {
        match name {
            "word" => Some(Scope::Word),
            "phrase" => Some(Scope::Phrase),
            "sentence" => Some(Scope::Sentence),
            "paragraph" => Some(Scope::Paragraph),
            _ => None,
        }
    }
    /// True for sub-sentence inline groups (`Word` and `Phrase`) stored in `Run.vid`.
    pub fn is_sub_sentence(self) -> bool {
        matches!(self, Scope::Word | Scope::Phrase)
    }
}

/// The versions of one word, sentence or paragraph, and which of them shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantGroup {
    pub scope: Scope,
    pub variants: Vec<String>,
    pub active: usize,
    /// The variants the AI wrote.
    pub ai: Vec<String>,
    /// Saved inner runs for inactive Sentence/Paragraph variants that contain nested groups,
    /// so switching away from a variant and back restores its inner alternatives losslessly.
    pub saved_runs: Vec<(usize, Vec<Run>)>,
}

impl VariantGroup {
    pub fn new(scope: Scope, text: impl Into<String>) -> VariantGroup {
        VariantGroup {
            scope,
            variants: vec![text.into()],
            active: 0,
            ai: Vec::new(),
            saved_runs: Vec::new(),
        }
    }

    pub fn save_runs(&mut self, index: usize, runs: Vec<Run>) {
        if index >= self.variants.len() {
            return;
        }
        if let Some(slot) = self.saved_runs.iter_mut().find(|(i, _)| *i == index) {
            slot.1 = runs;
        } else {
            self.saved_runs.push((index, runs));
        }
    }

    pub fn saved_runs_for(&self, index: usize, expected_text: &str) -> Option<&[Run]> {
        let (_, runs) = self.saved_runs.iter().find(|(i, _)| *i == index)?;
        let combined: String = runs.iter().map(|r| r.text.as_str()).collect();
        (combined == expected_text).then_some(runs.as_slice())
    }

    pub fn clear_saved_runs(&mut self, index: usize) {
        self.saved_runs.retain(|(i, _)| *i != index);
    }

    fn forget_ai(&mut self, text: &str) {
        if self.variants.iter().any(|v| v == text) {
            return;
        }
        self.ai.retain(|v| v != text);
    }

    /// Adds a version, trimmed. Returns its index, or None when it is empty or already there.
    pub fn add(&mut self, text: &str, ai: bool) -> Option<usize> {
        let value = crate::chars::trim(text);
        if value.is_empty() || self.variants.iter().any(|v| v == value) {
            return None;
        }
        self.variants.push(value.to_string());
        if ai {
            self.ai.push(value.to_string());
        }
        Some(self.variants.len() - 1)
    }

    pub fn remove(&mut self, index: usize) -> Option<String> {
        if index >= self.variants.len() {
            return None;
        }
        let removed = self.variants.remove(index);
        self.saved_runs.retain(|(i, _)| *i != index);
        for (i, _) in &mut self.saved_runs {
            if *i > index {
                *i -= 1;
            }
        }
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.variants.len().saturating_sub(1));
        self.forget_ai(&removed);
        Some(removed)
    }

    pub fn set_text(&mut self, index: usize, text: &str) {
        let Some(previous) = self.variants.get(index).cloned() else {
            return;
        };
        if previous == text {
            return;
        }
        self.variants[index] = text.to_string();
        self.clear_saved_runs(index);
        self.forget_ai(&previous);
    }

    pub fn set_active(&mut self, index: usize) -> bool {
        if index >= self.variants.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    pub fn is_ai(&self, index: usize) -> bool {
        self.variants
            .get(index)
            .is_some_and(|v| self.ai.contains(v))
    }

    pub fn shown(&self) -> &str {
        &self.variants[self.active]
    }

    pub fn tidy(&self) -> VariantGroup {
        let ai = self
            .ai
            .iter()
            .filter(|v| self.variants.contains(v))
            .cloned()
            .collect();
        let saved_runs = self
            .saved_runs
            .iter()
            .filter(|(idx, runs)| {
                *idx != self.active
                    && *idx < self.variants.len()
                    && runs.iter().any(Run::any_vid)
                    && runs.iter().map(|r| r.text.as_str()).collect::<String>()
                        == self.variants[*idx]
            })
            .cloned()
            .collect();
        VariantGroup {
            scope: self.scope,
            variants: self.variants.clone(),
            active: self.active,
            ai,
            saved_runs,
        }
    }

    pub fn to_json(&self) -> Json {
        let mut pairs = vec![
            ("scope".to_string(), Json::String(self.scope.name().into())),
            (
                "variants".to_string(),
                Json::Array(
                    self.variants
                        .iter()
                        .map(|v| Json::String(v.clone()))
                        .collect(),
                ),
            ),
            ("active".to_string(), Json::Number(self.active as f64)),
        ];
        let tidy = self.tidy();
        if !tidy.ai.is_empty() {
            pairs.push((
                "ai".to_string(),
                Json::Array(tidy.ai.into_iter().map(Json::String).collect()),
            ));
        }
        Json::Object(pairs)
    }

    /// Reads a group from a file, or None when anything about it is off.
    pub fn from_json(value: &Json) -> Option<VariantGroup> {
        if !value.is_object() {
            return None;
        }
        let strings = |v: &Json| -> Option<Vec<String>> {
            v.as_array()?
                .iter()
                .map(|s| s.as_str().map(str::to_string))
                .collect()
        };
        let scope = Scope::from_name(value.get("scope")?.as_str()?)?;
        let variants = strings(value.get("variants")?)?;
        let ai = match value.get("ai") {
            None => Vec::new(),
            Some(v) => strings(v)?,
        };
        let active = value.get("active")?.as_f64()?;
        if variants.is_empty()
            || active < 0.0
            || active.fract() != 0.0
            || active as usize >= variants.len()
        {
            return None;
        }
        Some(VariantGroup {
            scope,
            variants,
            active: active as usize,
            ai,
            saved_runs: Vec::new(),
        })
    }
}

/// Groups by id, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Groups(pub Vec<(String, VariantGroup)>);

impl Groups {
    pub fn get(&self, id: &str) -> Option<&VariantGroup> {
        self.0.iter().find(|(k, _)| k == id).map(|(_, g)| g)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut VariantGroup> {
        self.0.iter_mut().find(|(k, _)| k == id).map(|(_, g)| g)
    }
    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
    pub fn insert(&mut self, id: impl Into<String>, group: VariantGroup) {
        let id = id.into();
        match self.get_mut(&id) {
            Some(slot) => *slot = group,
            None => self.0.push((id, group)),
        }
    }
    pub fn remove(&mut self, id: &str) -> Option<VariantGroup> {
        let at = self.0.iter().position(|(k, _)| k == id)?;
        Some(self.0.remove(at).1)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &VariantGroup)> {
        self.0.iter().map(|(k, g)| (k.as_str(), g))
    }
    /// Whether `id` is a group with more than one version.
    pub fn multi(&self, id: Option<&str>) -> bool {
        id.and_then(|id| self.get(id))
            .is_some_and(|g| g.variants.len() > 1)
    }
}

/// Whether `value` can be a group id: a few lower-case letters and digits.
pub fn is_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        && !matches!(
            value,
            "constructor"
                | "tostring"
                | "valueof"
                | "hasownproperty"
                | "isprototypeof"
                | "propertyisenumerable"
                | "tolocalestring"
        )
        && !matches!(value, "__proto__")
}

/// A new seven-character base-36 id from a source of random numbers in 0..1.
pub fn new_id(random: &mut dyn FnMut() -> f64) -> String {
    (0..7)
        .map(|_| {
            std::char::from_digit(((random() * 36.0).floor() as u32).min(35), 36).unwrap_or('0')
        })
        .collect()
}

/// A small, seedable random source (xorshift), so ids are reproducible in tests.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }
    pub fn from_time() -> Rng {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9);
        Rng::new(nanos ^ 0x2545_f491_4f6c_dd1d)
    }
    pub fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}
