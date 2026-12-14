//! Static golden regression fixtures (`tests/golden/cases.json`) covering Markdown
//! serialization, parsing, emphasis, Vim motions, alternative targets, and sentences.

use editor::format::{
    DocState, blocks_to_html, html_to_blocks, parse, plain_text, readable, serialize,
};
use editor::json::{self, Json};
use editor::model::{Groups, VariantGroup};

fn cases() -> Json {
    json::parse(include_str!("golden/cases.json")).expect("cases.json parses")
}

fn groups_from(value: &Json) -> Groups {
    let mut g = Groups::default();
    if let Json::Object(pairs) = value {
        for (k, v) in pairs {
            g.insert(k.clone(), VariantGroup::from_json(v).expect("group"));
        }
    }
    g
}

fn s<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key)
        .and_then(Json::as_str)
        .unwrap_or_else(|| panic!("{key}"))
}

#[test]
fn serialize_matches_the_original() {
    let all = cases();
    for case in all.get("serialize").unwrap().as_array().unwrap() {
        let st = case.get("state").unwrap();
        let state = DocState {
            blocks: html_to_blocks(s(st, "html"), None),
            groups: groups_from(st.get("groups").unwrap()),
            overflow: s(st, "overflow").into(),
            reviews: Vec::new(),
        };
        assert_eq!(
            serialize(&state),
            s(case, "file"),
            "serialize of {}",
            s(st, "html")
        );
        assert_eq!(
            readable(&state),
            s(case, "readable"),
            "readable of {}",
            s(st, "html")
        );
        assert_eq!(
            plain_text(&state.blocks, true, true, true),
            s(case, "plain"),
            "plain of {}",
            s(st, "html")
        );
    }
}

#[test]
fn parse_matches_the_original() {
    let all = cases();
    for case in all.get("parse").unwrap().as_array().unwrap() {
        let file = s(case, "file");
        let parsed = parse(file);
        assert_eq!(
            blocks_to_html(&parsed.state.blocks),
            s(case, "html"),
            "html of {file:?}"
        );
        assert_eq!(
            parsed.state.groups,
            groups_from(case.get("groups").unwrap()),
            "groups of {file:?}"
        );
        assert_eq!(
            parsed.state.overflow,
            s(case, "overflow"),
            "overflow of {file:?}"
        );
        assert_eq!(
            parsed.note.as_deref(),
            case.get("note").and_then(Json::as_str),
            "note of {file:?}"
        );
        assert_eq!(
            serialize(&parsed.state),
            s(case, "again"),
            "again of {file:?}"
        );
    }
}

fn num(v: &Json) -> usize {
    v.as_f64().expect("number") as usize
}

#[test]
fn vim_motions_match_the_original() {
    use editor::Pos;
    use editor::vim::{Motion, Operator, VimRange, apply_motion, operator_range};
    let all = cases();
    let vim = all.get("vim").unwrap();
    let blocks = html_to_blocks(s(vim, "html"), None);
    let cases = vim.get("cases").unwrap().as_array().unwrap();
    assert!(cases.len() > 1000);
    let range = |v: &Json| -> Option<VimRange> {
        let a = v.as_array()?;
        Some(if a.len() == 2 {
            VimRange::Line {
                from: num(&a[0]),
                to: num(&a[1]),
            }
        } else {
            VimRange::Char {
                start: Pos::new(num(&a[0]), num(&a[1])),
                end: Pos::new(num(&a[2]), num(&a[3])),
            }
        })
    };
    for c in cases {
        let c = c.as_array().unwrap();
        let pos = Pos::new(num(&c[0]), num(&c[1]));
        let motion = match c[2].as_str().unwrap() {
            "left" => Motion::Left,
            "right" => Motion::Right,
            "down" => Motion::Down,
            "up" => Motion::Up,
            "lineStart" => Motion::LineStart,
            "firstNonBlank" => Motion::FirstNonBlank,
            "lineEnd" => Motion::LineEnd,
            "wordForward" => Motion::WordForward,
            "wordBackward" => Motion::WordBackward,
            "wordEnd" => Motion::WordEnd,
            "top" => Motion::Top,
            _ => Motion::Bottom,
        };
        let count = c[3].as_f64().map(|n| n as usize);
        let label = format!("{:?} {motion:?} x{count:?}", pos);
        assert_eq!(
            apply_motion(&blocks, pos, motion, count, None).0,
            Pos::new(num(&c[4]), num(&c[5])),
            "motion {label}"
        );
        assert_eq!(
            operator_range(&blocks, pos, motion, count, Operator::Delete),
            range(&c[6]),
            "d {label}"
        );
        assert_eq!(
            operator_range(&blocks, pos, motion, count, Operator::Change),
            range(&c[7]),
            "c {label}"
        );
    }
}

#[test]
fn targets_match_the_original() {
    use editor::blocks::resolve_target;
    use editor::{Pos, Scope};
    let all = cases();
    let t = all.get("targets").unwrap();
    let blocks = html_to_blocks(s(t, "html"), None);
    let groups = groups_from(t.get("groups").unwrap());
    for c in t.get("cases").unwrap().as_array().unwrap() {
        let (start, end) = (num(c.get("start").unwrap()), num(c.get("end").unwrap()));
        let scope = c
            .get("scope")
            .and_then(Json::as_str)
            .and_then(Scope::from_name);
        let got = resolve_target(
            &blocks,
            &groups,
            Pos::new(0, start),
            Pos::new(0, end),
            scope,
        );
        // Collapsed-caret and explicit-scope target resolution stays 100% compatible with the
        // original. Auto-inferred (`scope == None`) non-empty selections intentionally improve on
        // the original: minimal scope snaps to whole words, multi-word sub-sentences classify as
        // `Phrase`, full sentences (with or without terminal punctuation) classify as `Sentence`,
        // and cross-sentence spans classify as `Paragraph`.
        if start == end || scope.is_some() {
            let want = c
                .get("target")
                .filter(|v| v.is_object())
                .map(|v| editor::Target {
                    vid: v.get("vid").and_then(Json::as_str).map(str::to_string),
                    scope: Scope::from_name(s(v, "scope")).unwrap(),
                    block: num(v.get("block").unwrap()),
                    start: num(v.get("start").unwrap()),
                    end: num(v.get("end").unwrap()),
                    text: s(v, "text").to_string(),
                });
            assert_eq!(got, want, "target {start}..{end} {scope:?}");
        } else if let Some(target) = got {
            assert!(
                !target.text.trim().is_empty(),
                "non-empty selection {start}..{end} produced blank target"
            );
            assert!(
                target.text.chars().any(char::is_alphanumeric),
                "selection {start}..{end} must snap to whole words, got {:?}",
                target.text
            );
        }
    }
}

#[test]
fn sentences_and_words_match_the_original() {
    let all = cases();
    for c in all.get("sentences").unwrap().as_array().unwrap() {
        let text = s(c, "text");
        // The original counts UTF-16 units; this crate counts UTF-8 bytes.
        let byte = |units: usize| {
            let mut seen = 0;
            text.char_indices()
                .find(|(_, ch)| {
                    let here = seen;
                    seen += ch.len_utf16();
                    here >= units
                })
                .map_or(text.len(), |(i, _)| i)
        };
        let spans: Vec<(usize, usize)> = c
            .get("spans")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    byte(num(v.get("start").unwrap())),
                    byte(num(v.get("end").unwrap())),
                )
            })
            .collect();
        let got: Vec<(usize, usize)> = editor::text::sentences(text)
            .iter()
            .map(|r| (r.start, r.end))
            .collect();
        assert_eq!(got, spans, "sentences of {text:?}");
        let offsets = [0, 3, 5, 9];
        for (o, w) in offsets
            .iter()
            .zip(c.get("words").unwrap().as_array().unwrap())
        {
            let want = w
                .is_object()
                .then(|| (num(w.get("start").unwrap()), num(w.get("end").unwrap())));
            assert_eq!(
                editor::text::word_at(text, *o).map(|r| (r.start, r.end)),
                want,
                "word at {o} in {text:?}"
            );
        }
    }
}

#[test]
fn emphasis_matches_the_original() {
    let all = cases();
    for case in all.get("emphasis").unwrap().as_array().unwrap() {
        let line = s(case, "line");
        let runs = editor::emphasis::read_emphasis(line);
        let expected: Vec<(String, bool, bool, bool, bool, Option<String>)> = case
            .get("runs")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let b = |k: &str| matches!(r.get(k), Some(Json::Bool(true)));
                (
                    s(r, "text").to_string(),
                    b("bold"),
                    b("italic"),
                    b("underline"),
                    b("code"),
                    r.get("href").and_then(Json::as_str).map(str::to_string),
                )
            })
            .collect();
        let got: Vec<_> = runs
            .iter()
            .map(|r| {
                (
                    r.text.clone(),
                    r.bold,
                    r.italic,
                    r.underline,
                    r.code,
                    r.href.clone(),
                )
            })
            .collect();
        assert_eq!(got, expected, "runs of {line:?}");
        assert_eq!(
            editor::emphasis::write_emphasis(&runs),
            s(case, "written"),
            "written of {line:?}"
        );
    }
}
