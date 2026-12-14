//! The original's `tests/unit/format.test.js`, ported: the saved file must match byte for byte.

use editor::format::{
    DocState, blocks_to_markdown, html_to_blocks, parse, plain_text, readable, serialize,
};
use editor::json;
use editor::model::{Groups, VariantGroup};

fn state(html: &str, groups: &str, overflow: &str) -> DocState {
    let parsed = json::parse(groups).expect("groups json");
    let mut g = Groups::default();
    if let json::Json::Object(pairs) = parsed {
        for (k, v) in pairs {
            g.insert(k, VariantGroup::from_json(&v).expect("group"));
        }
    }
    DocState {
        blocks: html_to_blocks(html, None),
        groups: g,
        overflow: overflow.into(),
        reviews: Vec::new(),
    }
}

fn html_of(s: &DocState) -> String {
    editor::format::blocks_to_html(&s.blocks)
}

const FIXTURE_HTML: &str = concat!(
    "<p><br></p>",
    "<p># <span data-vid=\"aaaaaa1\">Title here</span></p>",
    "<p><br></p>",
    "<p>It is a <span data-vid=\"bbbbbb2\">test</span> of things.</p>",
    "<p><br></p>",
    "<p data-vid=\"ccccccc\">Whole paragraph. Two sentences.</p>",
);

const FIXTURE_GROUPS: &str = r#"{"bbbbbb2":{"scope":"word","variants":["test","trial"],"active":0,"ai":["trial"]},"aaaaaa1":{"scope":"sentence","variants":["Title here","Other title"],"active":0},"ccccccc":{"scope":"paragraph","variants":["Whole paragraph. Two sentences.","One."],"active":0}}"#;

fn fixture() -> DocState {
    state(
        FIXTURE_HTML,
        FIXTURE_GROUPS,
        "Spare one.\n\nSpare two.\n\nhttps://example.com/x",
    )
}

fn fixture_file() -> String {
    [
        "",
        "# Title here",
        "",
        "It is a test of things.",
        "",
        "Whole paragraph. Two sentences.",
        "",
        "<!-- overflow -->",
        "",
        "Spare one.",
        "",
        "Spare two.",
        "",
        "https://example.com/x",
        "",
        r#"<!-- thoughtbox {"version":1,"html":"<p><br></p><p># <span data-vid=\"aaaaaa1\">Title here</span></p><p><br></p><p>It is a <span data-vid=\"bbbbbb2\">test</span> of things.</p><p><br></p><p data-vid=\"ccccccc\">Whole paragraph. Two sentences.</p>","groups":{"aaaaaa1":{"scope":"sentence","variants":["Title here","Other title"],"active":0},"bbbbbb2":{"scope":"word","variants":["test","trial"],"active":0,"ai":["trial"]},"ccccccc":{"scope":"paragraph","variants":["Whole paragraph. Two sentences.","One."],"active":0}}} -->"#,
        "",
    ]
    .join("\n")
}

/// Groups compared as sets: the original compares plain objects, whose key order does not count.
fn same(a: &DocState, b: &DocState) {
    assert_eq!(a.blocks, b.blocks);
    assert_eq!(a.overflow, b.overflow);
    let mut ga: Vec<_> = a
        .groups
        .iter()
        .map(|(k, g)| (k.to_string(), g.tidy()))
        .collect();
    let mut gb: Vec<_> = b
        .groups
        .iter()
        .map(|(k, g)| (k.to_string(), g.tidy()))
        .collect();
    ga.sort_by(|x, y| x.0.cmp(&y.0));
    gb.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(ga, gb);
}

#[test]
fn html_becomes_blocks_and_back() {
    assert_eq!(html_of(&fixture()), FIXTURE_HTML);
    let inside =
        r#"<p><span data-vid="aaaaaa1">Some <span data-ghost>dim</span> text</span> after</p>"#;
    let around = r#"<p>Before <span data-ghost>dim <span data-vid="aaaaaa1">word</span> dim</span> after</p>"#;
    assert_eq!(
        editor::format::blocks_to_html(&html_to_blocks(inside, None)),
        inside
    );
    assert_eq!(
        editor::format::blocks_to_html(&html_to_blocks(around, None)),
        around
    );
    let browser = html_to_blocks(
        "<p class=\"x\">Hi <span data-ghost=\"\">there</span>&nbsp;you <b>bold</b></p><p></p>",
        None,
    );
    assert_eq!(browser.len(), 2);
    assert_eq!(browser[0].text(), "Hi there\u{a0}you bold");
    assert!(browser[0].runs[1].ghost && browser[0].runs[3].bold);
}

#[test]
fn special_characters_round_trip() {
    let text = "a < b && c > d “quoted” \"straight\" it’s 👍🏽 --> done";
    let blocks = vec![editor::blocks::with_runs(
        editor::BlockKind::P,
        None,
        vec![editor::Run::plain(text)],
    )];
    let html = editor::format::blocks_to_html(&blocks);
    assert_eq!(html_to_blocks(&html, None), blocks);
}

#[test]
fn markdown_is_one_line_per_block() {
    assert_eq!(
        blocks_to_markdown(&fixture().blocks, true),
        "\n# Title here\n\nIt is a test of things.\n\nWhole paragraph. Two sentences."
    );
}

#[test]
fn serialize_writes_the_file_in_the_clip_shape() {
    assert_eq!(serialize(&fixture()), fixture_file());
}

#[test]
fn blank_lines_at_top_are_written_at_end_are_not() {
    let s = state(
        r#"<p><br></p><p><br></p><p>A <span data-vid="aaaaaa1">word</span>.</p><p><br></p><p><br></p>"#,
        r#"{"aaaaaa1":{"scope":"word","variants":["word","term"],"active":0}}"#,
        "",
    );
    let file = serialize(&s);
    assert!(
        file.starts_with("\n\nA word.\n\n<!-- thoughtbox "),
        "{file:?}"
    );
    let back = parse(&file);
    assert_eq!(back.note, None);
    same(&back.state, &s);
}

#[test]
fn lost_top_blank_lines_still_open_with_record() {
    let file = serialize(&fixture());
    let file = file.trim_start_matches('\n');
    let back = parse(file);
    assert_eq!(back.note, None);
    same(&back.state, &fixture());
}

#[test]
fn overflow_without_marks() {
    let s = state("<p><br></p><p>Just text.</p>", "{}", "Spare.");
    let file = serialize(&s);
    assert_eq!(file, "\nJust text.\n\n<!-- overflow -->\n\nSpare.\n");
    same(&parse(&file).state, &s);
}

#[test]
fn parse_restores_what_serialize_wrote() {
    let cases = [
        fixture(),
        state("<p><br></p>", "{}", ""),
        state("<p>Plain text only.</p><p><br></p><p>Second.</p>", "{}", ""),
        state(
            "<p>With <span data-ghost>ghost</span> only.</p>",
            "{}",
            "Kept nearby.",
        ),
        state(
            r#"<p><span data-vid="aaaaaa1">Some <span data-ghost>dim</span> text</span> and <span data-ghost>a <span data-vid="bbbbbb2">word</span></span></p>"#,
            r#"{"aaaaaa1":{"scope":"sentence","variants":["Some dim text","Other"],"active":0},"bbbbbb2":{"scope":"word","variants":["word","term"],"active":0}}"#,
            "",
        ),
        state(
            r#"<p>Arrows --&gt; and &lt;tags&gt; &amp; "quotes" 👍🏽 --!&gt;</p><p><span data-vid="aaaaaa1">a --&gt; b</span></p>"#,
            r#"{"aaaaaa1":{"scope":"sentence","variants":["a --> b","b <-- a --!> c"],"active":0}}"#,
            "x --> y",
        ),
    ];
    for s in &cases {
        let back = parse(&serialize(s));
        assert_eq!(back.note, None);
        same(&back.state, s);
    }
}

#[test]
fn comment_cannot_be_closed_by_text() {
    let s = state(
        r#"<p><span data-vid="aaaaaa1">a --&gt; b</span></p>"#,
        r#"{"aaaaaa1":{"scope":"sentence","variants":["a --> b","c --!> d"],"active":0}}"#,
        "",
    );
    let file = serialize(&s);
    let open = "<!-- thoughtbox ";
    let body = &file[file.find(open).unwrap() + open.len()..file.rfind(" -->").unwrap()];
    assert!(!body.contains("-->") && !body.contains("--!>"));
    assert_eq!(file.matches("-->").count(), 2);
}

#[test]
fn plain_documents_are_plain_markdown() {
    assert_eq!(
        serialize(&state(
            "<p># Title</p><p><br></p><p>Just text.</p>",
            "{}",
            ""
        )),
        "# Title\n\nJust text.\n"
    );
    let looking = state(
        r#"<p># Title</p><p><br></p><p>Just <span data-vid="l00king">text</span>.</p>"#,
        r#"{"l00king":{"scope":"word","variants":["text"],"active":0}}"#,
        "",
    );
    assert_eq!(serialize(&looking), "# Title\n\nJust text.\n");
    assert_eq!(readable(&looking), serialize(&looking));
}

#[test]
fn overflow_trimming_and_unknown_groups() {
    let mut s = fixture();
    s.overflow = "  \n ".into();
    assert!(!serialize(&s).contains("<!-- overflow -->"));
    s.overflow = "\n\nKept.\n\n".into();
    assert!(serialize(&s).contains("<!-- overflow -->\n\nKept.\n\n<!-- thoughtbox"));
    let mut s = fixture();
    s.groups.insert(
        "zzzzzzz",
        VariantGroup {
            scope: editor::Scope::Word,
            variants: vec!["lost".into(), "gone".into()],
            active: 0,
            ai: vec![],
            saved_runs: vec![],
        },
    );
    assert!(!serialize(&s).contains("zzzzzzz"));
}

#[test]
fn readable_layout() {
    let text = readable(&fixture());
    assert!(text.starts_with("\n# Title here\n\nIt is a test of things.\n"));
    let meta = &text[text.find("<!-- thoughtbox {").unwrap()..];
    let expected = [
        "<!-- thoughtbox {",
        "  \"version\": 1,",
        "  \"html\": \"",
        "    <p><br></p>",
        "    <p># <span data-vid=\"aaaaaa1\">Title here</span></p>",
        "    <p><br></p>",
        "    <p>It is a <span data-vid=\"bbbbbb2\">test</span> of things.</p>",
        "    <p><br></p>",
        "    <p data-vid=\"ccccccc\">Whole paragraph. Two sentences.</p>",
        "  \",",
        "  \"groups\": {",
        "    \"aaaaaa1\": {",
        "      \"scope\": \"sentence\",",
        "      \"variants\": [",
        "        \"Title here\",",
        "        \"Other title\"",
        "      ],",
        "      \"active\": 0",
        "    },",
        "    \"bbbbbb2\": {",
        "      \"scope\": \"word\",",
        "      \"variants\": [",
        "        \"test\",",
        "        \"trial\"",
        "      ],",
        "      \"active\": 0,",
        "      \"ai\": [",
        "        \"trial\"",
        "      ]",
        "    },",
        "    \"ccccccc\": {",
        "      \"scope\": \"paragraph\",",
        "      \"variants\": [",
        "        \"Whole paragraph. Two sentences.\",",
        "        \"One.\"",
        "      ],",
        "      \"active\": 0",
        "    }",
        "  }",
        "} -->",
        "",
    ]
    .join("\n");
    assert_eq!(meta, expected);
}

#[test]
fn plain_markdown_files_and_line_endings() {
    let back = parse("# Notes\n\nFirst line.\nSecond line.\n");
    assert_eq!(
        html_of(&back.state),
        "<p># Notes</p><p><br></p><p>First line.</p><p>Second line.</p>"
    );
    assert_eq!(back.note, None);
    let unix = parse(&fixture_file()).state;
    let windows = parse(&format!("\u{feff}{}", fixture_file().replace('\n', "\r\n"))).state;
    same(&windows, &unix);
    let text = "\tIndented with a tab.  \n\nTwo  spaces   inside.";
    assert_eq!(serialize(&parse(text).state), format!("{text}\n"));
    let text = "Use --> for arrows.\n\n<!-- a comment of the writer’s own -->\n\nDone.";
    let back = parse(text);
    assert_eq!(back.note, None);
    assert_eq!(serialize(&back.state), format!("{text}\n"));
    assert_eq!(html_of(&parse("").state), "<p><br></p>");
}

#[test]
fn markdown_edited_elsewhere_wins() {
    let edited = fixture_file()
        .replacen(
            "It is a test of things.",
            "It was a test of many things.",
            1,
        )
        .replacen(
            "Whole paragraph. Two sentences.",
            "A rewritten paragraph.",
            1,
        );
    let back = parse(&edited);
    assert_eq!(
        blocks_to_markdown(&back.state.blocks, true).trim(),
        "# Title here\n\nIt was a test of many things.\n\nA rewritten paragraph."
    );
    let mut ids: Vec<&str> = back.state.groups.iter().map(|(k, _)| k).collect();
    ids.sort();
    assert_eq!(ids, vec!["aaaaaa1", "bbbbbb2"]);
    let html = html_of(&back.state);
    assert!(html.contains("<span data-vid=\"bbbbbb2\">test</span> of many"));
    assert!(html.contains("<p># <span data-vid=\"aaaaaa1\">Title here</span></p>"));
    assert_eq!(
        back.state.overflow,
        "Spare one.\n\nSpare two.\n\nhttps://example.com/x"
    );
    let note = back.note.unwrap();
    assert!(
        note.contains("changed outside") && note.contains("2 of 3"),
        "{note}"
    );
}

#[test]
fn damaged_and_malformed_records() {
    let file = fixture_file();
    let truncated = &file[..file.find("\"groups\"").unwrap()];
    let back = parse(truncated);
    assert!(back.state.groups.is_empty());
    assert_eq!(
        blocks_to_markdown(&back.state.blocks, true),
        "\n# Title here\n\nIt is a test of things.\n\nWhole paragraph. Two sentences."
    );
    assert_eq!(
        back.state.overflow,
        "Spare one.\n\nSpare two.\n\nhttps://example.com/x"
    );
    assert!(back.note.unwrap().contains("could not be read"));
    let broken = parse(&file.replace("\"version\":1", "\"version\":"));
    assert!(broken.note.unwrap().contains("could not be read"));
    assert!(broken.state.groups.is_empty());
    let bad = file
        .replace(
            "\"active\":0,\"ai\":[\"trial\"]",
            "\"active\":9,\"ai\":[\"trial\"]",
        )
        .replace(
            "{\"scope\":\"sentence\",\"variants\":[\"Title here\",\"Other title\"],\"active\":0}",
            "\"nonsense\"",
        );
    let back = parse(&bad);
    assert_eq!(
        back.state.groups.iter().map(|(k, _)| k).collect::<Vec<_>>(),
        vec!["ccccccc"]
    );
    let html = html_of(&back.state);
    assert!(
        !html.contains("aaaaaa1")
            && !html.contains("bbbbbb2")
            && html.contains("<p># Title here</p>")
    );
}

#[test]
fn plain_text_without_ghosts() {
    let s = state(
        "<p><br></p><p># Title</p><p><br></p><p>Keep this. <span data-ghost>Drop this.</span> And this stays.</p>",
        "{}",
        "not included",
    );
    assert_eq!(
        plain_text(&s.blocks, false, true, false),
        "# Title\n\nKeep this. Drop this. And this stays."
    );
    assert_eq!(
        plain_text(&s.blocks, true, false, false),
        "Title\n\nKeep this. And this stays."
    );
    let s = state(
        "<p>Keep this.<span data-ghost> Aside. </span>And this.</p><p><br></p><p>Half<span data-ghost>-baked</span> ideas, un<span data-ghost>believ</span>able ones<span data-ghost> at that </span>.</p>",
        "{}",
        "",
    );
    assert_eq!(
        plain_text(&s.blocks, true, true, false),
        "Keep this. And this.\n\nHalf ideas, unable ones."
    );
    let read = |html: &str| plain_text(&html_to_blocks(html, None), true, true, false);
    assert_eq!(
        read(
            "<p><span data-ghost>Much of </span>the trouble comes. <span data-ghost>So, </span>it stays.</p>"
        ),
        "The trouble comes. It stays."
    );
    assert_eq!(
        read("<p>It is <span data-ghost>really </span>good.</p>"),
        "It is good."
    );
    assert_eq!(
        read("<p><span data-ghost>Honestly, </span>iPhone sales rose.</p>"),
        "iPhone sales rose."
    );
    assert_eq!(
        read("<p><span data-ghost>So </span>“the end” came.</p>"),
        "“The end” came."
    );
    let s = state(
        "<p># <span data-ghost>A title set aside</span></p><p><br></p><p>The piece.</p><p><br></p><p>## <span data-ghost>Dropped.</span> Kept</p><p><br></p><p># </p>",
        "{}",
        "",
    );
    assert_eq!(
        plain_text(&s.blocks, true, true, false),
        "The piece.\n\n## Kept"
    );
    assert_eq!(
        plain_text(&s.blocks, false, true, false),
        "# A title set aside\n\nThe piece.\n\n## Dropped. Kept"
    );
}

#[test]
fn fifty_thousand_words_round_trip() {
    let sentence =
        "The quick brown fox jumps over the lazy dog and keeps going for a while longer. ";
    let paragraph = sentence.repeat(6).trim().to_string();
    let mut lines = Vec::new();
    let mut words = 0;
    while words < 50000 {
        lines.push(paragraph.clone());
        lines.push(String::new());
        words += 96;
    }
    let text = lines.join("\n");
    let started = std::time::Instant::now();
    let again = serialize(&parse(&text).state);
    assert_eq!(again, format!("{}\n", text.trim_end()));
    assert!(
        started.elapsed().as_millis() < 2000,
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn rich_blocks_and_marks_round_trip() {
    let md = "# Title\n\nA **bold** and *italic* word with `code` and a [link](https://example.com).\n\n> Quoted\n\n- one\n- two\n\n1. first\n2. second\n\n```\nlet x = 1;\n```\n\n\\# not a heading\n\n5 * 3 stays";
    let back = parse(md);
    assert_eq!(back.note, None);
    assert_eq!(serialize(&back.state), format!("{md}\n"));
}

#[test]
fn parses_legacy_write_on_metadata_and_reserializes_as_thoughtbox() {
    let legacy = fixture_file().replace("<!-- thoughtbox ", "<!-- write_on ");
    let back = parse(&legacy);
    assert_eq!(back.note, None);
    same(&back.state, &fixture());
    assert!(serialize(&back.state).contains("<!-- thoughtbox {"));
}
