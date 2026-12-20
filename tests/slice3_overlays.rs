//! Overlays headless GPUI E2E tests, driven only through real input events
//! (`VisualTestContext`) and verified through the public `UiSnapshot` / `test_support` seam.
//!
//! Covers Palette, Shortcuts, Export, Share, Link popover and Context Menu interactions.
//! Every test asserts a positive side effect so it cannot pass vacuously when input events are dropped.

#![cfg(feature = "test-support")]

use std::time::Duration;

use gpui::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase, VisualTestContext, point,
    px, size,
};
use thoughtbox::app::test_support::{self, OutsideEffect};
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::{Appearance, FONTS, Prefs, THEMES};
use thoughtbox::state::{ActiveOverlay, ExportFormat, FocusTarget, PickerKind, RightDrawer};
use thoughtbox::{UiSnapshot, Workspace};

type Handle = gpui::WindowHandle<Workspace>;

// ============================================================================
// Harness
// ============================================================================

fn quiet_prefs() -> Prefs {
    Prefs {
        sound: false,
        ..Prefs::default()
    }
}

fn all_share_prefs() -> Prefs {
    Prefs {
        share_threads: true,
        share_linkedin: true,
        share_obsidian: true,
        ..quiet_prefs()
    }
}

/// Opens a hermetic window without re-running `app::init` (for a second window in one test).
fn open_window(
    cx: &mut TestAppContext,
    markdown: &str,
    prefs: Prefs,
) -> (VisualTestContext, Handle) {
    let handle = cx
        .update(|app_cx| {
            app::open_window(
                app_cx,
                Launch {
                    markdown: markdown.to_string(),
                    prefs,
                    size: size(px(1280.0), px(807.0)),
                },
            )
        })
        .expect("hermetic test workspace window should open");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn open_with_prefs(
    cx: &mut TestAppContext,
    markdown: &str,
    prefs: Prefs,
) -> (VisualTestContext, Handle) {
    cx.update(app::init);
    open_window(cx, markdown, prefs)
}

fn open(cx: &mut TestAppContext, markdown: &str) -> (VisualTestContext, Handle) {
    open_with_prefs(cx, markdown, quiet_prefs())
}

fn snap(vcx: &mut VisualTestContext, handle: Handle) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn effects(vcx: &mut VisualTestContext, handle: Handle) -> Vec<OutsideEffect> {
    handle
        .update(vcx, |ws, _window, app_cx| {
            test_support::recorded_effects(ws, app_cx)
        })
        .expect("workspace window should remain open")
}

fn set_clipboard(vcx: &mut VisualTestContext, handle: Handle, text: &str) {
    handle
        .update(vcx, |ws, _window, app_cx| {
            test_support::set_clipboard_text(ws, text, app_cx)
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();
}

fn mouse(
    vcx: &mut VisualTestContext,
    pos: Point<Pixels>,
    button: MouseButton,
    clicks: usize,
    modifiers: Modifiers,
) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers,
        button,
        click_count: clicks,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers,
        button,
        click_count: clicks,
    });
    vcx.run_until_parked();
}

fn click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, clicks: usize, modifiers: Modifiers) {
    mouse(vcx, pos, MouseButton::Left, clicks, modifiers);
}

fn right_click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    mouse(vcx, pos, MouseButton::Right, 1, Modifiers::none());
}

fn scroll_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
}

fn advance_ms(vcx: &mut VisualTestContext, ms: u64) {
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

/// A point `dx` pixels into visible line `line`, vertically centred.
fn line_point(s: &UiSnapshot, line: usize, dx: f32) -> Point<Pixels> {
    let l = s.visible_lines.get(line).unwrap_or_else(|| {
        panic!(
            "visible line {line} must be laid out, got {}",
            s.visible_lines.len()
        )
    });
    point(l.origin.x + px(dx), l.origin.y + l.size.height * 0.5)
}

fn last_line_point(s: &UiSnapshot, dx: f32) -> Point<Pixels> {
    line_point(s, s.visible_lines.len().saturating_sub(1), dx)
}

/// Double-clicks `dx` px into line 0 and returns the snapshot with the word selected.
fn select_word_on_line0(vcx: &mut VisualTestContext, handle: Handle, dx: f32) -> UiSnapshot {
    let s = snap(vcx, handle);
    click_at(vcx, line_point(&s, 0, dx), 2, Modifiers::none());
    let after = snap(vcx, handle);
    assert!(
        !after.selection.is_empty(),
        "setup: double-click must select a word, got {:?}",
        after.selection
    );
    after
}

/// Rendered bounds of a control of the open overlay (`UiSnapshot::overlay_controls`).
fn control(s: &UiSnapshot, id: &str) -> Bounds<Pixels> {
    s.overlay_controls
        .iter()
        .find(|(cid, _)| cid == id)
        .map(|(_, b)| *b)
        .unwrap_or_else(|| {
            panic!(
                "overlay control {id:?} must be rendered, got {:?}",
                s.overlay_controls
                    .iter()
                    .map(|(c, _)| c.as_str())
                    .collect::<Vec<_>>()
            )
        })
}

fn click_control(vcx: &mut VisualTestContext, handle: Handle, id: &str) {
    let s = snap(vcx, handle);
    let b = control(&s, id);
    click_at(vcx, b.center(), 1, Modifiers::none());
}

/// Opens the Command Palette, types `query`, asserts the top row, and runs it with Return.
fn run_palette(vcx: &mut VisualTestContext, handle: Handle, query: &str, expect_top: &str) {
    // Cmd+P toggles, so reuse a Palette that is already open.
    if !matches!(snap(vcx, handle).overlay, ActiveOverlay::Palette(_)) {
        vcx.simulate_keystrokes("cmd-p");
    }
    assert!(
        matches!(snap(vcx, handle).overlay, ActiveOverlay::Palette(_)),
        "Cmd+P must open the Palette before running {expect_top:?}"
    );
    vcx.simulate_input(query);
    let s = snap(vcx, handle);
    assert_eq!(
        s.palette_rows.first().map(|r| r.label.as_str()),
        Some(expect_top),
        "palette query {query:?} must rank {expect_top:?} first, got {:?}",
        s.palette_rows
            .iter()
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>()
    );
    vcx.simulate_keystrokes("enter");
}

fn open_shortcuts(vcx: &mut VisualTestContext, handle: Handle) {
    run_palette(vcx, handle, "keyboard shortcuts", "Keyboard Shortcuts");
    assert_eq!(snap(vcx, handle).overlay, ActiveOverlay::Shortcuts);
}

fn open_share(vcx: &mut VisualTestContext, handle: Handle) {
    run_palette(vcx, handle, "share", "Share");
    assert!(
        matches!(snap(vcx, handle).overlay, ActiveOverlay::Share { .. }),
        "running Share must open the Share popover"
    );
}

fn palette_selected(s: &UiSnapshot) -> usize {
    match &s.overlay {
        ActiveOverlay::Palette(st) => st.selected_index,
        other => panic!("expected Palette, got {other:?}"),
    }
}

fn palette_query(s: &UiSnapshot) -> String {
    match &s.overlay {
        ActiveOverlay::Palette(st) => st.query.clone(),
        other => panic!("expected Palette, got {other:?}"),
    }
}

fn share_selected(s: &UiSnapshot) -> usize {
    match &s.overlay {
        ActiveOverlay::Share { selected } => *selected,
        other => panic!("expected Share, got {other:?}"),
    }
}

fn menu_selected(s: &UiSnapshot) -> usize {
    match &s.overlay {
        ActiveOverlay::ContextMenu { selected, .. } => *selected,
        other => panic!("expected ContextMenu, got {other:?}"),
    }
}

fn labels<T>(rows: &[T], f: impl Fn(&T) -> &str) -> Vec<String> {
    rows.iter().map(|r| f(r).to_string()).collect()
}

fn long_document() -> String {
    (1..=45)
        .map(|i| format!("Paragraph {i}: The quick brown fox jumps over the lazy dog."))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Each paragraph has 50 words.
fn n_paragraph_document(paragraphs: usize) -> String {
    let sentence = "one two three four five six seven eight nine ten \
                    eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty \
                    twentyone twentytwo twentythree twentyfour twentyfive twentysix twentyseven twentyeight twentynine thirty \
                    thirtyone thirtytwo thirtythree thirtyfour thirtyfive thirtysix thirtyseven thirtyeight thirtynine forty \
                    fortyone fortytwo fortythree fortyfour fortyfive fortysix fortyseven fortyeight fortynine";
    (1..=paragraphs)
        .map(|i| format!("P{i:04} {sentence}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Asserts a `{true at once, true at mid, false after end}` motion window for one flag.
fn assert_motion(
    vcx: &mut VisualTestContext,
    handle: Handle,
    what: &str,
    total_ms: u64,
    flag: impl Fn(&UiSnapshot) -> bool,
) {
    assert!(
        flag(&snap(vcx, handle)),
        "{what}: must start animating immediately ({total_ms}ms)"
    );
    advance_ms(vcx, total_ms / 2);
    assert!(
        flag(&snap(vcx, handle)),
        "{what}: finished too early (at {}ms < {total_ms}ms)",
        total_ms / 2
    );
    advance_ms(vcx, total_ms / 2 + 40);
    assert!(
        !flag(&snap(vcx, handle)),
        "{what}: still animating past {}ms (> {total_ms}ms)",
        total_ms + 40
    );
}

// ============================================================================
// Cross-overlay (`doc/overlays.ts`)
// ============================================================================

/// 1. Opening any overlay closes the open one (including ContextMenu), and Read Mode closes
/// Share and Source.
#[gpui::test]
fn slice3_single_overlay_exclusivity(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk while the coffee cools.");
    select_word_on_line0(&mut vcx, handle, 24.0);

    vcx.simulate_keystrokes("cmd-shift-e");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Source(_)
    ));

    vcx.simulate_keystrokes("cmd-l");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Link(_)),
        "Link must replace Source, got {:?}",
        s.overlay
    );
    assert!(s.export_stats.is_none(), "Source state leaked under Link");

    vcx.simulate_keystrokes("cmd-p");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Palette(_)),
        "Palette must replace Link, got {:?}",
        s.overlay
    );
    assert!(
        s.link_popover_geometry.is_none(),
        "Link geometry leaked under Palette"
    );

    open_shortcuts(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert!(s.palette_rows.is_empty() && !s.shortcuts_rows.is_empty());

    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Source(_)),
        "Source must replace Shortcuts, got {:?}",
        s.overlay
    );
    assert!(
        s.shortcuts_rows.is_empty(),
        "Shortcuts rows leaked under Source"
    );

    open_share(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert!(s.share_button_active && s.export_stats.is_none());

    // ContextMenu: opening replaces Share; any other chord closes it and passes through.
    let s0 = snap(&mut vcx, handle);
    vcx.simulate_keystrokes("escape");
    right_click_at(&mut vcx, line_point(&s0, 0, 115.0));
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::ContextMenu { .. }),
        "right-click must open ContextMenu"
    );
    assert!(!s.share_button_active && s.share_items.is_empty());
    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Source(_)),
        "Source chord must close ContextMenu and open Source, got {:?}",
        s.overlay
    );
    assert!(
        s.context_menu_items.is_empty(),
        "ContextMenu rows leaked under Source"
    );

    // Read Mode closes Source and Share.
    vcx.simulate_keystrokes("cmd-shift-r");
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "Read Mode must close Source"
    );
    vcx.simulate_keystrokes("cmd-shift-r");
    open_share(&mut vcx, handle);
    vcx.simulate_keystrokes("cmd-shift-r");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None, "Read Mode must close Share");
    assert!(!s.share_button_active);
}

/// 2. Wheeling over Palette, Shortcuts and Source scrolls the overlay only.
#[gpui::test]
fn slice3_overlay_scroll_isolation(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, &long_document());
    let center = point(px(640.0), px(380.0));

    let check = |vcx: &mut VisualTestContext, name: &str| {
        let before = snap(vcx, handle);
        let y0 = before
            .overlay_scroll_y
            .unwrap_or_else(|| panic!("{name}: open overlay must expose overlay_scroll_y"));
        scroll_at(vcx, center, -260.0);
        let after = snap(vcx, handle);
        let y1 = after
            .overlay_scroll_y
            .expect("overlay_scroll_y lost after wheel");
        assert!(
            (y1 - y0).abs() > 0.5,
            "{name}: overflowing overlay did not scroll ({y0} -> {y1})"
        );
        assert!(
            (after.editor_scroll_y - before.editor_scroll_y).abs() < 0.01,
            "{name}: overlay wheel moved editor_scroll_y ({} -> {})",
            before.editor_scroll_y,
            after.editor_scroll_y
        );
        after
    };

    vcx.simulate_keystrokes("cmd-p");
    check(&mut vcx, "Palette");
    vcx.simulate_keystrokes("escape");

    open_shortcuts(&mut vcx, handle);
    check(&mut vcx, "Shortcuts");
    vcx.simulate_keystrokes("escape");

    vcx.simulate_keystrokes("cmd-shift-e");
    let after = check(&mut vcx, "Source");
    assert_eq!(
        after.export_scroll_y, after.overlay_scroll_y,
        "Source must mirror its scroll on export_scroll_y"
    );
}

// ============================================================================
// Command Palette (`palette.ts`, audit 06/07)
// ============================================================================

/// 3. The Palette field keeps its edit chords and native app chords, and swallows the rest.
#[gpui::test]
fn slice3_palette_focus_trap_swallows_non_native_and_keeps_input_edit_chords(
    cx: &mut TestAppContext,
) {
    let body = "Morning sunlight hits the desk.";
    let (mut vcx, handle) = open(cx, body);
    let before = snap(&mut vcx, handle);

    vcx.simulate_keystrokes("cmd-p");
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::PaletteField);
    vcx.simulate_input("exp");
    assert_eq!(palette_query(&snap(&mut vcx, handle)), "exp");

    // Cmd+A selects all field text: typing replaces it.
    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_input("x");
    assert_eq!(
        palette_query(&snap(&mut vcx, handle)),
        "x",
        "Cmd+A must select the whole query"
    );
    // Cmd+Z undoes inside the field.
    vcx.simulate_keystrokes("cmd-z");
    assert_eq!(
        palette_query(&snap(&mut vcx, handle)),
        "exp",
        "Cmd+Z must undo inside the field"
    );
    // Ctrl+A / Ctrl+E move to line start / end.
    vcx.simulate_keystrokes("ctrl-a");
    vcx.simulate_input("k");
    assert_eq!(
        palette_query(&snap(&mut vcx, handle)),
        "kexp",
        "Ctrl+A must move to field start"
    );
    vcx.simulate_keystrokes("ctrl-e");
    vcx.simulate_input("s");
    assert_eq!(
        palette_query(&snap(&mut vcx, handle)),
        "kexps",
        "Ctrl+E must move to field end"
    );
    // Ctrl+W deletes the word before the caret.
    vcx.simulate_keystrokes("ctrl-w");
    assert_eq!(
        palette_query(&snap(&mut vcx, handle)),
        "",
        "Ctrl+W must delete the previous word"
    );
    vcx.simulate_input("exp");

    // Blocked: Cmd+S, Cmd+Shift+D/C, Cmd+K, Tab, Shift+Tab.
    vcx.simulate_keystrokes("cmd-s cmd-shift-d cmd-shift-c cmd-k tab shift-tab");
    let s = snap(&mut vcx, handle);
    assert_eq!(palette_query(&s), "exp", "blocked chords mutated the query");
    assert_eq!(
        s.focus,
        FocusTarget::PaletteField,
        "Tab/Shift+Tab must not move focus out of the field"
    );
    assert!(
        s.left_drawer.is_none() && s.right_drawer == RightDrawer::None,
        "drawer chord escaped Palette"
    );
    assert!(!s.lab.is_open(), "Cmd+K escaped Palette");
    assert_eq!(s.markdown, before.markdown);
    assert!(
        !effects(&mut vcx, handle).contains(&OutsideEffect::PromptSave),
        "Cmd+S escaped Palette"
    );

    // Native pass-through: Cmd+, opens the native Settings window over the Palette. (Cmd+Q/W/M/H
    // would quit, close or hide the hermetic window, so only Cmd+, is exercised.)
    vcx.simulate_keystrokes("cmd-,");
    assert!(
        vcx.update(|_, cx| test_support::settings_window(cx).is_some()),
        "native Cmd+, must pass through the Palette trap"
    );
}

/// 4. Closing the Palette (Esc or Cmd+P) restores the editor selection, or the sidebar field
/// focus and caret it came from (`palette.ts:101-171`).
#[gpui::test]
fn slice3_palette_restores_focus_and_selection_for_editor_and_sidebar_input(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk while the coffee cools.");

    // Editor selection: Esc and Cmd+P toggle-off.
    let selected = select_word_on_line0(&mut vcx, handle, 24.0);
    for close in ["escape", "cmd-p"] {
        vcx.simulate_keystrokes("cmd-p");
        vcx.simulate_input("a");
        assert_eq!(palette_query(&snap(&mut vcx, handle)), "a");
        vcx.simulate_keystrokes(close);
        let s = snap(&mut vcx, handle);
        assert_eq!(
            s.overlay,
            ActiveOverlay::None,
            "{close} must close the Palette"
        );
        assert_eq!(
            s.focus,
            FocusTarget::Editor,
            "{close}: focus must return to Editor"
        );
        assert_eq!(
            s.selection, selected.selection,
            "{close}: exact editor selection lost"
        );
    }

    // Alternatives row focus.
    vcx.simulate_keystrokes("cmd-shift-a");
    let alt = snap(&mut vcx, handle);
    assert!(
        matches!(alt.focus, FocusTarget::AlternativesRow(_)),
        "setup: Alternatives must focus a row"
    );
    vcx.simulate_keystrokes("cmd-p");
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::PaletteField);
    vcx.simulate_keystrokes("escape");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        alt.focus,
        "Palette must restore Alternatives row focus"
    );
    vcx.simulate_keystrokes("escape");

    // Overflow field focus and caret.
    vcx.simulate_keystrokes("cmd-shift-d");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    vcx.simulate_input("stash");
    vcx.simulate_keystrokes("left left");
    let field = snap(&mut vcx, handle);
    assert_eq!(field.focus, FocusTarget::OverflowField);
    for close in ["escape", "cmd-p"] {
        vcx.simulate_keystrokes("cmd-p");
        vcx.simulate_keystrokes(close);
        let s = snap(&mut vcx, handle);
        assert_eq!(
            s.focus,
            FocusTarget::OverflowField,
            "{close}: Overflow field focus not restored"
        );
    }
    vcx.simulate_input("X");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("staXsh"),
        "Overflow field caret must be restored where it was"
    );
}

/// 5. Down/Up and Ctrl+N/P/J/K skip disabled rows and wrap (`palette.ts:274-283, 404-416`).
#[gpui::test]
fn slice3_palette_nav_down_up_ctrl_n_p_j_k_skips_disabled_and_wraps(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    vcx.simulate_keystrokes("cmd-p");
    let s = snap(&mut vcx, handle);
    let enabled: Vec<usize> = (0..s.palette_rows.len())
        .filter(|&i| s.palette_rows[i].enabled)
        .collect();
    assert!(
        enabled.len() >= 3 && enabled.len() < s.palette_rows.len(),
        "setup: need enabled and disabled rows, got {} of {}",
        enabled.len(),
        s.palette_rows.len()
    );
    let last = *enabled.last().expect("enabled rows");
    assert_eq!(palette_selected(&s), enabled[0]);

    for (keys, expect) in [
        ("down", enabled[1]),
        ("ctrl-n", enabled[2]),
        ("up", enabled[1]),
        ("ctrl-p", enabled[0]),
        ("ctrl-k", last),
        ("ctrl-j", enabled[0]),
        ("up", last),
        ("down", enabled[0]),
    ] {
        vcx.simulate_keystrokes(keys);
        let s = snap(&mut vcx, handle);
        let got = palette_selected(&s);
        assert_eq!(got, expect, "{keys}: expected row {expect}, got {got}");
        assert!(
            s.palette_rows[got].enabled,
            "{keys}: landed on disabled row {got}"
        );
    }
    let s = snap(&mut vcx, handle);
    assert!(
        s.left_drawer.is_none() && s.right_drawer == RightDrawer::None,
        "nav chord leaked to globals"
    );
}

/// 6. Palette excludes Tab rows, sorts enabled first, shows one chord per row, and floats
/// recently run commands to the top (`palette.ts:32, 320, 341-355`).
#[gpui::test]
fn slice3_palette_excludes_tab_sorts_enabled_first_single_chords_and_recent_first(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    vcx.simulate_keystrokes("cmd-p");
    let s = snap(&mut vcx, handle);
    let names = labels(&s.palette_rows, |r| r.label.as_str());
    for excluded in ["Insert Tab", "Keep Focus on Shift+Tab", "Command Palette"] {
        assert!(
            !names.iter().any(|l| l == excluded),
            "Palette must exclude {excluded:?}"
        );
    }
    assert!(
        !s.palette_rows
            .windows(2)
            .any(|p| !p[0].enabled && p[1].enabled),
        "enabled rows must sort before disabled rows"
    );
    // Caret starts at the end of "desk.", where `word_at` resolves "desk", so
    // "Ghost or Revive" is the first enabled command in Writing.
    assert_eq!(names.first().map(String::as_str), Some("Ghost or Revive"));
    for (label, letter) in [("Bold", 'B'), ("Italic", 'I'), ("Save", 'S'), ("Undo", 'Z')] {
        let row = s
            .palette_rows
            .iter()
            .find(|r| r.label == label)
            .unwrap_or_else(|| panic!("{label} must be in the Palette"));
        assert_eq!(
            row.keys.matches(letter).count(),
            1,
            "{label} must show a single primary chord, got {:?}",
            row.keys
        );
    }
    vcx.simulate_keystrokes("escape");

    run_palette(&mut vcx, handle, "exp", "Export");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Source(_)
    ));
    vcx.simulate_keystrokes("escape");
    run_palette(
        &mut vcx,
        handle,
        "alternative marks",
        "Show Alternative Marks",
    );
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);

    vcx.simulate_keystrokes("cmd-p");
    let s = snap(&mut vcx, handle);
    let top = labels(&s.palette_rows[..2], |r| r.label.as_str());
    assert_eq!(
        top,
        ["Show Alternative Marks", "Export"],
        "recently run commands must lead, most recent first"
    );
}

/// 7. Query filtering, the empty state, and 150 ms in / 0 ms out motion (audit 07).
#[gpui::test]
fn slice3_palette_query_filtering_empty_state_and_motion_150ms_in_0ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    vcx.simulate_keystrokes("cmd-p");
    assert_motion(&mut vcx, handle, "Palette open", 150, |s| {
        s.overlay_motion.palette_animating
    });
    let all = snap(&mut vcx, handle).palette_rows.len();

    vcx.simulate_input("exp");
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.palette_rows.first().map(|r| r.label.as_str()),
        Some("Export")
    );
    assert!(s.palette_rows.len() < all, "query must narrow the list");

    vcx.simulate_keystrokes("ctrl-w");
    vcx.simulate_input("zqxjvw");
    let s = snap(&mut vcx, handle);
    assert_eq!(palette_query(&s), "zqxjvw");
    assert!(
        s.palette_rows.is_empty(),
        "gibberish must show the empty state, got {:?}",
        s.palette_rows
    );
    vcx.simulate_keystrokes("enter");
    assert!(
        matches!(snap(&mut vcx, handle).overlay, ActiveOverlay::Palette(_)),
        "Return on an empty list must do nothing"
    );

    vcx.simulate_keystrokes("escape");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert!(
        !s.overlay_motion.palette_animating,
        "Palette close must be instant"
    );
}

// ============================================================================
// Keyboard Shortcuts card (`cards.ts`, audit 08)
// ============================================================================

const GLOBAL_GROUP_ORDER: [&str; 8] = [
    "Writing",
    "Alternatives",
    "Review",
    "Overflow & Lens",
    "View",
    "File",
    "Window & App",
    "Other",
];

/// 8. Groups follow `GLOBAL_GROUP_ORDER`, Writing starts at `Ghost or Revive`, no Tab / Undo /
/// Redo in Writing, one chord per row. (The sans-serif header has no seam and is left to the
/// visual baseline.)
#[gpui::test]
fn slice3_shortcuts_card_groups_order_excludes_tab_and_single_chords(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    assert!(
        snap(&mut vcx, handle).shortcuts_rows.is_empty(),
        "rows must be empty while closed"
    );
    open_shortcuts(&mut vcx, handle);
    let rows = snap(&mut vcx, handle).shortcuts_rows;
    assert!(!rows.is_empty(), "open Shortcuts card must report rows");

    let mut groups: Vec<String> = Vec::new();
    for (g, _, _) in &rows {
        if groups.last() != Some(g) {
            assert!(!groups.contains(g), "group {g:?} rendered in two places");
            groups.push(g.clone());
        }
    }
    let rank = |g: &str| {
        GLOBAL_GROUP_ORDER
            .iter()
            .position(|o| o.eq_ignore_ascii_case(g))
            .unwrap_or(GLOBAL_GROUP_ORDER.len())
    };
    assert!(
        groups.windows(2).all(|p| rank(&p[0]) <= rank(&p[1])),
        "groups must follow GLOBAL_GROUP_ORDER, got {groups:?}"
    );
    assert!(
        groups[0].eq_ignore_ascii_case("Writing"),
        "first group must be WRITING, got {groups:?}"
    );

    let writing: Vec<&str> = rows
        .iter()
        .filter(|(g, _, _)| g.eq_ignore_ascii_case("Writing"))
        .map(|(_, l, _)| l.as_str())
        .collect();
    assert_eq!(
        writing.first(),
        Some(&"Ghost or Revive"),
        "WRITING must start at Ghost or Revive"
    );
    for banned in ["Insert Tab", "Keep Focus on Shift+Tab", "Undo", "Redo"] {
        assert!(
            !writing.contains(&banned),
            "WRITING must not list {banned:?}: {writing:?}"
        );
    }
    assert!(
        !rows
            .iter()
            .any(|(_, l, _)| l == "Insert Tab" || l == "Keep Focus on Shift+Tab"),
        "Shortcuts card must exclude Tab rows"
    );
    let bold = rows.iter().find(|(_, l, _)| l == "Bold").expect("Bold row");
    assert_eq!(
        bold.2.matches('B').count(),
        1,
        "Bold must show one chord, got {:?}",
        bold.2
    );
}

/// 9. Esc and a scrim click close the card and restore editor focus; 180 ms in / 0 ms out.
#[gpui::test]
fn slice3_shortcuts_card_esc_and_scrim_close_restore_editor_focus_and_180ms_in_0ms_out(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    let selected = select_word_on_line0(&mut vcx, handle, 24.0);

    open_shortcuts(&mut vcx, handle);
    assert_motion(&mut vcx, handle, "Shortcuts open", 180, |s| {
        s.overlay_motion.card_animating
    });
    assert_ne!(
        snap(&mut vcx, handle).focus,
        FocusTarget::Editor,
        "card must take focus"
    );
    vcx.simulate_keystrokes("escape");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert!(
        !s.overlay_motion.card_animating,
        "card close must be instant"
    );
    assert_eq!(s.focus, FocusTarget::Editor);
    assert_eq!(s.selection, selected.selection);

    open_shortcuts(&mut vcx, handle);
    click_at(&mut vcx, point(px(14.0), px(780.0)), 1, Modifiers::none());
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "scrim click must close the card"
    );
    assert!(!s.overlay_motion.card_animating);
    assert_eq!(s.focus, FocusTarget::Editor);
    assert_eq!(
        s.selection, selected.selection,
        "scrim click must not move the editor selection"
    );
}

// ============================================================================
// Export / Source overlay (`sourceview.ts`, audit 09)
// ============================================================================

/// 10. Stats read `"N words, M bytes"` (Markdown), `"N words, M chars"` (Plain), `"N words"`
/// (Rich), with en-US separators and ghosted text excluded.
#[gpui::test]
fn slice3_export_tabs_markdown_plain_rich_and_stats_format(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "# Hello world\n\nGhost keep this.");
    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    let md = s.export_stats.expect("Source must expose export_stats");
    assert!(
        md.starts_with("5 words, ") && md.ends_with(" bytes"),
        "Markdown stats: {md:?}"
    );
    vcx.simulate_keystrokes("escape");

    // Ghost the first word of the paragraph; it must leave the counts.
    let s = snap(&mut vcx, handle);
    click_at(&mut vcx, last_line_point(&s, 20.0), 2, Modifiers::none());
    vcx.simulate_keystrokes("cmd-/");
    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    let md = s.export_stats.clone().expect("export_stats");
    assert!(
        md.starts_with("4 words, ") && md.ends_with(" bytes"),
        "ghost text must be excluded: {md:?}"
    );
    assert!(matches!(&s.overlay, ActiveOverlay::Source(st) if st.format == ExportFormat::Markdown));

    click_control(&mut vcx, handle, "source.tab.plain");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(&s.overlay, ActiveOverlay::Source(st) if st.format == ExportFormat::PlainText)
    );
    let plain = s.export_stats.expect("export_stats");
    assert!(
        plain.starts_with("4 words, ") && plain.ends_with(" chars"),
        "Plain stats: {plain:?}"
    );

    click_control(&mut vcx, handle, "source.tab.rich");
    let s = snap(&mut vcx, handle);
    assert!(matches!(&s.overlay, ActiveOverlay::Source(st) if st.format == ExportFormat::RichText));
    assert_eq!(
        s.export_stats.as_deref(),
        Some("4 words"),
        "Rich stats are words only"
    );

    // en-US thousands separators on a 1,250-word document.
    let (mut vcx2, handle2) = open_window(cx, &n_paragraph_document(25), quiet_prefs());
    vcx2.simulate_keystrokes("cmd-shift-e");
    let big = snap(&mut vcx2, handle2).export_stats.expect("export_stats");
    let bytes = big
        .strip_prefix("1,250 words, ")
        .and_then(|r| r.strip_suffix(" bytes"))
        .unwrap_or_else(|| panic!("expected \"1,250 words, M bytes\", got {big:?}"));
    assert!(
        bytes.contains(','),
        "byte count must use en-US separators, got {big:?}"
    );
}

/// 11. Reopening Source returns to the last tab and scroll position (`sourceview.ts:341, 349`).
#[gpui::test]
fn slice3_export_remembers_last_tab_and_scroll_position_across_reopen(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, &long_document());
    vcx.simulate_keystrokes("cmd-shift-e");
    click_control(&mut vcx, handle, "source.tab.plain");
    let y0 = snap(&mut vcx, handle)
        .export_scroll_y
        .expect("export_scroll_y");
    scroll_at(&mut vcx, point(px(640.0), px(380.0)), -300.0);
    let y1 = snap(&mut vcx, handle)
        .export_scroll_y
        .expect("export_scroll_y");
    assert!(
        (y1 - y0).abs() > 0.5,
        "Source body must scroll ({y0} -> {y1})"
    );

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(closed.export_scroll_y.is_none() && closed.export_stats.is_none());

    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(&s.overlay, ActiveOverlay::Source(st) if st.format == ExportFormat::PlainText),
        "Source must reopen on the last tab, got {:?}",
        s.overlay
    );
    assert!(
        s.export_stats
            .as_deref()
            .is_some_and(|t| t.ends_with(" chars"))
    );
    let y2 = s.export_scroll_y.expect("export_scroll_y");
    assert!(
        (y2 - y1).abs() < 1.0,
        "Source must reopen at the last scroll position ({y1} vs {y2})"
    );

    // Switching tab by hand resets the scroll to the top.
    click_control(&mut vcx, handle, "source.tab.markdown");
    let y3 = snap(&mut vcx, handle)
        .export_scroll_y
        .expect("export_scroll_y");
    assert!(
        y3.abs() < 1.0,
        "a tab switch must start at the top, got {y3}"
    );
}

/// 12. Copy and Export record hermetic effects; Esc restores the caret; 180 ms in / 0 ms out.
#[gpui::test]
fn slice3_export_copy_and_export_record_hermetic_effects_and_esc_restores_caret_180ms_in_0ms_out(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "# Hello world\n\nKeep this line.");
    let s = snap(&mut vcx, handle);
    click_at(&mut vcx, last_line_point(&s, 40.0), 1, Modifiers::none());
    let caret = snap(&mut vcx, handle);
    assert!(
        caret.caret > 0,
        "setup: caret must sit inside the paragraph"
    );

    vcx.simulate_keystrokes("cmd-shift-e");
    assert_motion(&mut vcx, handle, "Source open", 180, |s| {
        s.overlay_motion.source_animating
    });
    assert!(
        effects(&mut vcx, handle).is_empty(),
        "opening Source must have no outside effects"
    );

    click_control(&mut vcx, handle, "source.copy");
    let fx = effects(&mut vcx, handle);
    match fx.as_slice() {
        [OutsideEffect::WriteClipboard(text)] => {
            assert!(
                text.contains("# Hello world") && text.contains("Keep this line."),
                "copied {text:?}"
            );
        }
        other => panic!("Copy must record exactly one WriteClipboard, got {other:?}"),
    }

    click_control(&mut vcx, handle, "source.export");
    click_control(&mut vcx, handle, "source.tab.plain");
    click_control(&mut vcx, handle, "source.export");
    let exports: Vec<OutsideEffect> = effects(&mut vcx, handle)
        .into_iter()
        .filter(|e| matches!(e, OutsideEffect::ExportFile { .. }))
        .collect();
    assert_eq!(
        exports,
        [
            OutsideEffect::ExportFile {
                ext: "md".into(),
                name: Some("Hello world".into())
            },
            OutsideEffect::ExportFile {
                ext: "txt".into(),
                name: Some("Hello world".into())
            },
        ],
        "Export must record ext per tab and the heading as suggested name"
    );
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Source(_)),
        "Export/Copy must keep Source open"
    );

    vcx.simulate_keystrokes("escape");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert!(
        !s.overlay_motion.source_animating,
        "Source close must be instant"
    );
    assert_eq!(s.focus, FocusTarget::Editor);
    assert_eq!(s.selection, caret.selection, "Esc must restore the caret");
    assert_eq!(s.markdown, caret.markdown);
}

// ============================================================================
// Share popover (`share.ts`, audit 10)
// ============================================================================

/// 13. Default prefs show only Twitter and Export…, item 0 lit, share chrome active; the
/// Threads/LinkedIn/Obsidian prefs reveal their rows.
#[gpui::test]
fn slice3_share_defaults_to_twitter_and_export_only_and_activates_share_chrome(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Calm notes from a morning run.");
    let s = snap(&mut vcx, handle);
    assert!(
        s.share_items.is_empty() && !s.share_button_active,
        "closed Share must report nothing"
    );

    open_share(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert_eq!(
        labels(&s.share_items, |r| r.label.as_str()),
        ["Twitter", "Export…"]
    );
    assert_eq!(
        labels(&s.share_items, |r| r.id.as_str()),
        ["twitter", "export"]
    );
    assert!(s.share_items.iter().all(|r| r.enabled));
    assert_eq!(share_selected(&s), 0, "item 0 must be highlighted on open");
    assert!(
        s.share_button_active,
        "Share chrome button must be active while open"
    );

    let (mut vcx2, handle2) = open_window(cx, "Calm notes from a morning run.", all_share_prefs());
    open_share(&mut vcx2, handle2);
    let s = snap(&mut vcx2, handle2);
    assert_eq!(
        labels(&s.share_items, |r| r.label.as_str()),
        ["Twitter", "Threads", "LinkedIn", "Obsidian", "Export…"]
    );
}

/// 14. An empty document disables the platforms but keeps Export enabled (`share.ts:263, 302`).
#[gpui::test]
fn slice3_share_empty_doc_disables_platforms_keeps_export_enabled(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_with_prefs(cx, "", all_share_prefs());
    open_share(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert_eq!(s.share_items.len(), 5);
    for row in &s.share_items {
        assert_eq!(
            row.enabled,
            row.id == "export",
            "row {:?} enabled = {}",
            row.id,
            row.enabled
        );
    }
    vcx.simulate_keystrokes("escape");

    // Control: text enables the platforms.
    vcx.simulate_input("Calm");
    open_share(&mut vcx, handle);
    assert!(snap(&mut vcx, handle).share_items.iter().all(|r| r.enabled));
}

/// 15. ArrowUp/Down wrap, Home/End, Enter/Space invoke, Esc closes (`share.ts:360-414`).
#[gpui::test]
fn slice3_share_keyboard_nav_up_down_home_end_wrap_enter_space_and_esc(cx: &mut TestAppContext) {
    let (mut vcx, handle) =
        open_with_prefs(cx, "Calm notes from a morning run.", all_share_prefs());
    open_share(&mut vcx, handle);
    for (key, expect) in [
        ("down", 1),
        ("up", 0),
        ("up", 4),
        ("down", 0),
        ("end", 4),
        ("home", 0),
    ] {
        vcx.simulate_keystrokes(key);
        assert_eq!(share_selected(&snap(&mut vcx, handle)), expect, "{key}");
    }

    vcx.simulate_keystrokes("enter");
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "Enter must invoke and close"
    );
    match effects(&mut vcx, handle).as_slice() {
        [OutsideEffect::OpenUrl(url)] => {
            assert!(url.starts_with("https://x.com/intent/post?text=Calm"))
        }
        other => panic!("Enter on Twitter must record one OpenUrl, got {other:?}"),
    }

    open_share(&mut vcx, handle);
    vcx.simulate_keystrokes("end space");
    assert!(
        matches!(snap(&mut vcx, handle).overlay, ActiveOverlay::Source(_)),
        "Space on Export… must open the Source overlay"
    );
    vcx.simulate_keystrokes("escape");

    open_share(&mut vcx, handle);
    vcx.simulate_keystrokes("escape");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert_eq!(s.focus, FocusTarget::Editor);
    assert_eq!(
        effects(&mut vcx, handle).len(),
        1,
        "Esc must not invoke anything"
    );
}

/// 16. Drafts exceeding 2,000 encoded URL bytes (and <= 25,000 weighted chars, e.g. 7,000 chars)
/// keep Twitter enabled with the subtle right-aligned `"Copy & open X · ⌘V"` handoff hint;
/// clicking Twitter copies the text, opens `https://x.com/compose/post`, fires the macOS
/// notification effect, and shows a calm brief info note (NOT a 10 s error note).
#[gpui::test]
fn slice3_share_long_post_stays_clickable_and_copies_then_opens_x(cx: &mut TestAppContext) {
    // 1,400 words (~6,999 chars, ~9,800 encoded URL bytes) exceeds the verified 2,000-byte
    // URL cap while staying well within X's 25,000-char limit.
    let body = vec!["calm"; 1_400].join(" ");
    assert!(body.chars().count() > 6_800 && body.chars().count() <= 25_000);
    let mut prefs = quiet_prefs();
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let (mut vcx, handle) = open_window(cx, &body, prefs);
    open_share(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert_eq!(
        labels(&s.share_items, |r| r.id.as_str()),
        ["twitter", "export"]
    );
    assert_eq!(s.share_items[0].label, "Twitter");
    assert!(
        s.share_items[0].enabled,
        "Twitter must stay clickable regardless of document length"
    );
    assert_eq!(
        s.share_items[0].detail.as_deref(),
        Some("Copy & open X \u{b7} \u{2318}V"),
        "Share popover must show subtle handoff hint when CopyThenOpen applies"
    );
    assert!(
        !s.share_items[0]
            .detail
            .as_deref()
            .unwrap_or_default()
            .to_lowercase()
            .contains("premium")
    );
    assert_eq!(s.share_items[1].label, "Export…");
    assert!(s.share_items[1].enabled, "Export… must stay enabled");
    assert_eq!(share_selected(&s), 0, "Twitter row selected by default");

    // Clicking Twitter copies full text to clipboard, opens `https://x.com/compose/post`,
    // and dispatches the macOS notification banner effect.
    click_control(&mut vcx, handle, "share.row.twitter");
    let after = snap(&mut vcx, handle);
    assert_eq!(after.overlay, ActiveOverlay::None);
    match effects(&mut vcx, handle).as_slice() {
        [
            OutsideEffect::WriteClipboard(copied),
            OutsideEffect::OpenUrl(url),
            OutsideEffect::Notify {
                title,
                subtitle,
                body: notify_body,
            },
        ] => {
            assert_eq!(copied, &body);
            assert_eq!(url, "https://x.com/compose/post");
            assert_eq!(title, "Thoughtbox");
            assert_eq!(subtitle, "Copied for X");
            assert_eq!(notify_body, "Press \u{2318}V to paste into the composer.");
            assert!(!subtitle.to_lowercase().contains("premium"));
            assert!(!notify_body.to_lowercase().contains("premium"));
            assert!(!notify_body.contains('\u{2014}'));
        }
        other => panic!(
            "expected WriteClipboard + OpenUrl(https://x.com/compose/post) + Notify over 2,000 encoded bytes, got {other:?}"
        ),
    }

    // Notice uses calm non-error copy with BRIEF_NOTE_TTL (3 s), NOT ERROR_NOTE_TTL (10 s).
    let msg = after
        .status_message
        .as_deref()
        .expect("expected calm clipboard notice after CopyThenOpen");
    assert_eq!(msg, "Copied to clipboard. Press ⌘V to paste.");
    assert!(!msg.to_lowercase().contains("too long"));
    assert!(!msg.to_lowercase().contains("premium"));
    assert!(!msg.contains('\u{2014}'));
    assert_eq!(after.chrome.tooltip_text.as_deref(), Some(msg));

    advance_ms(&mut vcx, 3_200);
    let settled = snap(&mut vcx, handle);
    assert_eq!(
        settled.status_message, None,
        "CopyThenOpen notice must auto-clear at BRIEF_NOTE_TTL (3 s), not linger as an error note"
    );
    assert_eq!(
        settled.chrome.tooltip_text, None,
        "CopyThenOpen chrome tooltip must auto-clear at BRIEF_NOTE_TTL (3 s)"
    );
}

/// 16b. Short and medium English posts (300, 500, and 1,200 chars) open a full prefilled
/// `https://x.com/intent/post?text=...` URL directly under the verified 2,000-byte guard.
#[gpui::test]
fn slice3_share_prefills_english_posts_within_safe_intent_url_cap(cx: &mut TestAppContext) {
    let make_prose = |len: usize| -> String {
        let sentence = "Calm notes from a morning run by the river, thinking clearly. ";
        let mut out = String::with_capacity(len);
        while out.len() < len {
            let need = len - out.len();
            if need >= sentence.len() {
                out.push_str(sentence);
            } else {
                out.push_str(&sentence[..need]);
            }
        }
        out
    };

    cx.update(app::init);
    for len in [300, 500, 1_200] {
        let body = make_prose(len);
        let (mut vcx, handle) = open_window(cx, &body, quiet_prefs());
        open_share(&mut vcx, handle);
        let s = snap(&mut vcx, handle);
        assert_eq!(
            labels(&s.share_items, |r| r.label.as_str()),
            ["Twitter", "Export…"]
        );
        assert!(s.share_items[0].enabled);
        assert_eq!(s.share_items[0].detail, None);

        click_control(&mut vcx, handle, "share.row.twitter");
        match effects(&mut vcx, handle).as_slice() {
            [OutsideEffect::OpenUrl(url)] => {
                assert!(
                    url.starts_with("https://x.com/intent/post?text=Calm"),
                    "{len}-char English post must open prefilled X intent URL, got {url:?}"
                );
                assert!(
                    url.len() <= 2_000,
                    "{len}-char post URL must stay within 2,000-byte guard, got {}",
                    url.len()
                );
                assert!(
                    url.len() > len,
                    "{len}-char post URL must carry full prefilled ?text=, got len {}",
                    url.len()
                );
            }
            other => panic!(
                "expected single OpenUrl with prefilled ?text= for {len}-char post, got {other:?}"
            ),
        }
    }
}

/// 16c. Posts over 25,000 chars STILL keep Twitter clickable with no passive `"Too long"` label
/// in the Share popover or Command Palette; length is checked only on press and shows a calm
/// `"Too long to share on X"` message without mentioning Premium or triggering side effects.
#[gpui::test]
fn slice3_share_over_25000_chars_checks_only_on_press_without_premium_copy(
    cx: &mut TestAppContext,
) {
    let body = "Calm ".repeat(5_100);
    assert!(body.chars().count() > 25_000);

    let mut prefs = quiet_prefs();
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let (mut vcx, handle) = open_window(cx, &body, prefs);
    open_share(&mut vcx, handle);
    let s = snap(&mut vcx, handle);
    assert_eq!(
        labels(&s.share_items, |r| r.id.as_str()),
        ["twitter", "export"]
    );
    assert_eq!(s.share_items[0].label, "Twitter");
    assert!(
        s.share_items[0].enabled,
        "Twitter must remain clickable even above 25,000 chars"
    );
    assert_eq!(
        s.share_items[0].detail, None,
        "must not show passive Too long label before pressing"
    );

    // Command Palette also keeps `Post to Twitter` clickable.
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Post to Twitter");
    let pal = snap(&mut vcx, handle);
    let post_row = pal
        .palette_rows
        .iter()
        .find(|r| r.command == "post")
        .expect("Post to Twitter row must exist in palette");
    assert!(
        post_row.enabled,
        "Post to Twitter must stay enabled in Command Palette"
    );
    vcx.simulate_keystrokes("escape");

    // Clicking Twitter in the Share popover checks the 25,000-char limit and shows Too long.
    open_share(&mut vcx, handle);
    click_control(&mut vcx, handle, "share.row.twitter");
    assert!(
        effects(&mut vcx, handle).is_empty(),
        "pressing Twitter above 25,000 chars must not open X or mutate clipboard"
    );
    let after = snap(&mut vcx, handle);
    let msg = after
        .status_message
        .as_deref()
        .expect("expected Too long status message after pressing Twitter");
    assert!(
        msg.starts_with("Too long to share on X ("),
        "expected Too long to share on X message, got {msg:?}"
    );
    assert!(
        !msg.to_lowercase().contains("premium"),
        "status message must never mention Premium: {msg:?}"
    );
}

/// 17. Share popover motion: 160 ms in, 140 ms out (`popovers.css:76-88`).
#[gpui::test]
fn slice3_share_motion_160ms_in_140ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Calm notes from a morning run.");
    open_share(&mut vcx, handle);
    assert_motion(&mut vcx, handle, "Share open", 160, |s| {
        s.overlay_motion.share_animating
    });
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);
    assert_motion(&mut vcx, handle, "Share close", 140, |s| {
        s.overlay_motion.share_animating
    });
}

// ============================================================================
// Link popover (`links.ts`, audit 13)
// ============================================================================

const LINKED: &str = "[example](https://example.com) is the site we use.";

/// 18. Cmd+L on a link prefills and selects the URL, shows Save and Remove, and anchors below
/// the link with no input/Save overlap.
#[gpui::test]
fn slice3_link_cmd_l_on_existing_link_prefills_url_and_anchors_without_overlap(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, LINKED);
    select_word_on_line0(&mut vcx, handle, 20.0);
    vcx.simulate_keystrokes("cmd-l");
    let s = snap(&mut vcx, handle);
    let url = "https://example.com";
    match &s.overlay {
        ActiveOverlay::Link(st) => {
            assert_eq!(st.url, url);
            assert!(st.has_existing_link);
            assert!(st.error.is_none());
        }
        other => panic!("Cmd+L on a link must open the Link popover, got {other:?}"),
    }
    assert_eq!(s.focus, FocusTarget::LinkField);
    assert_eq!(
        s.link_input_selection,
        Some(0..url.len()),
        "prefilled URL must be selected"
    );
    control(&s, "link.save");
    control(&s, "link.remove");

    let g = s
        .link_popover_geometry
        .expect("open Link must expose geometry");
    assert!(
        g.anchor.size.width > px(0.0),
        "anchor must be the link rect"
    );
    assert!(
        g.popover.top() >= g.anchor.bottom(),
        "popover must sit below the link: {g:?}"
    );
    assert!(
        g.input.right() <= g.save_btn.left(),
        "input overlaps Save: {g:?}"
    );
    for (name, b) in [("input", g.input), ("save", g.save_btn)] {
        assert!(
            b.left() >= g.popover.left()
                && b.right() <= g.popover.right()
                && b.top() >= g.popover.top()
                && b.bottom() <= g.popover.bottom(),
            "{name} is clipped by the popover: {g:?}"
        );
    }
}

/// 19. Submit normalises bare domains, shows an error for invalid input, and blank on an
/// existing link removes it (`links.ts:116-142`).
#[gpui::test]
fn slice3_link_submit_normalizes_bare_domain_invalid_shows_error_and_empty_removes(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Website is where we post.");
    select_word_on_line0(&mut vcx, handle, 20.0);

    vcx.simulate_keystrokes("cmd-l");
    vcx.simulate_input("not a url");
    vcx.simulate_keystrokes("enter");
    let s = snap(&mut vcx, handle);
    match &s.overlay {
        ActiveOverlay::Link(st) => assert!(st.error.is_some(), "invalid URL must show an error"),
        other => panic!("invalid URL must keep the popover open, got {other:?}"),
    }
    assert!(!s.markdown.contains("]("), "invalid URL must not link");

    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_input("example.com");
    vcx.simulate_keystrokes("enter");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert!(
        s.markdown.contains("[Website](https://example.com)"),
        "bare domain must normalise to https, got {:?}",
        s.markdown
    );
    assert_eq!(s.focus, FocusTarget::Editor);

    vcx.simulate_keystrokes("cmd-l");
    assert!(
        matches!(&snap(&mut vcx, handle).overlay, ActiveOverlay::Link(st) if st.has_existing_link)
    );
    vcx.simulate_keystrokes("cmd-a backspace enter");
    let s = snap(&mut vcx, handle);
    assert_eq!(s.overlay, ActiveOverlay::None);
    assert_eq!(
        s.markdown, "Website is where we post.",
        "blank submit must remove the link"
    );
}

/// 20. Cmd+Backspace removes the link; Esc and Cmd+L close and restore the selection
/// (`links.ts:235-263`).
#[gpui::test]
fn slice3_link_cmd_backspace_removes_and_esc_or_cmd_l_restores_selection(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, LINKED);
    let selected = select_word_on_line0(&mut vcx, handle, 20.0);

    for close in ["escape", "cmd-l"] {
        vcx.simulate_keystrokes("cmd-l");
        assert!(matches!(
            snap(&mut vcx, handle).overlay,
            ActiveOverlay::Link(_)
        ));
        vcx.simulate_keystrokes(close);
        let s = snap(&mut vcx, handle);
        assert_eq!(s.overlay, ActiveOverlay::None, "{close} must close Link");
        assert_eq!(
            s.focus,
            FocusTarget::Editor,
            "{close}: focus must return to the editor"
        );
        assert_eq!(
            s.selection, selected.selection,
            "{close}: selection not restored"
        );
        assert_eq!(s.markdown, LINKED, "{close} must not change the document");
    }

    vcx.simulate_keystrokes("cmd-l cmd-backspace");
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "Cmd+Backspace must close Link"
    );
    assert_eq!(
        s.markdown, "example is the site we use.",
        "Cmd+Backspace must remove the link"
    );
}

/// 21. A valid URL on the clipboard links the selection without opening the popover
/// (`links.ts:199-205`).
#[gpui::test]
fn slice3_link_clipboard_url_auto_attaches_without_opening_popover(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, "Website is where we post.");

    // Control: non-URL clipboard text opens the popover.
    set_clipboard(&mut vcx, handle, "just some words");
    select_word_on_line0(&mut vcx, handle, 20.0);
    vcx.simulate_keystrokes("cmd-l");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Link(_)
    ));
    vcx.simulate_keystrokes("escape");

    set_clipboard(&mut vcx, handle, "https://example.com/post");
    vcx.simulate_keystrokes("cmd-l");
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "clipboard URL must not open the popover"
    );
    assert!(
        s.markdown.contains("[Website](https://example.com/post)"),
        "clipboard URL must link the selection, got {:?}",
        s.markdown
    );
    assert!(
        !effects(&mut vcx, handle)
            .iter()
            .any(|e| matches!(e, OutsideEffect::WriteClipboard(_))),
        "reading the clipboard must not write it"
    );
}

/// 22. Link popover motion: 150 ms in, 130 ms out (`popovers.css:177-193`).
#[gpui::test]
fn slice3_link_motion_150ms_in_130ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, LINKED);
    select_word_on_line0(&mut vcx, handle, 20.0);
    vcx.simulate_keystrokes("cmd-l");
    assert_motion(&mut vcx, handle, "Link open", 150, |s| {
        s.overlay_motion.link_animating
    });
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);
    assert_motion(&mut vcx, handle, "Link close", 130, |s| {
        s.overlay_motion.link_animating
    });
}

// ============================================================================
// Context menu (`contextmenu.ts`, live Finding #1)
// ============================================================================

const MENU_BODY: &str = "Morning sunlight hits the desk while the coffee cools.";

/// 23. Word vs selection labels, Ghost vs Revive, and no menu in Read Mode
/// (`contextmenu.ts:47-60, 123`).
#[gpui::test]
fn slice3_context_menu_word_vs_selection_labels_ghost_revive_and_read_mode_suppression(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, MENU_BODY);
    let s = snap(&mut vcx, handle);
    assert!(s.context_menu_items.is_empty());

    right_click_at(&mut vcx, line_point(&s, 0, 115.0));
    let m = snap(&mut vcx, handle).context_menu_items;
    assert_eq!(
        labels(&m, |r| r.label.as_str()),
        [
            "Alternatives for “sunlight”",
            "AI Alternatives for “sunlight”",
            "Ghost",
            "Stash in Overflow"
        ]
    );
    assert!(
        m.iter().all(|r| r.enabled),
        "word target must enable every item: {m:?}"
    );
    assert!(
        m[2].keys.contains('/'),
        "Ghost row must show its chord, got {:?}",
        m[2].keys
    );
    vcx.simulate_keystrokes("escape");

    click_at(&mut vcx, line_point(&s, 0, 95.0), 1, Modifiers::none());
    click_at(&mut vcx, line_point(&s, 0, 420.0), 1, Modifiers::shift());
    right_click_at(&mut vcx, line_point(&s, 0, 220.0));
    let m = snap(&mut vcx, handle).context_menu_items;
    assert_eq!(m[0].label, "Alternatives for selection");
    assert_eq!(m[1].label, "AI Alternatives for selection");
    vcx.simulate_keystrokes("escape");

    click_at(&mut vcx, line_point(&s, 0, 24.0), 2, Modifiers::none());
    vcx.simulate_keystrokes("cmd-/");
    right_click_at(&mut vcx, line_point(&s, 0, 24.0));
    let m = snap(&mut vcx, handle).context_menu_items;
    assert_eq!(
        m.get(2).map(|r| r.label.as_str()),
        Some("Revive"),
        "ghosted span must offer Revive: {m:?}"
    );
    assert!(m[2].enabled);
    vcx.simulate_keystrokes("escape");

    vcx.simulate_keystrokes("cmd-shift-r");
    let s = snap(&mut vcx, handle);
    right_click_at(&mut vcx, line_point(&s, 0, 115.0));
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "Read Mode must suppress the context menu"
    );
    assert!(s.context_menu_items.is_empty());
}

/// 24. Arrows skip disabled rows and wrap, Return activates, any other key closes and passes
/// through, 140 ms in / 0 ms out (`contextmenu.ts:157-181`).
#[gpui::test]
fn slice3_context_menu_keyboard_nav_wrap_return_activates_other_key_closes_and_140ms_in_0ms_out(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, MENU_BODY);
    let s = snap(&mut vcx, handle);
    let word = line_point(&s, 0, 115.0);

    right_click_at(&mut vcx, word);
    assert_motion(&mut vcx, handle, "ContextMenu open", 140, |s| {
        s.overlay_motion.menu_animating
    });
    for (key, expect) in [
        ("down", 1),
        ("up", 0),
        ("up", 3),
        ("down", 0),
        ("down", 1),
        ("down", 2),
    ] {
        vcx.simulate_keystrokes(key);
        assert_eq!(menu_selected(&snap(&mut vcx, handle)), expect, "{key}");
    }
    vcx.simulate_keystrokes("enter");
    let s = snap(&mut vcx, handle);
    assert_eq!(
        s.overlay,
        ActiveOverlay::None,
        "Return must activate and close"
    );
    assert!(
        !s.overlay_motion.menu_animating,
        "menu close must be instant"
    );
    // `markdown` drops ghost runs, so the re-opened menu offering Revive proves the ghost.
    right_click_at(&mut vcx, word);
    assert_eq!(
        snap(&mut vcx, handle).context_menu_items[2].label,
        "Revive",
        "Return on Ghost must ghost the word"
    );
    vcx.simulate_keystrokes("escape");

    // Disabled rows are skipped: after trailing spaces there is no word target (right after
    // "cools." `word_at` still walks back over the period to the word).
    let end = line_point(&s, 0, 900.0);
    click_at(&mut vcx, end, 1, Modifiers::none());
    vcx.simulate_keystrokes("space space");
    right_click_at(&mut vcx, end);
    let s = snap(&mut vcx, handle);
    let enabled: Vec<usize> = (0..s.context_menu_items.len())
        .filter(|&i| s.context_menu_items[i].enabled)
        .collect();
    assert!(
        !enabled.is_empty() && enabled.len() < s.context_menu_items.len(),
        "setup: menu past the line end must mix enabled and disabled rows, got {:?}",
        s.context_menu_items
    );
    let mut at = menu_selected(&s);
    for step in 0..enabled.len() * 2 {
        vcx.simulate_keystrokes("down");
        let next = menu_selected(&snap(&mut vcx, handle));
        assert!(
            s.context_menu_items[next].enabled,
            "step {step}: Down landed on disabled row {next}"
        );
        let pos = enabled.iter().position(|&i| i == at);
        let expect = enabled[pos.map_or(0, |p| (p + 1) % enabled.len())];
        assert_eq!(
            next, expect,
            "step {step}: Down must move to the next enabled row and wrap"
        );
        at = next;
    }
    vcx.simulate_keystrokes("escape");

    // Any other key closes the menu and passes through to the global keymap.
    right_click_at(&mut vcx, word);
    vcx.simulate_keystrokes("cmd-shift-e");
    let s = snap(&mut vcx, handle);
    assert!(
        matches!(s.overlay, ActiveOverlay::Source(_)),
        "other keys must close the menu and pass through, got {:?}",
        s.overlay
    );
    assert!(s.context_menu_items.is_empty());
}

/// 25. Long target labels (e.g. a multi-word variant group) truncate cleanly to a single line
/// with ellipsis and compact shortcut glyphs, and right-clicking another word while the menu
/// is already open repositions the menu in one click (`contextmenu.ts:122-152`).
#[gpui::test]
fn slice3_context_menu_long_target_truncates_single_line_and_second_right_click_retargets(
    cx: &mut TestAppContext,
) {
    let md = concat!(
        "Say it more than one way.\n\n",
        "Line two.\n\nLine three.\n\nLine four.\n\nLine five.\n\n",
        "Morning sunlight warms the desk.\n\n",
        "<!-- write_on {\"version\":1,\"html\":\"<p><span data-vid=\\\"t1tle01\\\">Say it more than one way.</span></p><p>Line two.</p><p>Line three.</p><p>Line four.</p><p>Line five.</p><p>Morning sunlight warms the desk.</p>\",\"groups\":{\"t1tle01\":{\"scope\":\"sentence\",\"active\":0,\"variants\":[\"Say it more than one way.\",\"Write it more than one way.\"]}}} -->",
    );
    let (mut vcx, handle) = open(cx, md);
    let s = snap(&mut vcx, handle);

    right_click_at(&mut vcx, line_point(&s, 0, 50.0));
    let m = snap(&mut vcx, handle).context_menu_items;
    assert_eq!(m.len(), 4);
    for idx in [0, 1] {
        let label = &m[idx].label;
        assert!(
            !label.contains('\n'),
            "context menu label must be single-line: {label:?}"
        );
        assert!(
            label.contains('…') && label.ends_with('”'),
            "long target must truncate with ellipsis inside curly quotes: {label:?}"
        );
        assert!(
            label.chars().count() <= 38,
            "truncated row label must fit single-line budget (<= 38 chars), got {} chars: {label:?}",
            label.chars().count()
        );
        assert!(
            !m[idx].keys.contains('+'),
            "context menu shortcut must use compact macOS glyphs, got {:?}",
            m[idx].keys
        );
    }

    // Right-clicking another word outside the open menu must immediately retarget the menu
    // instead of being swallowed by a full-window scrim.
    let target_line = s
        .visible_lines
        .len()
        .checked_sub(1)
        .expect("sunlight line laid out");
    right_click_at(&mut vcx, line_point(&s, target_line, 115.0));
    let m2 = snap(&mut vcx, handle).context_menu_items;
    assert_eq!(
        m2[0].label, "Alternatives for “sunlight”",
        "second right-click must retarget ContextMenu directly: {m2:?}"
    );
}

/// 26. Hovering ContextMenu rows updates the active selection highlight under the pointer,
/// keyboard navigation continues smoothly from the hovered row, and clicking row 1
/// (`AI Alternatives for selection`) immediately opens the Alternatives sidebar in AskingAi.
#[gpui::test]
fn slice3_context_menu_hover_tracks_pointer_and_clicks_ai_alternatives(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open(cx, MENU_BODY);
    let s = snap(&mut vcx, handle);

    // Select a multi-word range and right-click inside it so row 1 is "AI Alternatives for selection".
    click_at(&mut vcx, line_point(&s, 0, 95.0), 1, Modifiers::none());
    click_at(&mut vcx, line_point(&s, 0, 420.0), 1, Modifiers::shift());
    right_click_at(&mut vcx, line_point(&s, 0, 220.0));

    let opened = snap(&mut vcx, handle);
    assert_eq!(menu_selected(&opened), 0);
    assert_eq!(
        opened.context_menu_items[1].label,
        "AI Alternatives for selection"
    );
    let ai_row_bounds = control(&opened, "context.ai-alternatives");

    // Moving the pointer over row 1 must immediately move `selected` to row 1.
    vcx.simulate_event(MouseMoveEvent {
        position: ai_row_bounds.center(),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    vcx.run_until_parked();
    assert_eq!(
        menu_selected(&snap(&mut vcx, handle)),
        1,
        "hovering row 1 ('AI Alternatives for selection') must update selected to 1"
    );

    // Keyboard Down from hovered row 1 must continue smoothly to row 2 ('Ghost').
    vcx.simulate_keystrokes("down");
    assert_eq!(
        menu_selected(&snap(&mut vcx, handle)),
        2,
        "Down arrow after hover must continue from hovered row 1 to row 2"
    );

    // Moving slightly inside row 1 returns highlight back to row 1, then clicking triggers it.
    let nudged = point(ai_row_bounds.center().x + px(4.0), ai_row_bounds.center().y);
    vcx.simulate_event(MouseMoveEvent {
        position: nudged,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    vcx.run_until_parked();
    assert_eq!(menu_selected(&snap(&mut vcx, handle)), 1);

    click_at(&mut vcx, nudged, 1, Modifiers::none());
    let after = snap(&mut vcx, handle);
    assert_eq!(
        after.overlay,
        ActiveOverlay::None,
        "clicking row 1 must close the ContextMenu"
    );
    let alt = after.left_drawer.as_ref().expect(
        "clicking 'AI Alternatives for selection' must open Alternatives sidebar immediately",
    );
    assert_eq!(
        alt.phase,
        thoughtbox::state::AltPanelPhase::AskingAi,
        "sidebar must enter AskingAi immediately before AI resolves"
    );
    assert!(
        effects(&mut vcx, handle)
            .iter()
            .any(|e| matches!(e, OutsideEffect::AiRequest(_))),
        "clicking 'AI Alternatives for selection' must dispatch OutsideEffect::AiRequest"
    );
}

/// 27. Sub-word selections cannot be ghosted: ContextMenu (`can_ghost == false`), Command Palette
/// (`enabled == false`), and `Ctrl+/` are all disabled for partial words, while whole-word
/// selections enable ghosting and sub-word selections inside ghosted text still revive.
#[gpui::test]
fn slice3_ghost_disallows_subword_selection_in_context_menu_palette_and_shortcut(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Morning sunlight hits the desk.");
    let s = snap(&mut vcx, handle);

    // Move caret to start of "Morning" and select the sub-word prefix "Mor" (0..3).
    click_at(&mut vcx, line_point(&s, 0, 2.0), 1, Modifiers::none());
    vcx.simulate_keystrokes("cmd-left shift-right shift-right shift-right");
    let sub = snap(&mut vcx, handle);
    assert_eq!(
        sub.selection,
        0..3,
        "setup: expected sub-word selection 0..3 ('Mor'), got {:?}",
        sub.selection
    );

    // Right-clicking inside the sub-word selection must keep the selection and disable Ghost.
    right_click_at(&mut vcx, line_point(&sub, 0, 10.0));
    let opened = snap(&mut vcx, handle);
    match &opened.overlay {
        ActiveOverlay::ContextMenu { menu, .. } => {
            assert!(
                !menu.can_ghost,
                "ContextMenu can_ghost must be false for sub-word selection"
            );
            assert!(!menu.is_ghosted);
        }
        other => panic!("expected ContextMenu, got {other:?}"),
    }
    assert_eq!(opened.context_menu_items[2].label, "Ghost");
    assert!(
        !opened.context_menu_items[2].enabled,
        "Ghost row must be disabled for sub-word selection: {:?}",
        opened.context_menu_items
    );
    vcx.simulate_keystrokes("escape");

    // Command Palette must also disable "Ghost or Revive" for the sub-word selection.
    vcx.simulate_keystrokes("cmd-p");
    let pal = snap(&mut vcx, handle);
    let ghost_row = pal
        .palette_rows
        .iter()
        .find(|r| r.command == "ghost")
        .expect("palette must list ghost command");
    assert!(
        !ghost_row.enabled,
        "Palette 'Ghost or Revive' must be disabled for sub-word selection: {ghost_row:?}"
    );
    vcx.simulate_keystrokes("escape");

    // Ctrl+/ on the sub-word selection must be a no-op (nothing ghosted; Export still counts 5 words).
    vcx.simulate_keystrokes("cmd-/");
    let after_ctrl_slash = snap(&mut vcx, handle);
    assert_eq!(after_ctrl_slash.selection, 0..3);
    right_click_at(&mut vcx, line_point(&after_ctrl_slash, 0, 10.0));
    let still_unghosted = snap(&mut vcx, handle);
    assert_eq!(still_unghosted.context_menu_items[2].label, "Ghost");
    assert!(!still_unghosted.context_menu_items[2].enabled);
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("cmd-shift-e");
    assert!(
        snap(&mut vcx, handle)
            .export_stats
            .as_deref()
            .is_some_and(|s| s.starts_with("5 words, ")),
        "Ctrl+/ on a sub-word selection must not drop any words from export"
    );
    vcx.simulate_keystrokes("escape");

    // Selecting the whole word "Morning" (0..7) must enable Ghost in ContextMenu, Palette, and Ctrl+/.
    vcx.simulate_keystrokes("shift-right shift-right shift-right shift-right");
    let full = snap(&mut vcx, handle);
    assert_eq!(
        full.selection,
        0..7,
        "setup: expected whole-word selection 0..7 ('Morning'), got {:?}",
        full.selection
    );

    right_click_at(&mut vcx, line_point(&full, 0, 20.0));
    let opened_full = snap(&mut vcx, handle);
    match &opened_full.overlay {
        ActiveOverlay::ContextMenu { menu, .. } => {
            assert!(
                menu.can_ghost,
                "ContextMenu can_ghost must be true for whole-word selection"
            );
            assert!(!menu.is_ghosted);
        }
        other => panic!("expected ContextMenu, got {other:?}"),
    }
    assert!(opened_full.context_menu_items[2].enabled);
    vcx.simulate_keystrokes("escape");

    vcx.simulate_keystrokes("cmd-p");
    let pal_full = snap(&mut vcx, handle);
    let ghost_row = pal_full
        .palette_rows
        .iter()
        .find(|r| r.command == "ghost")
        .expect("palette must list ghost command");
    assert!(
        ghost_row.enabled,
        "Palette 'Ghost or Revive' must be enabled for whole-word selection"
    );
    vcx.simulate_keystrokes("escape");

    // Ctrl+/ now ghosts "Morning" (Export drops from 5 words to 4 words).
    vcx.simulate_keystrokes("cmd-/");
    vcx.simulate_keystrokes("cmd-shift-e");
    assert!(
        snap(&mut vcx, handle)
            .export_stats
            .as_deref()
            .is_some_and(|s| s.starts_with("4 words, ")),
        "Ctrl+/ on whole word must ghost 'Morning'"
    );
    vcx.simulate_keystrokes("escape");

    // Narrowing back to a sub-word selection ('Mor', 0..3) inside the ghosted word still allows Revive.
    vcx.simulate_keystrokes("cmd-left shift-right shift-right shift-right");
    let sub_ghost = snap(&mut vcx, handle);
    assert_eq!(sub_ghost.selection, 0..3);
    right_click_at(&mut vcx, line_point(&sub_ghost, 0, 10.0));
    let opened_revive = snap(&mut vcx, handle);
    match &opened_revive.overlay {
        ActiveOverlay::ContextMenu { menu, .. } => {
            assert!(
                menu.can_ghost && menu.is_ghosted,
                "Revive must remain enabled for a sub-word selection inside ghosted text"
            );
        }
        other => panic!("expected ContextMenu, got {other:?}"),
    }
    assert_eq!(opened_revive.context_menu_items[2].label, "Revive");
    assert!(opened_revive.context_menu_items[2].enabled);
    vcx.simulate_keystrokes("escape");

    vcx.simulate_keystrokes("cmd-/");
    vcx.simulate_keystrokes("cmd-shift-e");
    assert!(
        snap(&mut vcx, handle)
            .export_stats
            .as_deref()
            .is_some_and(|s| s.starts_with("5 words, ")),
        "Ctrl+/ on a sub-word selection inside ghosted text must revive it"
    );
    vcx.simulate_keystrokes("escape");
}

#[gpui::test]
fn pick_theme_navigates_without_applying_applies_on_enter_stays_open_and_esc_closes(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open(cx, "Quick picker theme test.");

    // Command Palette lists both commands and keyword search ("appearance") finds Pick Theme.
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("appearance");
    let pal = snap(&mut vcx, handle);
    assert!(
        pal.palette_rows
            .iter()
            .any(|r| r.command == "view.pickTheme" && r.label == "Pick Theme"),
        "Palette keyword 'appearance' must list Pick Theme: {:?}",
        pal.palette_rows
    );
    vcx.simulate_keystrokes("escape");

    // Open Pick Theme through the Command Palette.
    run_palette(&mut vcx, handle, "pick theme", "Pick Theme");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.focus, FocusTarget::PickerField);
    assert_eq!(opened.picker_rows.len(), THEMES.len());
    match &opened.overlay {
        ActiveOverlay::QuickPicker(st) => {
            assert_eq!(st.kind, PickerKind::Theme);
            assert_eq!(st.selected_index, 0, "active theme must be pre-selected");
        }
        other => panic!("expected QuickPicker(Theme), got {other:?}"),
    }
    assert!(opened.picker_rows[0].active && opened.picker_rows[0].id == "thoughtbox");

    // Navigating with Down and Ctrl+N moves highlight WITHOUT changing prefs.theme.
    vcx.simulate_keystrokes("down");
    vcx.simulate_keystrokes("ctrl-n");
    let moved = snap(&mut vcx, handle);
    match &moved.overlay {
        ActiveOverlay::QuickPicker(st) => assert_eq!(st.selected_index, 2),
        other => panic!("expected QuickPicker, got {other:?}"),
    }
    let prefs_before = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(
        prefs_before.theme, "thoughtbox",
        "arrow navigation must not apply theme before Enter"
    );

    // Enter applies the highlighted theme (Catppuccin Mocha) AND keeps the picker open!
    vcx.simulate_keystrokes("enter");
    let applied = snap(&mut vcx, handle);
    assert_eq!(applied.focus, FocusTarget::PickerField);
    assert!(
        matches!(&applied.overlay, ActiveOverlay::QuickPicker(st) if st.kind == PickerKind::Theme),
        "Enter must keep QuickPicker open so user can try multiple themes: {:?}",
        applied.overlay
    );
    let prefs_after_first = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(prefs_after_first.theme, "catppuccin-mocha");
    assert_eq!(prefs_after_first.appearance, Appearance::Dark);
    assert!(
        applied.picker_rows[2].active && !applied.picker_rows[0].active,
        "active checkmark must move live to the newly applied theme"
    );

    // Stepping Down + Enter tries another theme (Catppuccin Latte, Light) while still open.
    vcx.simulate_keystrokes("down enter");
    let prefs_after_second = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(prefs_after_second.theme, "catppuccin-latte");
    assert_eq!(prefs_after_second.appearance, Appearance::Light);
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::QuickPicker(_)
    ));

    // Typing filters live and clicking a row applies it without closing.
    vcx.simulate_input("nord");
    let filtered = snap(&mut vcx, handle);
    assert_eq!(filtered.picker_rows.len(), 1);
    assert_eq!(filtered.picker_rows[0].id, "nord");
    click_control(&mut vcx, handle, "picker-row-0");
    let after_click = snap(&mut vcx, handle);
    assert!(
        matches!(&after_click.overlay, ActiveOverlay::QuickPicker(_)),
        "clicking a picker row must apply without closing"
    );
    assert_eq!(after_click.focus, FocusTarget::PickerField);
    let prefs_after_click = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(prefs_after_click.theme, "nord");

    // Esc closes the picker cleanly and returns focus to Editor while keeping the theme.
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.overlay, ActiveOverlay::None);
    assert_eq!(closed.focus, FocusTarget::Editor);
    let prefs_final = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(prefs_final.theme, "nord");
}

#[gpui::test]
fn pick_font_filters_applies_without_closing_syncs_siblings_and_supports_custom_shortcuts(
    cx: &mut TestAppContext,
) {
    let mut prefs = quiet_prefs();
    prefs
        .keybindings
        .set("view.pickTheme", &["Cmd+Shift+T"])
        .unwrap();
    prefs
        .keybindings
        .set("view.pickFont", &["Cmd+Shift+F"])
        .unwrap();
    let (mut vcx, handle) = open_with_prefs(cx, "Quick picker font test.", prefs);
    let sibling = cx
        .update(|app_cx| {
            test_support::open_sibling(
                handle,
                "Sibling doc.".into(),
                size(px(900.0), px(640.0)),
                app_cx,
            )
        })
        .expect("sibling window should open");

    // Command Palette keyword ("typeface") finds Pick Font and opens it.
    run_palette(&mut vcx, handle, "typeface", "Pick Font");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.focus, FocusTarget::PickerField);
    assert_eq!(opened.picker_rows.len(), FONTS.len());
    match &opened.overlay {
        ActiveOverlay::QuickPicker(st) => {
            assert_eq!(st.kind, PickerKind::Font);
            assert_eq!(st.selected_index, 0);
        }
        other => panic!("expected QuickPicker(Font), got {other:?}"),
    }

    // Down moves highlight without applying font.
    vcx.simulate_keystrokes("down");
    let prefs_before = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(prefs_before.font, "Paper Mono");

    // Filtering by category ("serif") narrows to serif fonts; Down + Down + Enter applies Charter.
    vcx.simulate_input("serif");
    let filtered = snap(&mut vcx, handle);
    let font_names: Vec<&str> = filtered.picker_rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(font_names, vec!["Newsreader", "New York", "Charter"]);

    vcx.simulate_keystrokes("down down enter");
    let applied = snap(&mut vcx, handle);
    assert!(
        matches!(&applied.overlay, ActiveOverlay::QuickPicker(st) if st.kind == PickerKind::Font),
        "Enter must keep Pick Font open"
    );
    assert!(applied.picker_rows[2].active);
    let main_prefs = handle
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    let sib_prefs = sibling
        .update(&mut vcx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(main_prefs.font, "Charter");
    assert_eq!(
        sib_prefs.font, "Charter",
        "font change must broadcast to sibling document windows"
    );

    // Esc closes Pick Font and returns focus to Editor.
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);

    // Bound App Shortcuts open Theme picker, switch directly to Font picker, and toggle closed.
    vcx.simulate_keystrokes("cmd-shift-t");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::QuickPicker(st) if st.kind == PickerKind::Theme
    ));
    vcx.simulate_keystrokes("cmd-shift-f");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::QuickPicker(st) if st.kind == PickerKind::Font
    ));
    vcx.simulate_keystrokes("cmd-shift-f");
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);
}

#[path = "support/input_precedence.rs"]
mod input_precedence;
