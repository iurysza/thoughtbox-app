//! Live Lab passes: the original's request (`labRequest` in `web/src/ai/prompts.ts`) and
//! checking the answer through Studio's guards (`parseLabResponse` in `web/src/ai/parse.ts`).
//!
//! `kind` is the pass id: typos, weak, long, convoluted, tone, filler or trim. Offline
//! routes and unusable answers are errors, so the window falls back to the offline model.

use std::ops::Range;

use serde_json::{Map, Value, json};

use crate::ai_client::{AiClient, Asked, Message};
use crate::studio::{self, LabFix, LabSentence, Suggestion};

/// Runs a live Lab pass. `Err` carries a reason to show the writer.
pub fn run(
    client: &AiClient,
    text: &str,
    kind: &str,
    percent: u32,
    selection: Option<Range<usize>>,
) -> Result<Vec<Suggestion>, String> {
    if !client.is_live() {
        return Err("AI is not set up.".into());
    }
    let asked =
        request(text, kind, selection.clone()).ok_or_else(|| format!("Unknown pass {kind}."))?;
    let answer = client.complete(&asked).map_err(|e| e.reason())?;
    parse(text, kind, percent, selection, &answer)
}

/// Checks a model's answer to a Lab request against the text.
pub fn parse(
    text: &str,
    kind: &str,
    percent: u32,
    selection: Option<Range<usize>>,
    answer: &str,
) -> Result<Vec<Suggestion>, String> {
    let value = json_in(answer).ok_or("The AI answer was not JSON.")?;
    let list = |name: &str| -> Vec<Value> {
        value
            .get(name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let int = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64);
    let string = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Ok(match kind {
        "trim" => {
            let sentences: Vec<LabSentence> = list("sentences")
                .iter()
                .filter_map(|v| {
                    Some(LabSentence {
                        s: int(v, "s")?,
                        text: string(v, "text"),
                        need: int(v, "need"),
                    })
                })
                .collect();
            studio::trim_with_answer(text, percent, selection, &sentences)
        }
        "typos" => {
            let fixes: Vec<LabFix> = list("fixes")
                .iter()
                .filter_map(|v| {
                    Some(LabFix {
                        n: int(v, "n")?,
                        find: string(v, "find"),
                        replace: string(v, "replace"),
                        reason: string(v, "reason"),
                    })
                })
                .collect();
            studio::typos_with_answer(text, selection, &fixes).0
        }
        _ => {
            let marks: Vec<(i64, String, String)> = list("marks")
                .iter()
                .filter_map(|v| Some((int(v, "n")?, string(v, "text"), string(v, "reason"))))
                .collect();
            marks_with_answer(text, selection, &marks)
        }
    })
}

/// Marks `(paragraph, passage, reason)` from a model. A passage not found word for word in
/// its paragraph is left out, as is one that overlaps an earlier mark.
fn marks_with_answer(
    text: &str,
    selection: Option<Range<usize>>,
    answer: &[(i64, String, String)],
) -> Vec<Suggestion> {
    let scope = studio::lab_scope(text, selection);
    let paras = studio::offered(text, scope.as_ref());
    let mut out: Vec<Suggestion> = Vec::new();
    for (n, quote, reason) in answer {
        let Some(p) = usize::try_from(*n)
            .ok()
            .and_then(|n| paras.iter().find(|p| p.n == n))
        else {
            continue;
        };
        let Some(r) = studio::locate(p.text, quote.trim(), 0) else {
            continue;
        };
        let range = p.start + r.start..p.start + r.end;
        if out
            .iter()
            .any(|s| range.start < s.range.end && s.range.start < range.end)
        {
            continue;
        }
        out.push(Suggestion {
            replacement: p.text[r].to_string(),
            range,
            reason: reason.trim().to_string(),
        });
    }
    out.sort_by_key(|s| s.range.start);
    out
}

/// The first JSON object in an answer (tolerates a code fence or words around it).
fn json_in(answer: &str) -> Option<Value> {
    let start = answer.find('{')?;
    let end = answer.rfind('}')?;
    (start < end)
        .then(|| serde_json::from_str(&answer[start..=end]).ok())
        .flatten()
}

fn schema(list: &str, fields: &[(&str, &str)]) -> Value {
    let props: Map<String, Value> = fields
        .iter()
        .map(|(k, t)| ((*k).to_string(), json!({ "type": t })))
        .collect();
    let names: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [list],
        "properties": { list: { "type": "array", "items": {
            "type": "object", "additionalProperties": false,
            "required": names, "properties": props,
        } } },
    })
}

const MOST_TOKENS: u32 = 32_000;

fn room(answer: u32, thinking: u32) -> u32 {
    MOST_TOKENS.min(answer.max(600) + thinking)
}

fn ask(system: &str, user: &[String], max: u32, schema: Value) -> Asked {
    Asked {
        messages: vec![Message::system(system), Message::user(user.join("\n"))],
        max_tokens: Some(max),
        effort: Some("low".into()),
        schema: Some(schema),
    }
}

fn mark_task(kind: &str) -> Option<(&'static str, &'static str)> {
    const SENTENCE: &str = "Quote each whole sentence.";
    const PHRASE: &str = "Quote only the word or phrase.";
    Some(match kind {
        "weak" => (
            "Find the weakest sentences: the ones that say least, repeat what has already been said, or could be dropped without loss.",
            SENTENCE,
        ),
        "long" => (
            "Find the sentences that run long: so many words or clauses that a reader loses the thread before the end.",
            SENTENCE,
        ),
        "convoluted" => (
            "Find the convoluted sentences: ones whose structure makes a reader work to untangle a simple point.",
            SENTENCE,
        ),
        "tone" => (
            "Find words or short phrases that do not fit the tone of the rest: fancier, more formal, more technical or more casual than the writing around them.",
            PHRASE,
        ),
        "filler" => (
            "Find hedges and filler: words that soften or pad without adding meaning, such as \"kind of\", \"really\", \"I think\" or \"in order to\".",
            PHRASE,
        ),
        _ => return None,
    })
}

/// The original's Lab request, or `None` for an unknown pass.
pub fn request(text: &str, kind: &str, selection: Option<Range<usize>>) -> Option<Asked> {
    let scope = studio::lab_scope(text, selection);
    let paras = studio::offered(text, scope.as_ref());
    let words: u32 = paras
        .iter()
        .map(|p| studio::count_words(p.text) as u32)
        .sum();
    let chars: u32 = paras.iter().map(|p| p.text.chars().count() as u32).sum();
    let draft = paras
        .iter()
        .map(|p| format!("[{}] {}", p.n, p.text))
        .collect::<Vec<_>>()
        .join("\n");
    if kind == "trim" {
        let units = studio::trim_units(&paras);
        let sentences = paras
            .iter()
            .map(|p| {
                units
                    .iter()
                    .filter(|u| u.n == p.n)
                    .map(|u| format!("[{}] {}", u.s, u.text))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        return Some(ask(
            "You are a careful copy editor. You shorten writing only by deleting. You never add, replace or reorder words.",
            &[
                "Below is a draft, one numbered sentence per line, with a blank line between paragraphs. The writer wants it shorter and has not said by how much: it may be a tenth, it may be half.".into(),
                String::new(),
                "Go through it a sentence at a time. For every sentence, in order, give:".into(),
                "- text: the sentence with what it can lose deleted: filler, hedges, throat-clearing, asides, words that say again what has been said. If it can lose nothing, give it as it is.".into(),
                "- need: how much the piece needs the sentence at all, from 1 to 5. 1: the piece is better without it. 2: little would be lost. 3: it adds something, but the piece stands without it. 4: the piece would be poorer without it. 5: the piece does not work without it.".into(),
                String::new(),
                "Rules:".into(),
                "- Deletion only. A shortened sentence is the original with words deleted: every word it keeps is exactly as written and in the same order. Do not add, change or move a word. You may change the capital letter of the word that now starts it, and nothing else.".into(),
                "- A shortened sentence must be grammatical and read naturally, by itself and in its place.".into(),
                "- Be hard on the draft. Most sentences can lose a word or two. To halve it about half of its sentences would have to go, so use the whole scale in every paragraph, and give a 5 to no more than one sentence in three.".into(),
                "- Do not count words. How much goes is worked out afterward, from what you say here.".into(),
                String::new(),
                sentences,
            ],
            room(chars.div_ceil(3) + 12 * units.len() as u32 + 400, 2000 + 6 * words),
            schema("sentences", &[("s", "integer"), ("text", "string"), ("need", "integer")]),
        ));
    }
    if kind == "typos" {
        return Some(ask(
            "You are a careful proofreader. You point at mistakes and give the correction. You do not restyle or rephrase.",
            &[
                "Below is a draft, one numbered paragraph per line. Find mistakes in spelling and punctuation: typos, misspellings, doubled words, missing or misplaced punctuation, wrong apostrophes.".into(),
                String::new(),
                "Do not flag style, word choice, or anything that is only a preference. If there are no mistakes, return an empty list.".into(),
                String::new(),
                "For each mistake give its paragraph number, the smallest passage that contains it copied exactly as written (just the mistaken word or phrase, not the whole clause or sentence), the corrected passage with only the mistake fixed, and a reason of at most ten words.".into(),
                String::new(),
                draft,
            ],
            room(chars.div_ceil(6) + 400, 1000 + 4 * words),
            schema("fixes", &[("n", "integer"), ("find", "string"), ("replace", "string"), ("reason", "string")]),
        ));
    }
    let (task, unit) = mark_task(kind)?;
    let limit = (paras.len() * 3).div_ceil(4).clamp(3, 12);
    Some(ask(
        "You are a careful editor. You point at passages and say why. You never rewrite them.",
        &[
            format!("Below is a draft, one numbered paragraph per line. {task}"),
            String::new(),
            format!(
                "{unit} Copy each passage exactly as it appears, character for character, and give its paragraph number and a reason of at most twelve words."
            ),
            format!(
                "Mark at most {limit} passages, choosing the ones that matter most. If nothing qualifies, return an empty list."
            ),
            String::new(),
            draft,
        ],
        room(chars.div_ceil(4) + 400, 1000 + 4 * words),
        schema(
            "marks",
            &[("n", "integer"), ("text", "string"), ("reason", "string")],
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "I kind of think teh run was really good.\n\nThe river path was quiet.";

    #[test]
    fn marks_are_kept_only_when_found_word_for_word() {
        let answer = r#"{"marks":[{"n":1,"text":"kind of","reason":"Hedge."},{"n":1,"text":"not in the text","reason":"x"},{"n":9,"text":"river","reason":"x"},{"n":1,"text":"kind","reason":"overlap"}]}"#;
        let got = parse(TEXT, "filler", 10, None, answer).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(&TEXT[got[0].range.clone()], "kind of");
        assert_eq!(got[0].reason, "Hedge.");
    }

    #[test]
    fn typo_answers_in_a_code_fence_go_through_the_guard() {
        let answer = "```json\n{\"fixes\":[{\"n\":1,\"find\":\"teh\",\"replace\":\"the\",\"reason\":\"Typo.\"}]}\n```";
        let got = parse(TEXT, "typos", 10, None, answer).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(&TEXT[got[0].range.clone()], "teh");
        assert_eq!(got[0].replacement, "the");
    }

    #[test]
    fn unusable_answers_and_offline_clients_are_errors() {
        assert!(parse(TEXT, "weak", 10, None, "no json here").is_err());
        assert!(run(&AiClient::offline(), TEXT, "typos", 10, None).is_err());
        assert!(request(TEXT, "nonsense", None).is_none());
    }

    #[test]
    fn requests_match_the_original_shape() {
        let marks = request(TEXT, "filler", None).unwrap();
        let prompt = &marks.messages[1].content;
        assert!(prompt.contains("[1] I kind of think teh run"), "{prompt}");
        assert!(prompt.contains("Find hedges and filler"), "{prompt}");
        assert!(prompt.contains("Mark at most 3 passages"), "{prompt}");
        let trim = request(TEXT, "trim", None).unwrap();
        let schema = trim.schema.unwrap();
        assert!(schema["properties"]["sentences"].is_object());
        assert!(trim.messages[1].content.contains("[1] I kind of think"));
        let typos = request(TEXT, "typos", None).unwrap();
        assert_eq!(typos.effort.as_deref(), Some("low"));
    }

    #[test]
    #[ignore = "talks to the configured AI service"]
    fn live_lab_smoke() {
        // `THOUGHTBOX_AI_PROVIDER` (plus `WRITEON_*`) points the smoke elsewhere; else prefs.
        let env: std::collections::HashMap<String, String> = std::env::vars().collect();
        let cfg = if env.contains_key("THOUGHTBOX_AI_PROVIDER") {
            crate::ai_client::AiConfig::from_env(&env)
        } else {
            let prefs = crate::app::load_prefs(&crate::app::app_support_dir().join("prefs.json"));
            crate::ui::settings::ai_config(&prefs)
        };
        let client = AiClient::from_environment(&cfg);
        println!("live: {} model: {:?}", client.is_live(), client.model());
        assert!(client.is_live(), "AI is not configured on this Mac");
        let text = "I kind of think teh morning run was really, really good. In order to get out early I set the alarm for six.\n\nThe river path was quiet and the the air was cold.";
        for kind in ["typos", "filler", "trim"] {
            let got = run(&client, text, kind, 30, None);
            match &got {
                Ok(list) => println!("{kind}: {} suggestions", list.len()),
                Err(reason) => println!("{kind}: error: {reason}"),
            }
            assert!(got.is_ok(), "{kind} pass failed");
        }
    }
}
