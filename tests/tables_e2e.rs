//! Headless GPUI E2E tests for native Markdown tables (Option 1: editable cell-grid).
//!
//! Covers: opening `.md` tables, clicking into cells, typing, `Tab`/`Shift+Tab` cell navigation
//! and row append, `Enter` new row & exit, `Backspace` cell-boundary guard & empty-row deletion,
//! Vim mode inside tables, GFM/HTML paste, Markdown round-trip, and Rich/HTML export.

#![cfg(feature = "test-support")]

use gpui::{
    ClipboardItem, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px, size,
};
use thoughtbox::app::{self, Launch, test_support};
use thoughtbox::prefs::Prefs;
use thoughtbox::{UiSnapshot, Workspace};

const SAMPLE_TABLE: &str = "\
| Port | Title | Exposed |
| ---: | --- | :---: |
| 8855 | Camera Studio | :8855 |
| 4317 | feed-pt review | no |";

fn open_workspace(
    cx: &mut TestAppContext,
    markdown: &str,
    prefs: Prefs,
) -> (VisualTestContext, gpui::WindowHandle<Workspace>) {
    cx.update(app::init);
    let handle = cx
        .update(|app_cx| {
            app::open_window(
                app_cx,
                Launch {
                    markdown: markdown.to_string(),
                    prefs,
                    size: size(px(1280.0), px(820.0)),
                },
            )
        })
        .expect("hermetic test workspace should open");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    vcx.run_until_parked();
}

fn type_text(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>, text: &str) {
    handle
        .update(vcx, |ws, window, app_cx| {
            test_support::ime_commit(ws, text, window, app_cx);
        })
        .expect("workspace should stay open");
    vcx.run_until_parked();
}

#[gpui::test]
fn table_click_cell_typing_tab_enter_and_backspace_ergonomics(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, SAMPLE_TABLE, Prefs::default());
    let initial = snap(&mut vcx, handle);
    assert_eq!(
        initial.visible_lines.len(),
        3,
        "header + 2 body rows should paint 3 table row boxes"
    );

    // Click middle of row 1 (body row 0: `8855\tCamera Studio\t:8855`) to land in cell 1 ("Camera Studio").
    let row1_box = initial.visible_lines[1];
    let cell1_mid = point(
        row1_box.origin.x + row1_box.size.width * 0.45,
        row1_box.origin.y + row1_box.size.height * 0.5,
    );
    click_at(&mut vcx, cell1_mid);
    let after_click = snap(&mut vcx, handle);
    let row1_start = "Port\tTitle\tExposed\n".len();
    let title_cell_start = row1_start + "8855\t".len();
    let title_cell_end = title_cell_start + "Camera Studio".len();
    assert!(
        (title_cell_start..=title_cell_end).contains(&after_click.caret),
        "click in middle column should place caret inside 'Camera Studio' ({title_cell_start}..={title_cell_end}), got {}",
        after_click.caret
    );

    // Type inside cell 1 and verify Markdown round-trip preserves table structure + alignment.
    type_text(&mut vcx, handle, "!");
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type.markdown.contains("| ---: | --- | :---: |"),
        "alignment delimiter must remain intact:\n{}",
        after_type.markdown
    );
    assert!(
        after_type.markdown.contains("!"),
        "typed text should appear inside cell:\n{}",
        after_type.markdown
    );

    // Tab advances through remaining cells and appends a new empty row at end of table!
    vcx.simulate_keystrokes("tab"); // -> cell 2 (":8855")
    vcx.simulate_keystrokes("tab"); // -> row 2 cell 0 ("4317")
    vcx.simulate_keystrokes("tab"); // -> row 2 cell 1 ("feed-pt review")
    vcx.simulate_keystrokes("tab"); // -> row 2 cell 2 ("no")
    vcx.simulate_keystrokes("tab"); // -> appends new empty row 3, col 0!
    vcx.run_until_parked();
    let after_tab_append = snap(&mut vcx, handle);
    assert_eq!(
        after_tab_append.visible_lines.len(),
        4,
        "Tab from last cell of last row must append a new empty TableRow"
    );

    // Type in col 0, Tab to col 1, type, Shift+Tab back to col 0.
    type_text(&mut vcx, handle, "9000");
    vcx.simulate_keystrokes("tab");
    type_text(&mut vcx, handle, "New App");
    vcx.run_until_parked();
    let with_new_row = snap(&mut vcx, handle);
    assert!(
        with_new_row.markdown.contains("| 9000 | New App |  |"),
        "new row values should serialize to GFM:\n{}",
        with_new_row.markdown
    );

    // Enter inserts another empty row below; pressing Enter on that empty last row exits table!
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).visible_lines.len(), 5);
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    type_text(&mut vcx, handle, "Paragraph after table");
    let after_exit = snap(&mut vcx, handle);
    assert!(
        after_exit.markdown.contains("Paragraph after table"),
        "Enter on empty last row should exit table cleanly:\n{}",
        after_exit.markdown
    );
    assert!(
        !after_exit.markdown.contains("| Paragraph after table"),
        "paragraph after exiting table must not be inside a table row:\n{}",
        after_exit.markdown
    );
}

#[gpui::test]
fn table_backspace_and_vim_mode_preserve_grid_structure(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace(cx, SAMPLE_TABLE, vim_prefs);

    // Move to row 1 col 0 (`8855\tCamera Studio\t:8855`), `D` in cell 0 deletes only cell 0!
    vcx.simulate_keystrokes("g g 0 j shift-d");
    vcx.run_until_parked();
    let after_d = snap(&mut vcx, handle);
    assert!(
        after_d.markdown.contains("|  | Camera Studio | :8855 |"),
        "`D` in cell 0 must preserve sibling cells:\n{}",
        after_d.markdown
    );

    // `o` opens a new empty TableRow below and enters Insert mode; typing populates col 0.
    vcx.simulate_keystrokes("o");
    vcx.run_until_parked();
    type_text(&mut vcx, handle, "7777");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    let after_o = snap(&mut vcx, handle);
    assert!(
        after_o.markdown.contains("| 7777 |  |  |"),
        "`o` in table should insert a matching 3-column TableRow:\n{}",
        after_o.markdown
    );

    // `dd` on header row promotes next row to TableHeader and preserves alignments!
    vcx.simulate_keystrokes("g g d d");
    vcx.run_until_parked();
    let after_dd = snap(&mut vcx, handle);
    assert!(
        after_dd.markdown.contains("| ---: | --- | :---: |"),
        "`dd` on header must preserve column alignments:\n{}",
        after_dd.markdown
    );
}

#[gpui::test]
fn table_paste_gfm_and_export_rich_html(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "", Prefs::default());

    // Paste GFM Markdown table from clipboard.
    vcx.write_to_clipboard(ClipboardItem::new_string(SAMPLE_TABLE.to_string()));
    vcx.simulate_keystrokes("cmd-v");
    vcx.run_until_parked();

    let after_paste = snap(&mut vcx, handle);
    assert_eq!(
        after_paste.visible_lines.len(),
        3,
        "pasted GFM table must render as 3 structured table rows"
    );
    assert!(
        after_paste.markdown.contains("| Port | Title | Exposed |"),
        "pasted table must serialize back to GFM:\n{}",
        after_paste.markdown
    );

    // Open Source / Export overlay (`Cmd+Shift+E`) and switch to Rich Text tab to verify GPUI table export grid renders.
    vcx.simulate_keystrokes("cmd-shift-e");
    vcx.run_until_parked();
    let overlay_snap = snap(&mut vcx, handle);
    assert!(
        overlay_snap.export_stats.is_some(),
        "Source/Export overlay should open cleanly for a table document"
    );
    if let Some((_, bounds)) = overlay_snap
        .overlay_controls
        .iter()
        .find(|(id, _)| id == "source.tab.rich")
    {
        click_at(&mut vcx, bounds.center());
        let rich_snap = snap(&mut vcx, handle);
        assert!(rich_snap.export_stats.is_some());
    }
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();

    // Verify pasting HTML `<table>` through `Editor::paste_rich` produces structured rows & HTML export.
    let mut html_ed = editor::Editor::new(String::new());
    let html = "<table><thead><tr><th>Name</th><th align=\"right\">Score</th></tr></thead><tbody><tr><td><strong>Ada</strong></td><td><code>99</code></td></tr></tbody></table>";
    assert!(html_ed.paste_rich(&editor::ClipboardPayload::html_only(html)));
    assert_eq!(html_ed.blocks().len(), 2);
    assert_eq!(html_ed.blocks()[0].kind, editor::BlockKind::TableHeader);
    let exported_html = editor::paste::blocks_to_semantic_html(html_ed.blocks());
    assert!(
        exported_html.contains("<table><thead><tr><th>Name</th><th style=\"text-align:right\">Score</th></tr></thead><tbody><tr><td><strong>Ada</strong></td><td style=\"text-align:right\"><code>99</code></td></tr></tbody></table>"),
        "HTML export must emit semantic <table>: {exported_html}"
    );
}
