//! Headless GPUI E2E tests for automatic lists (bullets, numbered lists) and native GFM
//! checkboxes (`- [ ]` / `- [x]`), including vector checkbox click-to-toggle, keyboard
//! shortcuts (`Cmd+Shift+6`, `Cmd+Shift+L`), OverflowEditor preservation, and distraction-free
//! mode (`ui.read == true`).

#![cfg(feature = "test-support")]

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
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

fn type_chars(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>, text: &str) {
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        handle
            .update(vcx, |ws, window, app_cx| {
                test_support::ime_commit(ws, s, window, app_cx);
            })
            .expect("workspace should stay open");
        vcx.run_until_parked();
    }
}

#[gpui::test]
fn typing_bullets_numbered_and_two_step_checkboxes_with_enter_and_undo(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "", Prefs::default());

    // 1. Typing `- first line` + Enter creates bullet continuation; second Enter exits.
    type_chars(&mut vcx, handle, "- first line");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    type_chars(&mut vcx, handle, "second line");
    vcx.simulate_keystrokes("enter");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();

    // 2. Typing `- [ ] item` char-by-char (two-step: `- ` -> Ul, `[ ] ` -> Task(false)) + Enter.
    type_chars(&mut vcx, handle, "- [ ] item");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    type_chars(&mut vcx, handle, "next task");
    vcx.run_until_parked();

    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.markdown,
        "- first line\n- second line\n- [ ] item\n- [ ] next task"
    );

    // 3. Immediate Cmd+Z right after auto-list conversion reverts to literal `- `.
    vcx.simulate_keystrokes("enter");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    type_chars(&mut vcx, handle, "- ");
    vcx.simulate_keystrokes("cmd-z");
    vcx.run_until_parked();
    let undone = snap(&mut vcx, handle);
    assert!(
        undone.markdown.ends_with("\\- "),
        "immediate Cmd+Z after `- ` should revert to literal paragraph `- `, got:\n{}",
        undone.markdown
    );
}

#[gpui::test]
fn clicking_checkbox_toggles_without_moving_caret_in_both_read_and_chrome_modes(
    cx: &mut TestAppContext,
) {
    let md = "# Today\n\n- [ ] Ship checkboxes\n- [x] Verify tests\n\nClosing note";
    let (mut vcx, handle) = open_workspace(cx, md, Prefs::default());
    // Enter distraction-free mode (`ui.read == true`) via Cmd+Shift+R.
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();

    let before = snap(&mut vcx, handle);
    assert!(
        before.chrome.read_mode,
        "should be in distraction-free mode"
    );
    let caret_before = before.caret;
    let sel_before = before.selection.clone();

    // Paint and locate checkbox bounds for block 2 (`- [ ] Ship checkboxes`).
    let cb_bounds = handle
        .update(&mut vcx, |ws, _, app_cx| ws.checkbox_bounds(2, app_cx))
        .expect("workspace open")
        .expect("block 2 task should expose checkbox_bounds");
    let center = point(
        cb_bounds.origin.x + cb_bounds.size.width * 0.5,
        cb_bounds.origin.y + cb_bounds.size.height * 0.5,
    );

    // Click checkbox in distraction-free mode -> toggles to checked, caret unchanged!
    vcx.simulate_mouse_move(center, None, Modifiers::none());
    vcx.simulate_mouse_down(center, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(center, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();

    let after_read_click = snap(&mut vcx, handle);
    assert!(
        after_read_click.markdown.contains("- [x] Ship checkboxes"),
        "clicking checkbox in distraction-free mode must check it:\n{}",
        after_read_click.markdown
    );
    assert_eq!(
        after_read_click.caret, caret_before,
        "clicking checkbox must not move caret"
    );
    assert_eq!(
        after_read_click.selection, sel_before,
        "clicking checkbox must not clobber selection"
    );

    // Single Cmd+Z undoes the click cleanly.
    vcx.simulate_keystrokes("cmd-z");
    vcx.run_until_parked();
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("- [ ] Ship checkboxes")
    );

    // Toggle to chrome-visible mode (`Cmd+Shift+R`, `ui.read == false`) and click block 3 (`- [x]`).
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert!(!snap(&mut vcx, handle).chrome.read_mode);

    let cb3 = handle
        .update(&mut vcx, |ws, _, app_cx| ws.checkbox_bounds(3, app_cx))
        .expect("workspace open")
        .expect("block 3 task should expose checkbox_bounds");
    let center3 = point(
        cb3.origin.x + cb3.size.width * 0.5,
        cb3.origin.y + cb3.size.height * 0.5,
    );
    vcx.simulate_mouse_down(center3, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(center3, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();

    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("- [ ] Verify tests"),
        "clicking checked checkbox in chrome-visible mode must uncheck it"
    );
}

#[gpui::test]
fn cmd_shift_l_and_cmd_shift_6_work_in_distraction_free_and_chrome_modes(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "Plain draft line", Prefs::default());
    // Enter distraction-free mode (`ui.read == true`).
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert!(snap(&mut vcx, handle).chrome.read_mode);

    // In distraction-free mode (`ui.read == true`):
    // Cmd+Shift+L on a plain line promotes to unchecked Task(false).
    vcx.simulate_keystrokes("cmd-shift-l");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, "- [ ] Plain draft line");

    // Cmd+Shift+L again checks it (`Task(true)`).
    vcx.simulate_keystrokes("cmd-shift-l");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, "- [x] Plain draft line");

    // Cmd+Shift+6 (`list.task`) toggles checklist off back to plain paragraph.
    vcx.simulate_keystrokes("cmd-shift-6");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, "Plain draft line");

    // Switch to chrome-visible mode (`ui.read == false`): Cmd+Shift+6 -> Task(false), Cmd+Shift+L -> Task(true).
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-shift-6");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, "- [ ] Plain draft line");
    vcx.simulate_keystrokes("cmd-shift-l");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, "- [x] Plain draft line");
}

#[gpui::test]
fn overflow_editor_keeps_literal_dash_and_checkbox_markers(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "Main draft", Prefs::default());

    // Open Overflow drawer (`Cmd+Shift+D`).
    vcx.simulate_keystrokes("cmd-shift-d");
    vcx.run_until_parked();

    // Type `- buy milk` and `- [ ] check` into OverflowEditor.
    vcx.simulate_input("- buy milk");
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("- [ ] keep literal");
    vcx.run_until_parked();

    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.sidebar_input_text.as_deref(),
        Some("- buy milk\n- [ ] keep literal"),
        "OverflowEditor must NEVER eat `- ` or `- [ ] ` markers"
    );
}
