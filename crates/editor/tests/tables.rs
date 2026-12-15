use editor::paste::{ClipboardPayload, parse_clipboard_html, parse_clipboard_markdown};
use editor::table::{cell_count, cell_ranges, table_span};
use editor::{BlockKind, Editor, LineKind, TableAlign, VimMode};

const IURY_SIX_COL_TABLE: &str = "\
| Port | Title | cwd | (a) hc tree | (b) Space or project by cwd | Exposed |
| ---: | --- | --- | --- | --- | :---: |
| 8855 | Camera Studio | `~/projects/content-studio` | **t2hc**, Content Studio | yes (if `content-studio` lists that folder) | :8855 |
| 4317 | feed-pt review | `~/dev/personal/feed-pt` (git main) | no (launchd) | **yes**, Feed PT Space (if its folders include the repo) | no |
| 7313 | Fragmented review | `~/dev/worktrees/fragmented-produce-.../scripts` | no (launchd) | maybe, via worktree → media-production | :7313 |
| 4096 | OpenCode | service dir | no | no → curated | via `/opencode` |";

fn assert_table_invariants(ed: &Editor) {
    let blocks = ed.blocks();
    let mut i = 0;
    while i < blocks.len() {
        if !blocks[i].kind.is_table() {
            assert!(
                blocks[i].table_aligns.is_empty(),
                "non-table block {i} should have empty table_aligns"
            );
            i += 1;
            continue;
        }
        assert_eq!(
            blocks[i].kind,
            BlockKind::TableHeader,
            "table run at {i} must start with TableHeader"
        );
        let ncols = cell_count(&blocks[i].text());
        assert_eq!(
            blocks[i].table_aligns.len(),
            ncols,
            "header table_aligns length must match column count"
        );
        let start = i;
        i += 1;
        while i < blocks.len() && blocks[i].kind.is_table() {
            assert_eq!(
                blocks[i].kind,
                BlockKind::TableRow,
                "interior table block {i} must be TableRow"
            );
            assert!(blocks[i].table_aligns.is_empty());
            assert_eq!(
                cell_count(&blocks[i].text()),
                ncols,
                "row {i} column count must match table header at {start}"
            );
            i += 1;
        }
        for b in &blocks[start..i] {
            for run in &b.runs {
                if run.text.contains('\t') {
                    assert!(
                        !run.is_marked(),
                        "table cell delimiter '\\t' must never carry marks: {run:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn parses_six_column_gfm_table_and_round_trips_losslessly() {
    let ed = Editor::decode(IURY_SIX_COL_TABLE);
    assert_eq!(ed.note(), None);
    assert_table_invariants(&ed);
    assert_eq!(ed.blocks().len(), 5);
    assert_eq!(ed.blocks()[0].kind, BlockKind::TableHeader);
    assert_eq!(
        ed.blocks()[0].table_aligns,
        vec![
            TableAlign::Right,
            TableAlign::Left,
            TableAlign::Left,
            TableAlign::Left,
            TableAlign::Left,
            TableAlign::Center,
        ]
    );
    assert_eq!(ed.lines()[0].kind, LineKind::TableHeader);
    assert_eq!(ed.lines()[1].kind, LineKind::TableRow);

    // Inline code and bold runs inside cells survive intact.
    let row1 = &ed.blocks()[1];
    assert!(
        row1.runs
            .iter()
            .any(|r| r.code && r.text == "~/projects/content-studio")
    );
    assert!(row1.runs.iter().any(|r| r.bold && r.text == "t2hc"));

    // Plain GFM round-trip produces clean Markdown with no metadata comment needed.
    let encoded = ed.encode();
    assert!(
        !encoded.contains("<!-- thoughtbox"),
        "clean GFM table should serialize without metadata comment:\n{encoded}"
    );
    assert!(encoded.contains("| ---: | --- | --- | --- | --- | :---: |"));
    let decoded = Editor::decode(&encoded);
    assert_eq!(decoded.blocks(), ed.blocks());
}

#[test]
fn escaped_pipes_and_pipes_inside_inline_code_round_trip() {
    let md = "| Expr | Meaning |\n| --- | --- |\n| `a | b` | bitwise \\| or |\n";
    let ed = Editor::decode(md);
    assert_table_invariants(&ed);
    assert_eq!(ed.blocks().len(), 2);
    let cells = cell_ranges(&ed.blocks()[1].text());
    assert_eq!(cells.len(), 2);
    assert_eq!(&ed.blocks()[1].text()[cells[0].clone()], "a | b");
    assert_eq!(&ed.blocks()[1].text()[cells[1].clone()], "bitwise | or");
    assert!(
        ed.blocks()[1]
            .runs
            .iter()
            .any(|r| r.code && r.text == "a | b")
    );

    let encoded = ed.encode();
    let again = Editor::decode(&encoded);
    assert_eq!(again.blocks(), ed.blocks());
}

#[test]
fn alternatives_inside_table_cells_round_trip_through_metadata() {
    let mut ed = Editor::decode("| Name | Note |\n| --- | --- |\n| Ada | great work |\n");
    let start = ed.text().find("great").unwrap();
    ed.select(start..start + "great".len());
    let vid = ed.create_group().unwrap();
    ed.add_variant(&vid, "stellar");
    assert_eq!(ed.alternatives().len(), 1);
    assert!(ed.text().contains("stellar"));

    let encoded = ed.encode();
    let decoded = Editor::decode(&encoded);
    assert_table_invariants(&decoded);
    assert_eq!(decoded.blocks(), ed.blocks());
    assert_eq!(decoded.alternatives().len(), 1);
}

#[test]
fn paste_markdown_html_and_tsv_tables_plus_rich_copy() {
    // 1. Markdown paste
    let parsed_md = parse_clipboard_markdown(IURY_SIX_COL_TABLE);
    assert!(parsed_md.rich);
    assert!(!parsed_md.inline);
    assert_eq!(parsed_md.blocks.len(), 5);
    assert_eq!(parsed_md.blocks[0].kind, BlockKind::TableHeader);

    // 2. HTML <table> paste preserving inline bold, code, link, and alignments
    let html = r#"
        <table>
            <thead>
                <tr>
                    <th align="left">Tool</th>
                    <th style="text-align:center">Cmd</th>
                    <th style="text-align:right">Score</th>
                </tr>
            </thead>
            <tbody>
                <tr>
                    <td><strong>Thoughtbox</strong></td>
                    <td><code>./pilot</code></td>
                    <td><a href="https://example.com">100</a></td>
                </tr>
            </tbody>
        </table>
    "#;
    let html_blocks = parse_clipboard_html(html);
    assert_eq!(html_blocks.len(), 2);
    assert_eq!(html_blocks[0].kind, BlockKind::TableHeader);
    assert_eq!(
        html_blocks[0].table_aligns,
        vec![TableAlign::Left, TableAlign::Center, TableAlign::Right]
    );
    assert!(
        html_blocks[1]
            .runs
            .iter()
            .any(|r| r.bold && r.text == "Thoughtbox")
    );
    assert!(
        html_blocks[1]
            .runs
            .iter()
            .any(|r| r.code && r.text == "./pilot")
    );
    assert!(
        html_blocks[1]
            .runs
            .iter()
            .any(|r| r.href.as_deref() == Some("https://example.com"))
    );

    // 3. TSV spreadsheet paste
    let mut ed = Editor::new(String::new());
    assert!(ed.paste_rich(&ClipboardPayload::plain("Col A\tCol B\n1\t2\n3\t4")));
    assert_table_invariants(&ed);
    assert_eq!(ed.blocks().len(), 3);
    assert_eq!(ed.blocks()[0].kind, BlockKind::TableHeader);
    assert_eq!(ed.blocks()[2].text(), "3\t4");

    // 4. Copy whole table produces GFM Markdown + semantic HTML <table>
    ed.select(0..ed.text().len());
    let copied = ed.copy_rich().unwrap();
    assert!(copied.plain.contains("| Col A | Col B |"));
    assert!(
        copied
            .html
            .contains("<table><thead><tr><th>Col A</th><th>Col B</th></tr></thead>")
    );

    // 5. Copy partial text inside one cell stays plain inline (not a 1-cell table)
    let pos = ed.text().find("Col A").unwrap();
    ed.select(pos..pos + 3);
    let partial = ed.copy_rich().unwrap();
    assert_eq!(partial.plain, "Col");
    assert!(!partial.html.contains("<table"));
}

#[test]
fn tab_enter_backspace_and_delete_cell_ergonomics() {
    let mut ed = Editor::decode("| A | B |\n| --- | --- |\n| 1 | 2 |\n");
    assert_eq!(ed.blocks().len(), 2);
    ed.select(0..0);
    assert!(ed.in_table());

    // Tab moves header col 0 -> header col 1 -> row 1 col 0 -> row 1 col 1 -> appends row 2!
    assert!(ed.key("Tab"));
    assert_eq!(ed.caret(), 3); // end of "B" in "A\tB"
    assert!(ed.key("Tab"));
    assert_eq!(ed.caret(), 5); // end of "1" in "A\tB\n1\t2"
    assert!(ed.key("Tab"));
    assert_eq!(ed.caret(), 7); // end of "2"
    assert!(ed.key("Tab"));
    assert_eq!(ed.blocks().len(), 3);
    assert_eq!(ed.blocks()[2].kind, BlockKind::TableRow);
    assert_eq!(ed.blocks()[2].text(), "\t");
    assert_table_invariants(&ed);

    // Shift+Tab moves back to previous row's last cell.
    assert!(ed.key("Shift+Tab"));
    assert_eq!(ed.caret(), 7);
    assert!(ed.key("Shift+Tab"));
    assert_eq!(ed.caret(), 5);

    // Enter on empty last row exits table into a fresh Blank block.
    let last_start = ed.text().len() - 1;
    ed.select(last_start..last_start);
    assert!(ed.key("Enter"));
    assert_eq!(ed.blocks()[2].kind, BlockKind::Blank);
    assert_table_invariants(&ed);

    // Backspace at start of cell 1 never deletes the `\t` separator.
    let cell1_start = ed.text().find("B").unwrap();
    ed.select(cell1_start..cell1_start);
    assert!(!ed.key("Backspace"));
    assert_eq!(ed.blocks()[0].text(), "A\tB");

    // Delete at end of cell 0 never deletes the `\t` separator.
    ed.select(1..1);
    assert!(!ed.key("Delete"));
    assert_eq!(ed.blocks()[0].text(), "A\tB");

    // Selection deletion across cells clears contents while keeping `\t` intact.
    ed.select(0..3);
    assert!(ed.key("Backspace"));
    assert_eq!(ed.blocks()[0].text(), "\t");
    assert_table_invariants(&ed);

    // Backspace at col 0 of empty body row deletes that row; Backspace on 1-row empty table exits.
    let row1_start = ed.blocks()[0].len() + 1;
    ed.select(row1_start..row1_start + 3);
    assert!(ed.key("Backspace")); // clears "1\t2" -> "\t"
    ed.select(row1_start..row1_start);
    assert!(ed.key("Backspace")); // deletes empty TableRow
    assert_eq!(table_span(ed.blocks(), 0), Some(0..1));
    ed.select(0..0);
    assert!(ed.key("Backspace")); // converts 1-row empty table to Blank
    assert_eq!(ed.blocks()[0].kind, BlockKind::Blank);
    assert_table_invariants(&ed);
}

#[test]
fn vim_operations_preserve_table_cell_boundaries() {
    let mut ed =
        Editor::decode("| Alpha | Beta | Gamma |\n| --- | ---: | :---: |\n| one | two | three |\n");
    ed.set_vim(true);
    assert_eq!(ed.vim_mode(), VimMode::Normal);

    // `D` inside cell 0 deletes only to end of cell 0, preserving Beta & Gamma.
    ed.select(2..2); // on 'p' of "Alpha"
    assert!(ed.key("D"));
    assert_eq!(ed.blocks()[0].text(), "Al\tBeta\tGamma");
    assert_table_invariants(&ed);

    // `r` on a character works, `3x` stops at cell boundary without eating `\t`.
    ed.select(0..0);
    assert!(ed.key("r"));
    assert!(ed.key("Z"));
    assert_eq!(ed.blocks()[0].text(), "Zl\tBeta\tGamma");
    assert!(ed.key("5"));
    assert!(ed.key("x"));
    assert_eq!(ed.blocks()[0].text(), "\tBeta\tGamma");
    // `x` on empty cell (sitting on `\t`) is a safe no-op!
    assert!(ed.key("x"));
    assert_eq!(ed.blocks()[0].text(), "\tBeta\tGamma");
    assert_table_invariants(&ed);

    // `J` inside a table does not smash rows together.
    assert!(ed.key("J"));
    assert_eq!(ed.blocks().len(), 2);
    assert_table_invariants(&ed);

    // `cc` clears only the current cell and enters Insert mode.
    let beta_off = ed.text().find("Beta").unwrap();
    ed.select(beta_off..beta_off);
    assert!(ed.key("c"));
    assert!(ed.key("c"));
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    assert_eq!(ed.blocks()[0].text(), "\t\tGamma");
    assert!(ed.insert("Updated"));
    assert!(ed.key("Escape"));
    assert_eq!(ed.blocks()[0].text(), "\tUpdated\tGamma");
    assert_table_invariants(&ed);

    // `dd` on header promotes body row to TableHeader and preserves alignments!
    let aligns = ed.blocks()[0].table_aligns.clone();
    ed.select(0..0);
    assert!(ed.key("d"));
    assert!(ed.key("d"));
    assert_eq!(ed.blocks().len(), 1);
    assert_eq!(ed.blocks()[0].kind, BlockKind::TableHeader);
    assert_eq!(ed.blocks()[0].table_aligns, aligns);
    assert_eq!(ed.blocks()[0].text(), "one\ttwo\tthree");
    assert_table_invariants(&ed);

    // `o` opens a new empty TableRow below with matching column count.
    assert!(ed.key("o"));
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    assert_eq!(ed.blocks().len(), 2);
    assert_eq!(ed.blocks()[1].kind, BlockKind::TableRow);
    assert_eq!(cell_count(&ed.blocks()[1].text()), 3);
    assert_table_invariants(&ed);
}
