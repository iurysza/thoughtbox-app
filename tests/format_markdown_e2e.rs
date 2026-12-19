//! Headless GPUI E2E tests for the Format Markdown command (`Alt+Shift+F` / `Shift+Option+F`).
//!
//! Verifies:
//! - Pressing macOS `Option+Shift+F` (with `key_char: Some("Ï")`) formats a messy Markdown
//!   document in place without inserting `'Ï'`.
//! - Status note updates to `"Formatted Markdown"` when changes occur and `"Already formatted"`
//!   on a no-op second press (idempotent).
//! - A single `Cmd+Z` undoes the entire formatting pass atomically.
//! - Works identically in distraction-free mode (`ui.read == true`, default on launch) and
//!   chrome-visible mode (`ui.read == false`), as well as Vim Normal mode.

#![cfg(feature = "test-support")]

use gpui::{KeyDownEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext, px, size};
use thoughtbox::app::{self, Launch, test_support};
use thoughtbox::prefs::Prefs;
use thoughtbox::{UiSnapshot, Workspace};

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

fn type_text(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>, text: &str) {
    handle
        .update(vcx, |ws, window, app_cx| {
            test_support::ime_commit(ws, text, window, app_cx);
        })
        .expect("workspace should stay open");
    vcx.run_until_parked();
}

fn press_option_shift_f(vcx: &mut VisualTestContext) {
    vcx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::none()
            },
            key: "f".to_string(),
            key_char: Some("Ï".to_string()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn alt_shift_f_formats_messy_markdown_without_inserting_mac_diacritic_and_undoes_atomically(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_workspace(cx, "", Prefs::default());

    // Type messy raw Markdown literally (autoformat defaults to false).
    type_text(&mut vcx, handle, "# Messy Title ##");
    vcx.simulate_keystrokes("enter");
    type_text(
        &mut vcx,
        handle,
        "  Keep **bold** and foo_bar_baz and 5 * 3   ",
    );
    vcx.simulate_keystrokes("enter");
    type_text(&mut vcx, handle, "- bullet one");
    vcx.simulate_keystrokes("enter");
    type_text(&mut vcx, handle, "1. numbered one");
    vcx.run_until_parked();

    let before = snap(&mut vcx, handle);
    assert!(
        before.markdown.contains("\\# Messy Title") || before.markdown.contains("# Messy Title"),
        "precondition: messy draft should exist before formatting:\n{}",
        before.markdown
    );

    // Press Shift+Option+F (with macOS `key_char: Some("Ï")`).
    press_option_shift_f(&mut vcx);

    let after = snap(&mut vcx, handle);
    assert!(
        !after.markdown.contains('Ï'),
        "Option+Shift+F must NEVER insert macOS diacritic 'Ï':\n{}",
        after.markdown
    );
    assert_eq!(
        after.markdown,
        "# Messy Title\n\nKeep **bold** and foo_bar_baz and 5 * 3\n\n- bullet one\n\n1. numbered one"
    );
    assert_eq!(
        after.status_message.as_deref(),
        Some("Formatted Markdown"),
        "status note should confirm Markdown was formatted"
    );

    // Pressing Option+Shift+F a second time is strictly idempotent and reports "Already formatted".
    press_option_shift_f(&mut vcx);
    let second = snap(&mut vcx, handle);
    assert_eq!(second.markdown, after.markdown);
    assert!(!second.markdown.contains('Ï'));
    assert_eq!(
        second.status_message.as_deref(),
        Some("Already formatted"),
        "second press must report Already formatted"
    );

    // Single Cmd+Z undoes the entire format pass atomically back to the raw typed draft.
    vcx.simulate_keystrokes("cmd-z");
    vcx.run_until_parked();
    let undone = snap(&mut vcx, handle);
    assert_eq!(
        undone.markdown, before.markdown,
        "single Cmd+Z must revert Format Markdown atomically"
    );
}

#[gpui::test]
fn format_markdown_works_in_distraction_free_mode_and_vim_normal_mode(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        read_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace(cx, "", vim_prefs);

    // 1. In default distraction-free mode (`ui.read == true`) + Vim Normal mode,
    // Option+Shift+F must format cleanly.
    vcx.simulate_keystrokes("i");
    type_text(&mut vcx, handle, "## Draft Heading ##");
    vcx.simulate_keystrokes("enter");
    type_text(&mut vcx, handle, "  *italic* line  ");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();

    press_option_shift_f(&mut vcx);
    let formatted_read = snap(&mut vcx, handle);
    assert_eq!(formatted_read.markdown, "## Draft Heading\n\n*italic* line");
    assert_eq!(
        formatted_read.status_message.as_deref(),
        Some("Formatted Markdown"),
        "Format Markdown must work in distraction-free mode (ui.read == true)"
    );

    // 2. Toggle to chrome-visible mode (`Cmd+Shift+R`, `ui.read == false`), append messy
    // Markdown, and verify Option+Shift+F also formats cleanly there.
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("o");
    type_text(&mut vcx, handle, "- bullet item");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();

    press_option_shift_f(&mut vcx);
    let formatted_chrome = snap(&mut vcx, handle);
    assert_eq!(
        formatted_chrome.markdown,
        "## Draft Heading\n\n*italic* line\n\n- bullet item"
    );
    assert_eq!(
        formatted_chrome.status_message.as_deref(),
        Some("Formatted Markdown"),
        "Format Markdown must also work in chrome-visible mode (ui.read == false)"
    );
}
