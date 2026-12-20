//! Live Lab passes: the original's request (`labRequest` in `web/src/ai/prompts.ts`) and
//! checking the answer through Studio's guards (`parseLabResponse` in `web/src/ai/parse.ts`).
//!
//! `kind` is the pass id: typos, weak, long, convoluted, tone, filler or trim. Offline
//! routes and unusable answers are errors, so the window falls back to the offline model.

use std::ops::Range;

use serde_json::{Map, Value, json};

use crate::ai_client::{AiClient, AiError, Asked, CancelToken, LOCAL_JSON_TEMPERATURE, Message};
use crate::studio::{self, LabFix, LabSentence, Suggestion};

/// Outcome error for a live Lab pass, distinguishing intentional cancellation from failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabRunError {
    Cancelled,
    Failed(String),
}

/// Runs a live Lab pass without cancellation (test helper).
#[cfg(test)]
pub fn run(
    client: &AiClient,
    text: &str,
    kind: &str,
    percent: u32,
    selection: Option<Range<usize>>,
) -> Result<Vec<Suggestion>, String> {
    run_with_cancel(client, text, kind, percent, selection, &CancelToken::new()).map_err(|err| {
        match err {
            LabRunError::Cancelled => AiError::Cancelled.reason(),
            LabRunError::Failed(reason) => reason,
        }
    })
}

/// Runs a live Lab pass with cooperative cancellation.
pub fn run_with_cancel(
    client: &AiClient,
    text: &str,
    kind: &str,
    percent: u32,
    selection: Option<Range<usize>>,
    cancel: &CancelToken,
) -> Result<Vec<Suggestion>, LabRunError> {
    if cancel.is_cancelled() {
        return Err(LabRunError::Cancelled);
    }
    if !client.is_live() {
        return Err(LabRunError::Failed("AI is not set up.".into()));
    }
    let asked = request_for_route(text, kind, selection.clone(), client.is_local())
        .ok_or_else(|| LabRunError::Failed(format!("Unknown pass {kind}.")))?;
    let answer = client
        .complete_with_cancel(&asked, cancel)
        .map_err(|err| match err {
            AiError::Cancelled => LabRunError::Cancelled,
            other => LabRunError::Failed(other.reason()),
        })?;
    parse(text, kind, percent, selection, &answer).map_err(LabRunError::Failed)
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
        "filler" | "long" => {
            let marks: Vec<(i64, String, String)> = list("marks")
                .iter()
                .filter_map(|v| Some((int(v, "n")?, string(v, "text"), String::new())))
                .collect();
            marks_with_answer(text, selection, &marks)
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
const LOCAL_MARK_CAP: u32 = 2048;
const LOCAL_TRIM_CAP: u32 = 4096;

fn room(answer: u32, thinking: u32) -> u32 {
    MOST_TOKENS.min(answer.max(600) + thinking)
}

fn local_room(answer: u32, cap: u32) -> u32 {
    answer.clamp(512, cap)
}

fn ask(system: &str, user: &[String], max: u32, schema: Value, is_local: bool) -> Asked {
    Asked {
        messages: vec![Message::system(system), Message::user(user.join("\n"))],
        max_tokens: Some(max),
        effort: Some(if is_local { "none" } else { "low" }.into()),
        schema: Some(schema),
        temperature: is_local.then_some(LOCAL_JSON_TEMPERATURE),
    }
}

struct MarkSpec {
    task: &'static str,
    unit: &'static str,
    reason_guidance: Option<&'static str>,
}

fn mark_spec(kind: &str) -> Option<MarkSpec> {
    const SENTENCE: &str = "Quote each whole sentence.";
    const PHRASE: &str = "Quote only the word or phrase.";
    Some(match kind {
        "weak" => MarkSpec {
            task: "Find the weakest sentences: the ones that say least, repeat what has already been said, or could be dropped without loss.",
            unit: SENTENCE,
            reason_guidance: Some(
                "In reason (at most 12 words), name the specific flaw: what earlier point it repeats, what generic claim lacks support, or why the paragraph stands without it. Never repeat the category (no \"Weak sentence.\" or \"Adds little.\").",
            ),
        },
        "long" => MarkSpec {
            task: "Find the sentences that run long: so many words or clauses that a reader loses the thread before the end.",
            unit: SENTENCE,
            reason_guidance: None,
        },
        "convoluted" => MarkSpec {
            task: "Find the convoluted sentences: ones whose structure makes a reader work to untangle a simple point.",
            unit: SENTENCE,
            reason_guidance: Some(
                "In reason (at most 12 words), pinpoint the structural snag: buried verb, nested clauses, double negative, passive chain, or misplaced modifier. Never repeat the category (no \"Convoluted sentence.\" or \"Hard to follow.\").",
            ),
        },
        "tone" => MarkSpec {
            task: "Find words or short phrases that do not fit the tone of the rest: fancier, more formal, more technical or more casual than the writing around them.",
            unit: PHRASE,
            reason_guidance: Some(
                "In reason (at most 12 words), name the register clash relative to the draft (e.g., \"Corporate jargon in plain prose\" or \"Casual slang in formal essay\"). Never repeat the category (no \"Tone clash.\" or \"Doesn't fit the tone.\").",
            ),
        },
        "filler" => MarkSpec {
            task: "Find hedges and filler: words that soften or pad without adding meaning, such as \"kind of\", \"really\", \"I think\" or \"in order to\".",
            unit: PHRASE,
            reason_guidance: None,
        },
        _ => return None,
    })
}

/// The original's Lab request (cloud default), or `None` for an unknown pass.
#[cfg(test)]
pub fn request(text: &str, kind: &str, selection: Option<Range<usize>>) -> Option<Asked> {
    request_for_route(text, kind, selection, false)
}

/// Builds a Lab request tailored for either cloud or local endpoints.
/// Local endpoints use `reasoning_effort = "none"`, low temperature (`0.2`), and a compact
/// answer-only token budget without thinking-token inflation.
pub fn request_for_route(
    text: &str,
    kind: &str,
    selection: Option<Range<usize>>,
    is_local: bool,
) -> Option<Asked> {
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
            if is_local {
                local_room(chars.div_ceil(3) + 12 * units.len() as u32 + 400, LOCAL_TRIM_CAP)
            } else {
                room(
                    chars.div_ceil(3) + 12 * units.len() as u32 + 400,
                    2000 + 6 * words,
                )
            },
            schema("sentences", &[("s", "integer"), ("text", "string"), ("need", "integer")]),
            is_local,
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
                "For each mistake give its paragraph number, the smallest passage that contains it copied exactly as written (just the mistaken word or phrase, not the whole clause or sentence), the corrected passage with only the mistake fixed, and an optional reason of at most ten words.".into(),
                "Leave reason empty (\"\") for obvious misspellings or doubled words. Give a reason only when the rule is non-obvious (e.g., \"Contraction for 'it is'\"). Never write generic labels like \"Typo.\", \"Misspelled.\", or \"Doubled word.\".".into(),
                String::new(),
                draft,
            ],
            if is_local {
                local_room(chars.div_ceil(6) + 400, LOCAL_MARK_CAP)
            } else {
                room(chars.div_ceil(6) + 400, 1000 + 4 * words)
            },
            schema("fixes", &[("n", "integer"), ("find", "string"), ("replace", "string"), ("reason", "string")]),
            is_local,
        ));
    }
    let spec = mark_spec(kind)?;
    let limit = (paras.len() * 3).div_ceil(4).clamp(3, 12);
    let (system, instruction, fields): (&str, String, &[(&str, &str)]) = if let Some(guidance) =
        spec.reason_guidance
    {
        (
            "You are a careful editor. You point at passages and say specifically why. You never rewrite them.",
            format!(
                "{} Copy each passage exactly as it appears, character for character, with its paragraph number and reason. {guidance}",
                spec.unit
            ),
            &[("n", "integer"), ("text", "string"), ("reason", "string")],
        )
    } else {
        (
            "You are a careful editor. You point at passages. You never rewrite them.",
            format!(
                "{} Copy each passage exactly as it appears, character for character, with its paragraph number.",
                spec.unit
            ),
            &[("n", "integer"), ("text", "string")],
        )
    };
    Some(ask(
        system,
        &[
            format!(
                "Below is a draft, one numbered paragraph per line. {}",
                spec.task
            ),
            String::new(),
            instruction,
            format!(
                "Mark at most {limit} passages, choosing the ones that matter most. If nothing qualifies, return an empty list."
            ),
            String::new(),
            draft,
        ],
        if is_local {
            local_room(chars.div_ceil(4) + 400, LOCAL_MARK_CAP)
        } else {
            room(chars.div_ceil(4) + 400, 1000 + 4 * words)
        },
        schema("marks", fields),
        is_local,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "I kind of think teh run was really good.\n\nThe river path was quiet.";

    #[test]
    fn marks_are_kept_only_when_found_word_for_word() {
        let answer = r#"{"marks":[{"n":1,"text":"kind of"},{"n":1,"text":"not in the text"},{"n":9,"text":"river"},{"n":1,"text":"kind"}]}"#;
        let got = parse(TEXT, "filler", 10, None, answer).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(&TEXT[got[0].range.clone()], "kind of");
        assert!(got[0].reason.is_empty());

        // Weak/Convoluted/Tone keep their reasons verbatim for clean_reason() downstream.
        let weak_answer = r#"{"marks":[{"n":2,"text":"The river path was quiet.","reason":"Repeats the opening setting without advancing the plot."}]}"#;
        let weak = parse(TEXT, "weak", 10, None, weak_answer).unwrap();
        assert_eq!(weak.len(), 1);
        assert_eq!(
            weak[0].reason,
            "Repeats the opening setting without advancing the plot."
        );

        // Long drops any stray reason because deterministic Rust metrics own it.
        let long_answer =
            r#"{"marks":[{"n":2,"text":"The river path was quiet.","reason":"Long sentence."}]}"#;
        let long = parse(TEXT, "long", 10, None, long_answer).unwrap();
        assert_eq!(long.len(), 1);
        assert!(long[0].reason.is_empty());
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
    fn requests_match_pass_specific_schemas_and_guidance() {
        // Filler and Long omit `reason` from their JSON schema to save tokens & latency.
        for kind in ["filler", "long"] {
            let req = request(TEXT, kind, None).unwrap();
            let schema = req.schema.unwrap();
            let props = &schema["properties"]["marks"]["items"]["properties"];
            assert!(props.get("n").is_some(), "{kind} needs n");
            assert!(props.get("text").is_some(), "{kind} needs text");
            assert!(
                props.get("reason").is_none(),
                "{kind} must not ask the model for reason"
            );
            assert!(
                !req.messages[1].content.contains("reason"),
                "{kind} prompt should not ask for reason"
            );
        }

        let filler = request(TEXT, "filler", None).unwrap();
        let prompt = &filler.messages[1].content;
        assert!(prompt.contains("[1] I kind of think teh run"), "{prompt}");
        assert!(prompt.contains("Find hedges and filler"), "{prompt}");
        assert!(prompt.contains("Mark at most 3 passages"), "{prompt}");

        // Weak, Convoluted, Tone each include `reason` and pass-specific anti-tautology guidance.
        for (kind, needle) in [
            ("weak", "Never repeat the category"),
            ("convoluted", "pinpoint the structural snag"),
            ("tone", "name the register clash"),
        ] {
            let req = request(TEXT, kind, None).unwrap();
            let schema = req.schema.unwrap();
            let props = &schema["properties"]["marks"]["items"]["properties"];
            assert!(props.get("reason").is_some(), "{kind} needs reason");
            assert!(
                req.messages[1].content.contains(needle),
                "{kind} prompt missing {needle:?}: {}",
                req.messages[1].content
            );
        }

        let trim = request(TEXT, "trim", None).unwrap();
        let schema = trim.schema.unwrap();
        assert!(schema["properties"]["sentences"].is_object());
        assert!(trim.messages[1].content.contains("[1] I kind of think"));

        let typos = request(TEXT, "typos", None).unwrap();
        assert_eq!(typos.effort.as_deref(), Some("low"));
        assert!(
            typos.messages[1]
                .content
                .contains("Leave reason empty (\"\")")
        );
    }

    #[test]
    fn local_requests_use_compact_budgets_reasoning_none_and_low_temperature() {
        let draft = "The morning run was steady and quiet along the river path. ".repeat(30);
        for kind in ["typos", "filler", "weak", "trim"] {
            let cloud = request_for_route(&draft, kind, None, false).unwrap();
            let local = request_for_route(&draft, kind, None, true).unwrap();
            assert_eq!(local.effort.as_deref(), Some("none"), "{kind}");
            assert_eq!(local.temperature, Some(LOCAL_JSON_TEMPERATURE), "{kind}");
            assert_eq!(cloud.effort.as_deref(), Some("low"), "{kind}");
            assert_eq!(cloud.temperature, None, "{kind}");
            let local_max = local.max_tokens.unwrap();
            let cloud_max = cloud.max_tokens.unwrap();
            assert!(
                local_max < cloud_max,
                "{kind} local budget ({local_max}) must omit cloud thinking inflation ({cloud_max})"
            );
            let cap = if kind == "trim" { 4096 } else { 2048 };
            assert!(
                local_max <= cap,
                "{kind} local budget {local_max} exceeded {cap}"
            );
        }
    }

    #[test]
    fn run_with_cancel_returns_cancelled_on_stalled_local_server() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut buf = [0u8; 512];
            while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
        });

        let mut cfg = crate::ai_client::AiConfig::for_provider(crate::ai_client::Provider::Local);
        cfg.endpoint = Some(base);
        cfg.model = Some("qwen3.5:27b".into());
        let client = AiClient::new(
            &cfg,
            &std::collections::HashMap::new(),
            &crate::ai_client::NoKeychain,
        );
        let cancel = CancelToken::new();
        let cancel_bg = cancel.clone();
        let trigger = std::thread::spawn(move || {
            #[expect(
                clippy::disallowed_methods,
                reason = "test waits for lab request to enter flight before cancelling"
            )]
            std::thread::sleep(Duration::from_millis(80));
            cancel_bg.cancel();
        });
        let res = run_with_cancel(&client, TEXT, "typos", 10, None, &cancel);
        assert_eq!(res, Err(LabRunError::Cancelled));
        trigger.join().unwrap();
        server.join().unwrap();
    }

    #[test]
    #[ignore = "talks to the configured AI service"]
    fn live_lab_smoke() {
        // `THOUGHTBOX_AI_PROVIDER` (plus `THOUGHTBOX_*` / legacy `WRITEON_*`) points the smoke elsewhere; else prefs.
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
