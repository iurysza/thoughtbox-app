//! Scope-bound AI Alternatives request builder, response sanity guards, offline multi-scope
//! fallback, and immutable generation token validation.
//!
//! Every AI Alternatives call is bound to an [`AltGenerationToken`] extracted directly from
//! the active alternative group's `(vid, scope, block, range_in_block, target_text)` — never
//! from the editor's raw caret/selection. That guarantees a `Sentence`, `Phrase`, or `Paragraph`
//! request always receives the exact target span and scope-specific prompt, and stale
//! responses from a previous tab or edited target can never land in the wrong group.

use std::collections::HashSet;
use std::ops::Range;

use crate::ai_client::{ALTERNATIVES_SYSTEM, Asked, Message};
use crate::studio::{self, Scope, Suggestion};

/// Immutable binding for one in-flight Alternatives generation request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AltGenerationToken {
    pub request_id: u64,
    pub vid: String,
    pub scope: editor::Scope,
    pub block: usize,
    pub range_in_block: Range<usize>,
    pub paragraph_text: String,
    pub target_text: String,
    pub existing_variants: Vec<String>,
}

impl AltGenerationToken {
    /// Extracts an immutable generation request token directly from the live alternative group
    /// `vid` inside `doc`, completely independent of the editor's raw selection/caret.
    pub fn extract(doc: &editor::Editor, vid: &str, request_id: u64) -> Option<Self> {
        let group = doc.groups().get(vid)?;
        let place = doc.group_place(vid)?;
        let lines = doc.lines();
        let line = lines.get(place.block)?;
        let paragraph_text = doc.text().get(line.range.clone())?.to_string();
        let range_in_block = place.start..place.end;
        let target_text = paragraph_text.get(range_in_block.clone())?.to_string();
        if target_text.trim().is_empty() {
            return None;
        }
        Some(Self {
            request_id,
            vid: vid.to_string(),
            scope: group.scope,
            block: place.block,
            range_in_block,
            paragraph_text,
            target_text,
            existing_variants: group.variants.clone(),
        })
    }

    /// True only while the group `self.vid` still exists at the exact same scope, location,
    /// and shown text as when the request started.
    pub fn still_matches(&self, doc: &editor::Editor) -> bool {
        let Some(group) = doc.groups().get(&self.vid) else {
            return false;
        };
        if group.scope != self.scope || group.shown() != self.target_text {
            return false;
        }
        let Some(place) = doc.group_place(&self.vid) else {
            return false;
        };
        place.block == self.block
            && place.start == self.range_in_block.start
            && place.end == self.range_in_block.end
    }
}

/// Converts an editor alternative scope into the corresponding AI/Studio scope.
pub fn studio_scope(scope: editor::Scope) -> Scope {
    match scope {
        editor::Scope::Word => Scope::Word,
        editor::Scope::Phrase => Scope::Phrase,
        editor::Scope::Sentence => Scope::Sentence,
        editor::Scope::Paragraph => Scope::Paragraph,
    }
}

/// Builds the scope-specific LLM prompt for `paragraph[range]` at `scope` (cloud default),
/// instructing the model to rewrite the exact marked span at the right granularity and skip `existing`.
#[cfg(test)]
pub fn build_alternatives_request(
    paragraph: &str,
    range: Range<usize>,
    scope: Scope,
    existing: &[&str],
) -> Asked {
    build_alternatives_request_for_route(paragraph, range, scope, existing, false)
}

/// Builds the scope-specific LLM prompt for either cloud or local endpoints.
/// Local endpoints disable reasoning (`"none"`) and omit thinking-token inflation.
pub fn build_alternatives_request_for_route(
    paragraph: &str,
    range: Range<usize>,
    scope: Scope,
    existing: &[&str],
    is_local: bool,
) -> Asked {
    let defuse = |text: &str| text.replace("[[", "[ [").replace("]]", "] ]");
    let count = scope.count();
    let target = &paragraph[range.clone()];
    let marked = format!(
        "{}[[{}]]{}",
        defuse(&paragraph[..range.start]),
        defuse(target),
        defuse(&paragraph[range.end..])
    );
    let others: Vec<String> = existing
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(|v| format!("- {v}"))
        .collect();
    let already = if others.is_empty() {
        String::new()
    } else {
        format!(
            "\nThe writer already has these, so do not repeat them:\n{}",
            others.join("\n")
        )
    };
    let lines: Vec<String> = match scope {
        Scope::Word => vec![
            "A paragraph from a draft. The writer wants alternatives for the single word marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} alternatives for the marked part."),
            "- Each must drop into its place with no other change to the sentence: same part of speech, same tense and number.".into(),
            "- Keep the meaning the sentence needs, and the register of the writing around it. Prefer plain, natural words to showy ones.".into(),
            "- Make them clearly different from one another. A short phrase is fine where a single word will not do.".into(),
            "- Use lower case unless the marked part is capitalized.".into(),
            already,
        ],
        Scope::Phrase => vec![
            "A paragraph from a draft. The writer wants alternative ways to phrase the string of words marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} alternative phrasings for the marked phrase."),
            "- Rewrite the entire marked phrase so each version drops seamlessly into the surrounding sentence without duplicating adjacent words.".into(),
            "- Never reply with a synonym for only one word inside the brackets.".into(),
            "- Keep the meaning, tense, voice, and register of the sentence.".into(),
            "- Match the capitalization of the marked phrase and omit terminal sentence punctuation.".into(),
            already,
        ],
        Scope::Sentence => vec![
            "A paragraph from a draft. The writer wants other ways to write the entire sentence marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} other versions of the marked sentence."),
            "- Rewrite the complete marked sentence; never reply with a single word or a short fragment.".into(),
            "- Keep its meaning, its role between the sentences around it, its end punctuation, and the voice of the writing.".into(),
            "- Keep roughly its length. If it is a title or heading, write a title, not a full sentence.".into(),
            "- Make the versions clearly different from one another.".into(),
            already,
        ],
        Scope::Paragraph => vec![
            "A paragraph from a draft. The writer wants other versions of the whole paragraph, which is marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} other versions of the paragraph."),
            "- Rewrite the entire paragraph; never reply with a single word or a short fragment.".into(),
            "- Make the same points in the voice of the original.".into(),
            "- Keep to about the same length, or shorter.".into(),
            "- Write each version on a single line, with no line breaks inside it.".into(),
            "- Make the versions clearly different from one another.".into(),
            already,
        ],
    };
    let floor = match scope {
        Scope::Word => 120,
        Scope::Phrase => 240,
        Scope::Sentence => 400,
        Scope::Paragraph => 1500,
    };
    let target_len = target.encode_utf16().count() as f64;
    let needed = ((target_len / 4.0 * count as f64 * 1.4) / 10.0).ceil() as u32 * 10 + 80;
    let max_tokens = if is_local {
        floor.max(needed).min(2048)
    } else {
        let thinking = 1000 + 4 * studio::count_words(paragraph) as u32;
        floor.max(needed) + thinking
    };
    Asked {
        messages: vec![
            Message::system(ALTERNATIVES_SYSTEM),
            Message::user(lines.join("\n").trim_end()),
        ],
        max_tokens: Some(max_tokens),
        effort: Some(if is_local { "none" } else { "low" }.into()),
        schema: None,
        temperature: None,
    }
}

/// Filters raw model/offline lines against `target`, `existing`, and scope-specific sanity
/// guards so single-word synonyms can never land inside a `Sentence`, `Paragraph`, or long
/// `Phrase` group.
pub fn filter_alternatives_for_scope(
    lines: &[&str],
    target: &str,
    existing: &[&str],
    scope: Scope,
) -> Vec<String> {
    let target_words = studio::count_words(target);
    let mut seen: HashSet<String> = existing.iter().map(|v| v.trim().to_lowercase()).collect();
    seen.insert(target.trim().to_lowercase());
    let mut out = Vec::new();
    let max_count = scope.count();
    for line in lines {
        if out.len() >= max_count {
            break;
        }
        let text = studio::clean_suggestion(line, scope);
        if !candidate_fits_scope(&text, target_words, scope) {
            continue;
        }
        if seen.insert(text.to_lowercase()) {
            out.push(text);
        }
    }
    out
}

fn candidate_fits_scope(candidate: &str, target_words: usize, scope: Scope) -> bool {
    if candidate.is_empty() || candidate.contains('\n') {
        return false;
    }
    let cand_words = studio::count_words(candidate);
    if cand_words == 0 {
        return false;
    }
    match scope {
        Scope::Word => cand_words <= 12,
        Scope::Phrase => {
            if target_words >= 5 && cand_words <= 1 {
                return false;
            }
            cand_words <= (target_words * 3).max(16)
        }
        Scope::Sentence => {
            if target_words >= 4 && cand_words <= 2 {
                return false;
            }
            if target_words >= 3 && cand_words <= 1 {
                return false;
            }
            true
        }
        Scope::Paragraph => {
            if target_words >= 6 && cand_words <= 3 {
                return false;
            }
            if target_words >= 3 && cand_words <= 1 {
                return false;
            }
            true
        }
    }
}

const EXTRA_SYNONYMS: &[(&str, [&str; 5])] = &[
    (
        "typed",
        ["wrote", "entered", "drafted", "keyed in", "recorded"],
    ),
    ("keep", ["retain", "save", "hold", "store", "preserve"]),
    (
        "keeps",
        ["retains", "stores", "guards", "saves", "holds on to"],
    ),
    (
        "writing",
        ["drafting", "authoring", "composing", "prose", "text"],
    ),
    (
        "tools",
        ["apps", "editors", "programs", "utilities", "instruments"],
    ),
    (
        "last",
        ["latest", "final", "most recent", "newest", "closing"],
    ),
    ("thing", ["line", "version", "entry", "snippet", "passage"]),
    ("word", ["term", "phrase", "choice", "expression", "label"]),
    (
        "words",
        ["terms", "phrases", "lines", "choices", "passages"],
    ),
    (
        "sentence",
        ["line", "clause", "statement", "remark", "thought"],
    ),
    (
        "sentences",
        ["lines", "clauses", "statements", "passages", "remarks"],
    ),
    (
        "workbench",
        ["easel", "sketchpad", "desk", "bench", "atelier"],
    ),
    ("try", ["test", "explore", "sample", "weigh", "compare"]),
    ("read", ["review", "scan", "check", "weigh", "inspect"]),
    ("way", ["manner", "approach", "form", "angle", "path"]),
    ("ways", ["forms", "angles", "versions", "options", "takes"]),
    ("whole", ["entire", "full", "complete", "intact", "total"]),
    (
        "few",
        ["several", "handful of", "couple of", "set of", "trio of"],
    ),
    (
        "others",
        [
            "earlier ones",
            "previous takes",
            "alternatives",
            "other drafts",
            "rest",
        ],
    ),
    ("place", ["spot", "context", "line", "position", "view"]),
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
    (
        "morning",
        ["early", "daybreak", "sunrise", "first-light", "dawn"],
    ),
    (
        "sunlight",
        ["daylight", "sunshine", "warmth", "radiance", "glow"],
    ),
];

fn lookup_synonyms(word: &str) -> Option<&'static [&'static str; 5]> {
    let lower = word.to_lowercase();
    EXTRA_SYNONYMS
        .iter()
        .find(|(w, _)| *w == lower)
        .map(|(_, alts)| alts)
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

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

fn swap_known_words(text: &str, pick: usize) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_alphanumeric() {
            let mut end = start + c.len_utf8();
            while let Some(&(i, d)) = chars.peek() {
                if !d.is_alphanumeric() {
                    break;
                }
                end = i + d.len_utf8();
                chars.next();
            }
            let word = &text[start..end];
            if let Some(alts) = lookup_synonyms(word) {
                out.push_str(&match_case(word, alts[pick % alts.len()]));
            } else {
                out.push_str(word);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Deterministic offline alternatives strictly honoring the requested `scope`.
/// Never falls back to single-word synonyms for `Phrase`, `Sentence`, or `Paragraph`.
pub fn offline_alternatives_for_scope(
    paragraph: &str,
    range: Range<usize>,
    scope: Scope,
    existing: &[&str],
) -> Vec<Suggestion> {
    let Some(target) = paragraph.get(range.clone()) else {
        return Vec::new();
    };
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let raw: Vec<String> = match scope {
        Scope::Word => lookup_synonyms(trimmed).map_or_else(Vec::new, |alts| {
            alts.iter().map(|a| match_case(trimmed, a)).collect()
        }),
        Scope::Phrase => {
            let mut candidates = Vec::new();
            for pick in 0..4 {
                let swapped = swap_known_words(trimmed, pick);
                if swapped != trimmed {
                    candidates.push(swapped);
                }
            }
            candidates
        }
        Scope::Sentence | Scope::Paragraph => {
            let mut candidates = Vec::new();
            // Include filler-shortened version from studio when it changes the text.
            let studio_lines = studio::offline_shorten_passage(trimmed);
            if studio_lines != trimmed {
                candidates.push(studio_lines.clone());
            }
            for pick in 0..3 {
                let swapped = swap_known_words(trimmed, pick);
                if swapped != trimmed {
                    candidates.push(swapped);
                }
                if studio_lines != trimmed {
                    let swapped_short = swap_known_words(&studio_lines, pick);
                    if swapped_short != trimmed {
                        candidates.push(swapped_short);
                    }
                }
            }
            candidates
        }
    };
    let line_refs: Vec<&str> = raw.iter().map(String::as_str).collect();
    let reason = match scope {
        Scope::Word => format!("AI alternative for \u{201C}{trimmed}\u{201D}."),
        Scope::Phrase => format!("AI alternative for phrase \u{201C}{trimmed}\u{201D}."),
        Scope::Sentence => "AI alternative for the sentence.".to_string(),
        Scope::Paragraph => "AI alternative for the paragraph.".to_string(),
    };
    filter_alternatives_for_scope(&line_refs, trimmed, existing, scope)
        .into_iter()
        .map(|replacement| Suggestion {
            range: range.clone(),
            replacement,
            reason: reason.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_sanity_guard_rejects_single_word_synonyms() {
        let sentence = "Most writing tools keep the last thing you typed.";
        let bad_word_synonyms = ["wrote", "entered", "put down", "drafted", "keyed in"];
        let filtered = filter_alternatives_for_scope(
            &bad_word_synonyms,
            sentence,
            &[sentence],
            Scope::Sentence,
        );
        assert!(
            filtered.is_empty(),
            "single/two-word synonyms must NEVER pass for a 9-word sentence, got {filtered:?}"
        );

        let good_sentences = [
            "Most editors only remember your final edit.",
            "Ordinary writing apps save just your latest line.",
            "Most apps discard every draft except the last one.",
        ];
        let accepted =
            filter_alternatives_for_scope(&good_sentences, sentence, &[sentence], Scope::Sentence);
        assert_eq!(accepted.len(), 3);
    }

    #[test]
    fn paragraph_and_long_phrase_guards_reject_single_word_leaks() {
        let para = "Most writing tools keep the last thing you typed. This one keeps the others too, so you can try a word, a sentence or a whole paragraph.";
        assert!(
            filter_alternatives_for_scope(
                &["wrote", "entered", "put down"],
                para,
                &[para],
                Scope::Paragraph
            )
            .is_empty()
        );
        let long_phrase = "the last thing you typed";
        assert!(
            filter_alternatives_for_scope(
                &["wrote", "entered", "your most recent entry"],
                long_phrase,
                &[long_phrase],
                Scope::Phrase
            ) == vec!["your most recent entry"]
        );
    }

    #[test]
    fn prompts_carry_exact_scope_target_and_constraints() {
        let para =
            "Most writing tools keep the last thing you typed. This one keeps the others too.";
        let sent_req = build_alternatives_request(para, 0..49, Scope::Sentence, &[]);
        let sent_prompt = &sent_req.messages[1].content;
        assert!(sent_prompt.contains("[[Most writing tools keep the last thing you typed.]]"));
        assert!(sent_prompt.contains("Give 3 other versions of the marked sentence."));
        assert!(sent_prompt.contains("never reply with a single word"));

        let phrase_req = build_alternatives_request(para, 24..48, Scope::Phrase, &[]);
        let phrase_prompt = &phrase_req.messages[1].content;
        assert!(phrase_prompt.contains("[[the last thing you typed]]"));
        assert!(phrase_prompt.contains("alternative phrasings for the marked phrase"));
        assert!(phrase_prompt.contains("Never reply with a synonym for only one word"));

        let word_req = build_alternatives_request(para, 43..48, Scope::Word, &[]);
        let word_prompt = &word_req.messages[1].content;
        assert!(word_prompt.contains("[[typed]]"));
        assert!(word_prompt.contains("Give 5 alternatives for the marked part."));

        let para_req = build_alternatives_request(para, 0..para.len(), Scope::Paragraph, &[]);
        let para_prompt = &para_req.messages[1].content;
        assert!(para_prompt.contains(&format!("[[{para}]]")));
        assert!(para_prompt.contains("Give 3 other versions of the paragraph."));
    }

    #[test]
    fn local_alternatives_request_disables_reasoning_and_drops_thinking_inflation() {
        let para =
            "Most writing tools keep the last thing you typed. This one keeps the others too.";
        for (range, scope) in [
            (43..48, Scope::Word),
            (24..48, Scope::Phrase),
            (0..49, Scope::Sentence),
            (0..para.len(), Scope::Paragraph),
        ] {
            let cloud =
                build_alternatives_request_for_route(para, range.clone(), scope, &[], false);
            let local = build_alternatives_request_for_route(para, range, scope, &[], true);
            assert_eq!(local.effort.as_deref(), Some("none"));
            assert_eq!(cloud.effort.as_deref(), Some("low"));
            assert!(local.max_tokens.unwrap() < cloud.max_tokens.unwrap());
            assert!(local.max_tokens.unwrap() <= 2048);
        }
    }

    #[test]
    fn offline_generator_returns_scope_appropriate_rewrites_for_all_four_scopes() {
        let para =
            "Most writing tools keep the last thing you typed. This one keeps the others too.";

        let word = offline_alternatives_for_scope(para, 43..48, Scope::Word, &[]);
        assert_eq!(word.len(), 5);
        assert!(word.iter().any(|s| s.replacement == "wrote"));

        let phrase = offline_alternatives_for_scope(para, 24..48, Scope::Phrase, &[]);
        assert!(!phrase.is_empty());
        assert!(
            phrase
                .iter()
                .all(|s| studio::count_words(&s.replacement) >= 3),
            "phrase rewrites must be multi-word phrases, got {phrase:?}"
        );

        let sent = offline_alternatives_for_scope(para, 0..49, Scope::Sentence, &[]);
        assert_eq!(sent.len(), 3);
        assert!(
            sent.iter()
                .all(|s| studio::count_words(&s.replacement) >= 6 && s.replacement.ends_with('.')),
            "sentence rewrites must be full sentences, got {sent:?}"
        );

        let whole = offline_alternatives_for_scope(para, 0..para.len(), Scope::Paragraph, &[]);
        assert_eq!(whole.len(), 3);
        assert!(
            whole
                .iter()
                .all(|s| studio::count_words(&s.replacement) >= 10),
            "paragraph rewrites must be full paragraphs, got {whole:?}"
        );
    }

    #[test]
    fn generation_token_extracts_active_group_not_collapsed_caret_and_detects_drift() {
        let mut doc = editor::Editor::new(
            "Most writing tools keep the last thing you typed. This one keeps the others too."
                .to_string(),
        );
        // Caret sits collapsed at end of "typed." (offset 49) — exact bug repro!
        doc.select(49..49);
        let sent_vid = doc
            .create_group_with_scope(editor::Scope::Sentence)
            .expect("sentence group");

        let token = AltGenerationToken::extract(&doc, &sent_vid, 7).expect("token");
        assert_eq!(token.scope, editor::Scope::Sentence);
        assert_eq!(
            token.target_text,
            "Most writing tools keep the last thing you typed."
        );
        assert_eq!(token.range_in_block, 0..49);
        assert!(token.still_matches(&doc));

        // Mutating the active variant invalidates the in-flight token.
        doc.edit_variant(&sent_vid, 0, "Most editors keep only your latest edit.");
        assert!(!token.still_matches(&doc));
    }
}
