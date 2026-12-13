//! Expect / snapshot and golden integration tests through `editor`'s public seam.
//!
//! Run `UPDATE_SNAPSHOTS=1 rustup run 1.96.1 cargo test --test golden_snapshots`
//! to intentionally bless snapshot updates after verified behavior changes.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use editor::review::{Anchor, Kind, Scope as ReviewScope, Status};
use editor::{Editor, ReviewItem, VimMode};

fn snapshot_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(format!("{name}.snap"))
}

fn assert_snapshot(name: &str, actual: &str) {
    let path = snapshot_path(name);
    let update = std::env::var("UPDATE_SNAPSHOTS")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if update {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create snapshot dir");
        }
        fs::write(&path, actual).expect("write snapshot");
        return;
    }

    let expected = fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing snapshot {}. Run `UPDATE_SNAPSHOTS=1 rustup run 1.96.1 cargo test -p editor --test snapshots` to generate it.",
            path.display()
        )
    });

    if expected != actual {
        let mut diff = String::new();
        let exp_lines: Vec<&str> = expected.lines().collect();
        let act_lines: Vec<&str> = actual.lines().collect();
        let max_len = exp_lines.len().max(act_lines.len());
        for i in 0..max_len {
            let e = exp_lines.get(i).copied().unwrap_or("<EOF>");
            let a = act_lines.get(i).copied().unwrap_or("<EOF>");
            if e != a {
                let _ = writeln!(diff, "line {}:\n  - {e:?}\n  + {a:?}", i + 1);
            }
        }
        panic!(
            "snapshot mismatch for `{name}` ({}):\n{diff}\nSet UPDATE_SNAPSHOTS=1 to bless if intentional.",
            path.display()
        );
    }
}

fn render_editor_snapshot(ed: &Editor) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "=== TEXT ===");
    let _ = writeln!(out, "{}", ed.text());
    let _ = writeln!(out, "=== SELECTION ===");
    let _ = writeln!(out, "{:?} (words={})", ed.selection(), ed.word_count());
    let _ = writeln!(out, "=== ALTERNATIVES ===");
    for alt in ed.alternatives() {
        let _ = writeln!(
            out,
            "{}: range={:?} active={}/{} scope={:?}",
            alt.id, alt.range, alt.active, alt.variants, alt.scope
        );
    }
    let _ = writeln!(out, "=== REVIEWS ===");
    for r in ed.reviews() {
        let anchor = r.anchor.as_ref().map(|a| {
            format!(
                "b{}:{}..{} {:?} detached={}",
                a.block, a.start, a.end, a.quote, a.detached
            )
        });
        let _ = writeln!(
            out,
            "{} [{:?}/{:?}] anchor={anchor:?} body={:?} suggestion={:?}",
            r.id, r.kind, r.status, r.body, r.suggestion
        );
    }
    let _ = writeln!(out, "=== MARKDOWN ===");
    let _ = writeln!(out, "{}", ed.markdown());
    let _ = writeln!(out, "=== READABLE ===");
    let _ = writeln!(out, "{}", ed.encode_readable());
    let _ = writeln!(out, "=== ENCODED ===");
    let _ = writeln!(out, "{}", ed.encode());
    out
}

#[test]
fn snapshot_full_document_lifecycle_and_roundtrip() {
    let mut ed = Editor::new("It is a test sentence.\nSecond line stays intact.".into());
    ed.set_seed(42);
    ed.set_time_ms(1_700_000_000_000);

    // Create a variant group on "test" and add an alternative starting with a vowel
    // to verify article agreement ("a test" -> "an experiment").
    let start = ed.text().find("test").expect("find test");
    ed.select(start..start + 4);
    let vid = ed.create_group().expect("create variant group");
    ed.add_variant(&vid, "experiment").expect("add variant");
    assert_eq!(
        ed.text(),
        "It is an experiment sentence.\nSecond line stays intact."
    );

    // Ghost a span on the second line and verify it drops from readable export.
    let second = ed.text().find("stays").expect("find stays");
    ed.select(second..second + 5);
    assert!(ed.toggle_ghost());

    // Add overflow scratchpad and a persisted inline review item on block 1 ("intact").
    ed.set_overflow("Cut paragraph saved for later.".into());
    let block1 = "Second line stays intact.";
    let rev_start = block1.find("intact").expect("find intact");
    let review = ReviewItem {
        id: "rev-1".into(),
        kind: Kind::Suggestion,
        scope: ReviewScope::Inline,
        body: "Tighten ending".into(),
        status: Status::Open,
        created_at: 1_700_000_000_000,
        author: Some("reviewer".into()),
        suggestion: Some("sharp".into()),
        anchor: Some(Anchor::new(1, rev_start, rev_start + 6, "intact")),
    };
    ed.set_reviews(vec![review]);

    // Insert text at the start of block 1 and confirm review coordinates remap deterministically.
    let b1_byte = ed.text().find("Second").expect("find Second");
    ed.select(b1_byte..b1_byte);
    ed.insert("Note: ");

    let snap = render_editor_snapshot(&ed);
    assert_snapshot("full_document_lifecycle", &snap);

    // Round-trip invariant: decode(encode(doc)) must preserve text, groups, overflow, and reviews.
    let encoded = ed.encode();
    let decoded = Editor::decode(&encoded);
    assert_eq!(decoded.text(), ed.text());
    assert_eq!(decoded.overflow(), ed.overflow());
    assert_eq!(decoded.reviews(), ed.reviews());
    assert_eq!(decoded.encode(), encoded);
}

#[test]
fn snapshot_typed_markdown_autoformat_workflow() {
    let mut ed = Editor::new(String::new());
    ed.set_autoformat(true);
    ed.set_seed(7);

    for ch in "# Morning notes".chars() {
        ed.insert(&ch.to_string());
    }
    ed.enter();
    for ch in "Write **bold**, *italic*, and `code` cleanly.".chars() {
        ed.insert(&ch.to_string());
    }
    ed.enter();
    for ch in "> Quiet quote line".chars() {
        ed.insert(&ch.to_string());
    }
    ed.enter();
    ed.enter();
    for ch in "- First bullet".chars() {
        ed.insert(&ch.to_string());
    }

    let snap = render_editor_snapshot(&ed);
    assert_snapshot("typed_markdown_autoformat", &snap);
}

#[test]
fn snapshot_vim_modal_editing_workflow() {
    let mut ed = Editor::new("alpha beta gamma\ndelta epsilon zeta\neta theta iota".into());
    ed.set_seed(99);
    ed.select(0..0);
    ed.set_vim(true);
    assert_eq!(ed.vim_mode(), VimMode::Normal);

    // Move to "beta", delete word (`dw`), move down (`j`), paste (`p`), then undo (`u`).
    assert!(ed.key("w"));
    assert!(ed.key("d"));
    assert!(ed.key("w"));
    assert!(ed.key("j"));
    assert!(ed.key("p"));
    assert_ne!(
        ed.text(),
        "alpha beta gamma\ndelta epsilon zeta\neta theta iota"
    );
    let after_edit = render_editor_snapshot(&ed);
    assert_snapshot("vim_modal_after_edit", &after_edit);

    // Undo twice should restore original text cleanly.
    assert!(ed.key("u"));
    assert!(ed.key("u"));
    assert_eq!(
        ed.text(),
        "alpha beta gamma\ndelta epsilon zeta\neta theta iota"
    );
}
