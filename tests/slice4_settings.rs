#![cfg(feature = "test-support")]

use std::time::Duration;

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase, VisualTestContext,
    WindowHandle, point, px, size,
};
use thoughtbox::app::{self, Launch, test_support};
use thoughtbox::prefs::Prefs;
use thoughtbox::{Workspace, state::ActiveOverlay};

fn document(cx: &mut TestAppContext) -> WindowHandle<Workspace> {
    cx.update(app::init);
    let markdown = (1..=140)
        .map(|n| format!("Paragraph {n}. This should fill several screen heights."))
        .collect::<Vec<_>>()
        .join("\n\n");
    cx.update(|cx| {
        app::open_window(
            cx,
            Launch {
                markdown,
                prefs: Prefs::default(),
                size: size(px(1100.), px(720.)),
            },
        )
    })
    .unwrap()
}

fn open_settings(window: WindowHandle<Workspace>, cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "cmd-,");
    cx.update(|cx| test_support::settings_window(cx).expect("Cmd+, opens a native Settings window"))
}

fn snapshot(cx: &mut TestAppContext, handle: AnyWindowHandle) -> test_support::SettingsSnapshot {
    cx.update(|cx| test_support::settings_snapshot(handle, cx).unwrap())
}

fn click(vcx: &mut VisualTestContext, x: f32, y: f32) {
    let position = point(px(x), px(y));
    vcx.simulate_event(MouseDownEvent {
        position,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    vcx.run_until_parked();
}

fn wheel(vcx: &mut VisualTestContext, position: Point<Pixels>, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn opens_one_native_window_activates_existing_and_esc_closes_only_settings(
    cx: &mut TestAppContext,
) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    assert_ne!(settings.window_id(), editor.window_id());
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert_eq!(snapshot(cx, settings).section, "General");
    assert!(snapshot(cx, settings).sidebar_focused);
    assert_eq!(
        editor
            .update(cx, |ws, w, cx| ws.snapshot(w, cx).overlay)
            .unwrap(),
        ActiveOverlay::None
    );
    editor.update(cx, |_, w, _| w.activate_window()).unwrap();
    assert_eq!(open_settings(editor, cx).window_id(), settings.window_id());
    assert_eq!(
        cx.update(|cx| cx.active_window().unwrap().window_id()),
        settings.window_id()
    );
    cx.simulate_keystrokes(settings, "escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_ne!(open_settings(editor, cx).window_id(), settings.window_id());
}

#[gpui::test]
fn sidebar_owns_arrows_find_focuses_search_and_reduce_motion_skips_fade(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.simulate_keystrokes(settings, "down");
    assert_eq!(snapshot(cx, settings).section, "Appearance");
    assert!(snapshot(cx, settings).animating);
    cx.background_executor
        .advance_clock(Duration::from_millis(120));
    cx.run_until_parked();
    assert!(!snapshot(cx, settings).animating);
    cx.simulate_keystrokes(settings, "down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes(settings, "end cmd-f");
    let state = snapshot(cx, settings);
    assert_eq!(state.section, "Shortcuts");
    assert!(state.search_focused);
    assert!(!state.animating);
    cx.simulate_keystrokes(settings, "up");
    assert_eq!(snapshot(cx, settings).section, "Shortcuts");
    cx.simulate_keystrokes(settings, "escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_none()));
    let reopened = open_settings(editor, cx);
    assert_eq!(snapshot(cx, reopened).section, "Shortcuts");
}

#[gpui::test]
fn prefs_update_in_every_document_and_settings_scroll_is_independent(cx: &mut TestAppContext) {
    let first = document(cx);
    let second = cx
        .update(|cx| {
            test_support::open_sibling(
                first,
                "Another draft".to_string(),
                size(px(1100.), px(720.)),
                cx,
            )
        })
        .unwrap();
    let mut editor_ui = VisualTestContext::from_window(first.into(), cx);
    wheel(&mut editor_ui, point(px(550.), px(345.)), -180.);
    let editor_scroll = |cx: &mut TestAppContext| {
        first
            .update(cx, |ws, w, cx| ws.snapshot(w, cx).editor_scroll_y)
            .unwrap()
    };
    let before = editor_scroll(cx);
    assert_ne!(before, 0.);

    let settings = open_settings(first, cx);
    let mut settings_ui = VisualTestContext::from_window(settings, cx);
    let sound = |cx: &mut TestAppContext, window: WindowHandle<Workspace>| {
        window
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws).sound)
            .unwrap()
    };
    let previous = sound(cx, first);
    assert_eq!(sound(cx, second), previous);
    click(&mut settings_ui, 718., 109.);
    assert_eq!(sound(cx, first), !previous);
    assert_eq!(sound(cx, second), !previous);

    click(&mut settings_ui, 112., 100.);
    assert_eq!(snapshot(cx, settings).section, "Appearance");
    wheel(&mut settings_ui, point(px(540.), px(310.)), -260.);
    assert!(snapshot(cx, settings).scroll_y > 0.);
    assert_eq!(editor_scroll(cx), before);
    click(&mut settings_ui, 84., 68.);
    assert_eq!(snapshot(cx, settings).scroll_y, 0.);
    assert_eq!(editor_scroll(cx), before);

    cx.simulate_keystrokes(settings, "end");
    assert_eq!(snapshot(cx, settings).section, "Shortcuts");
    click(&mut settings_ui, 718., 109.);
    for editor in [first, second] {
        assert!(
            editor
                .update(cx, |ws, _, _| test_support::workspace_prefs(ws).vim_mode)
                .unwrap()
        );
    }
}

fn click_control(ui: &mut VisualTestContext, selector: &'static str) {
    let center = ui
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing control {selector}"))
        .center();
    click(ui, f32::from(center.x), f32::from(center.y));
}

#[gpui::test]
fn recorder_cancels_conflicts_then_replaces_and_resets(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut ui = VisualTestContext::from_window(settings, cx);
    ui.simulate_keystrokes("end cmd-f");
    ui.simulate_input("Command Palette");

    let keys = |cx: &mut TestAppContext| {
        editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws).keybindings)
            .unwrap()
    };
    let defaults = keys(cx);
    click_control(&mut ui, "shortcut-record-palette");
    assert_eq!(snapshot(cx, settings).shortcuts_status, "recording");
    ui.simulate_keystrokes("escape");
    assert_eq!(snapshot(cx, settings).shortcuts_status, "idle");
    assert_eq!(keys(cx), defaults);

    click_control(&mut ui, "shortcut-record-palette");
    ui.simulate_keystrokes("cmd-shift-e");
    assert_eq!(snapshot(cx, settings).shortcuts_status, "conflict");
    assert_eq!(keys(cx), defaults);
    click_control(&mut ui, "shortcut-conflict-cancel");
    assert_eq!(keys(cx), defaults);

    click_control(&mut ui, "shortcut-record-palette");
    ui.simulate_keystrokes("cmd-shift-e");
    click_control(&mut ui, "shortcut-conflict-replace");
    assert_eq!(keys(cx).keys_for("palette"), vec!["Cmd+Shift+E"]);
    assert!(keys(cx).keys_for("source").is_empty());

    click_control(&mut ui, "shortcuts-reset-all");
    assert_eq!(keys(cx), defaults);
    ui.simulate_keystrokes("escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_none()));
}

#[gpui::test]
fn sound_pack_pickers_update_prefs_and_audition_hermetically(cx: &mut TestAppContext) {
    let editor = document(cx);
    let sibling = cx
        .update(|cx| {
            test_support::open_sibling(
                editor,
                "Second draft".to_string(),
                size(px(1100.), px(720.)),
                cx,
            )
        })
        .unwrap();
    let settings = open_settings(editor, cx);
    let mut ui = VisualTestContext::from_window(settings, cx);

    // Scan beam sound lives exclusively in Appearance -> The Lab, not General -> Sound.
    assert!(
        ui.debug_bounds("general-scan-sound").is_none(),
        "General -> Sound must not show duplicate Scan beam sound row"
    );

    // Pick Sound pack -> Mechanical (index 1).
    click_control(&mut ui, "general-sound-pack");
    click_control(&mut ui, "general-sound-pack-item-1");

    for win in [editor, sibling] {
        let p = win
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws))
            .unwrap();
        assert_eq!(p.sound_pack, thoughtbox::prefs::SoundPack::Mechanical);
    }

    // Switch Sound pack back -> Classic (index 0).
    click_control(&mut ui, "general-sound-pack");
    click_control(&mut ui, "general-sound-pack-item-0");
    for win in [editor, sibling] {
        let p = win
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws))
            .unwrap();
        assert_eq!(p.sound_pack, thoughtbox::prefs::SoundPack::Classic);
    }

    // Esc dismisses an open sound popup without closing Settings.
    click_control(&mut ui, "general-sound-pack");
    ui.simulate_keystrokes("escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));

    // Verify hermetic preview effects were recorded without touching OS audio.
    let effects = editor
        .update(cx, |ws, _, cx| test_support::recorded_effects(ws, cx))
        .unwrap();
    assert!(effects.contains(&test_support::OutsideEffect::PlaySound(
        "mech-high".to_string()
    )));
    assert!(effects.contains(&test_support::OutsideEffect::PlaySound(
        "tick-high".to_string()
    )));
}

#[gpui::test]
fn highlight_current_line_toggle_persists_and_updates_editor_view(cx: &mut TestAppContext) {
    let editor = document(cx);
    let sibling = cx
        .update(|cx| {
            test_support::open_sibling(
                editor,
                "Second draft".to_string(),
                size(px(1100.), px(720.)),
                cx,
            )
        })
        .unwrap();
    let mut editor_ui = VisualTestContext::from_window(editor.into(), cx);
    // `Editor::decode` places the caret at EOF (off-screen in the 140-paragraph fixture);
    // move to DocStart so block 0 is visible in the viewport.
    editor_ui.simulate_keystrokes("cmd-up");
    editor_ui.run_until_parked();

    // Off by default: neither prefs nor the painted underlay has an active-line band.
    assert!(
        !editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .highlight_current_line)
            .unwrap()
    );
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_none()
    );

    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut settings_ui = VisualTestContext::from_window(settings, cx);

    // Navigate to Appearance and scroll down to the Text card.
    settings_ui.simulate_keystrokes("down");
    assert_eq!(snapshot(cx, settings).section, "Appearance");
    wheel(&mut settings_ui, point(px(540.), px(310.)), -600.);

    // Toggle "Highlight current line" ON.
    click_control(&mut settings_ui, "appearance-highlight-current-line");
    editor_ui.run_until_parked();

    for win in [editor, sibling] {
        assert!(
            win.update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .highlight_current_line)
                .unwrap()
        );
    }
    let effects = editor
        .update(cx, |ws, _, cx| test_support::recorded_effects(ws, cx))
        .unwrap();
    assert!(effects.contains(&test_support::OutsideEffect::WritePrefs));

    let band = editor
        .update(cx, |ws, _, cx| {
            test_support::editor_current_line_highlight(ws, cx)
        })
        .unwrap()
        .expect("enabling highlight_current_line paints the active-line band in EditorView");
    assert!(f32::from(band.size.width) > 400.0);
    assert!(f32::from(band.size.height) >= 12.0);

    // Non-empty selection hides the active-line highlight cleanly.
    editor_ui.simulate_keystrokes("shift-right");
    editor_ui.run_until_parked();
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_none()
    );

    // Collapsing selection restores it.
    editor_ui.simulate_keystrokes("right");
    editor_ui.run_until_parked();
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_some()
    );

    // Entering Read Mode hides it; leaving Read Mode restores it.
    editor_ui.simulate_keystrokes("cmd-shift-r");
    editor_ui.run_until_parked();
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_none()
    );
    editor_ui.simulate_keystrokes("cmd-shift-r");
    editor_ui.run_until_parked();
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_some()
    );

    // Toggle "Highlight current line" OFF again.
    click_control(&mut settings_ui, "appearance-highlight-current-line");
    editor_ui.run_until_parked();
    assert!(
        !editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .highlight_current_line)
            .unwrap()
    );
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_current_line_highlight(
                ws, cx
            ))
            .unwrap()
            .is_none()
    );

    // Blinking cursor defaults to false with no blink timer scheduled.
    assert!(
        !editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws).blink_caret)
            .unwrap()
    );
    assert!(
        !editor
            .update(cx, |ws, _, cx| test_support::editor_has_blink_timer(ws, cx))
            .unwrap()
    );

    // Toggle "Blinking cursor" ON and verify persistence + live propagation to editor & sibling.
    click_control(&mut settings_ui, "appearance-blink-caret");
    editor_ui.run_until_parked();
    for win in [editor, sibling] {
        assert!(
            win.update(cx, |ws, _, _| test_support::workspace_prefs(ws).blink_caret)
                .unwrap()
        );
    }
    assert!(
        editor
            .update(cx, |ws, _, cx| test_support::editor_has_blink_timer(ws, cx))
            .unwrap()
    );

    // Toggle "Blinking cursor" OFF again and verify blink timer clears immediately.
    click_control(&mut settings_ui, "appearance-blink-caret");
    editor_ui.run_until_parked();
    assert!(
        !editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws).blink_caret)
            .unwrap()
    );
    assert!(
        !editor
            .update(cx, |ws, _, cx| test_support::editor_has_blink_timer(ws, cx))
            .unwrap()
    );
}

#[gpui::test]
fn appearance_lab_comet_style_and_scan_sound_sync_and_audition(cx: &mut TestAppContext) {
    let editor = document(cx);
    let sibling = cx
        .update(|cx| {
            test_support::open_sibling(
                editor,
                "Second draft".to_string(),
                size(px(1100.), px(720.)),
                cx,
            )
        })
        .unwrap();
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut ui = VisualTestContext::from_window(settings, cx);

    // Navigate to Appearance and scroll down to The Lab card.
    ui.simulate_keystrokes("down");
    assert_eq!(snapshot(cx, settings).section, "Appearance");
    wheel(&mut ui, point(px(540.), px(310.)), -1200.);

    // Fresh defaults start on Liquid + Auto (which resolves to Airy Silk).
    let initial = editor
        .update(cx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(initial.scan_style, thoughtbox::prefs::ScanStyle::Liquid);
    assert_eq!(initial.scan_sound, thoughtbox::prefs::ScanSound::Auto);
    assert_eq!(
        initial.scan_sound.resolve(initial.scan_style),
        Some(thoughtbox::prefs::ResolvedScanSound::AirySilk)
    );

    // Pick Comet as the 4th Scan style (index 3); Auto resolves Comet to Prism Crystal.
    click_control(&mut ui, "appearance-scan-style-3");
    let after_comet = editor
        .update(cx, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(after_comet.scan_style, thoughtbox::prefs::ScanStyle::Comet);
    assert_eq!(
        after_comet.scan_sound.resolve(after_comet.scan_style),
        Some(thoughtbox::prefs::ResolvedScanSound::PrismCrystal)
    );

    // Pick Scan beam sound -> Warm Filament (index 3) directly from Appearance -> The Lab.
    click_control(&mut ui, "appearance-scan-sound");
    click_control(&mut ui, "appearance-scan-sound-item-3");

    for win in [editor, sibling] {
        let p = win
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws))
            .unwrap();
        assert_eq!(p.scan_style, thoughtbox::prefs::ScanStyle::Comet);
        assert_eq!(p.scan_sound, thoughtbox::prefs::ScanSound::WarmFilament);
    }

    // Esc dismisses the open Appearance scan-sound menu without closing Settings.
    click_control(&mut ui, "appearance-scan-sound");
    ui.simulate_keystrokes("escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));

    // Verify hermetic preview audition fired without touching OS audio.
    let effects = editor
        .update(cx, |ws, _, cx| test_support::recorded_effects(ws, cx))
        .unwrap();
    assert!(effects.contains(&test_support::OutsideEffect::PlaySound(
        "scan-preview-warm-filament".to_string()
    )));
}

#[gpui::test]
fn shortcuts_reverse_search_captures_filters_clears_and_exits_cleanly(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut ui = VisualTestContext::from_window(settings, cx);
    ui.simulate_keystrokes("end");
    assert_eq!(snapshot(cx, settings).section, "Shortcuts");

    let all_count = snapshot(cx, settings).visible_shortcuts.len();
    assert!(all_count > 20);
    assert!(!snapshot(cx, settings).reverse_search_active);

    // Toggle reverse search ON: enters key-capture mode and waits for a shortcut.
    click_control(&mut ui, "shortcuts-reverse-search");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.reverse_search_chord, None);
    assert_eq!(state.visible_shortcuts.len(), all_count);

    // Press Cmd+K -> filters strictly to The Lab, staying ready for another shortcut.
    ui.simulate_keystrokes("cmd-k");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.reverse_search_chord.as_deref(), Some("Cmd+K"));
    assert_eq!(state.visible_shortcuts, vec!["lab"]);

    // Press another shortcut back-to-back (Cmd+/) -> filters strictly to Ghost or Revive.
    ui.simulate_keystrokes("cmd-/");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.reverse_search_chord.as_deref(), Some("Cmd+/"));
    assert_eq!(state.visible_shortcuts, vec!["ghost"]);

    // Shifted zoom alias (Cmd+Shift+=) matches Larger Text without moving focus away.
    ui.simulate_keystrokes("cmd-shift-=");
    let state = snapshot(cx, settings);
    assert_eq!(state.reverse_search_chord.as_deref(), Some("Cmd+Shift+="));
    assert_eq!(state.visible_shortcuts, vec!["view.fontLarger"]);
    assert!(!state.visible_shortcuts.contains(&"text.tab"));
    assert!(!state.visible_shortcuts.contains(&"text.tabBack"));

    // Window-bound shortcut (Cmd+W) is intercepted without closing Settings.
    ui.simulate_keystrokes("cmd-w");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));
    let state = snapshot(cx, settings);
    assert_eq!(state.reverse_search_chord.as_deref(), Some("Cmd+W"));
    assert_eq!(state.visible_shortcuts, vec!["close"]);

    // Unbound shortcut produces an empty filtered list cleanly.
    ui.simulate_keystrokes("cmd-shift-j");
    let state = snapshot(cx, settings);
    assert_eq!(state.reverse_search_chord.as_deref(), Some("Cmd+Shift+J"));
    assert!(state.visible_shortcuts.is_empty());

    // Clicking × clears the recorded chord and restores the full list while staying in key mode.
    click_control(&mut ui, "shortcuts-search-clear");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.reverse_search_chord, None);
    assert_eq!(state.visible_shortcuts.len(), all_count);

    // Pressing Esc with no recorded chord exits reverse search without closing Settings.
    ui.simulate_keystrokes("escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));
    let state = snapshot(cx, settings);
    assert!(!state.reverse_search_active);
    assert_eq!(state.visible_shortcuts.len(), all_count);

    // Clicking a row's rebind recorder automatically turns reverse-search capture OFF.
    click_control(&mut ui, "shortcuts-reverse-search");
    ui.simulate_keystrokes("cmd-k");
    assert_eq!(snapshot(cx, settings).visible_shortcuts, vec!["lab"]);
    click_control(&mut ui, "shortcut-record-lab");
    let state = snapshot(cx, settings);
    assert!(!state.reverse_search_active);
    assert_eq!(state.shortcuts_status, "recording");

    // Clicking the reverse-search toggle cancels an active row recorder cleanly.
    click_control(&mut ui, "shortcuts-reverse-search");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.shortcuts_status, "idle");

    // Esc clears a recorded chord first, then exits reverse search, then closes Settings.
    ui.simulate_keystrokes("cmd-k");
    assert_eq!(snapshot(cx, settings).visible_shortcuts, vec!["lab"]);
    ui.simulate_keystrokes("escape");
    let state = snapshot(cx, settings);
    assert!(state.reverse_search_active);
    assert_eq!(state.reverse_search_chord, None);
    assert_eq!(state.visible_shortcuts.len(), all_count);
    ui.simulate_keystrokes("escape");
    assert!(!snapshot(cx, settings).reverse_search_active);
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));

    // Normal text search clear button restores the full list in 1 click.
    ui.simulate_keystrokes("cmd-f");
    ui.simulate_input("The Lab");
    assert!(snapshot(cx, settings).visible_shortcuts.len() < 5);
    click_control(&mut ui, "shortcuts-search-clear");
    assert_eq!(snapshot(cx, settings).visible_shortcuts.len(), all_count);

    // Final Esc closes Settings window.
    ui.simulate_keystrokes("escape");
    assert!(cx.update(|cx| test_support::settings_window(cx).is_none()));
}

fn move_mouse(vcx: &mut VisualTestContext, position: Point<Pixels>) {
    vcx.simulate_event(MouseMoveEvent {
        position,
        modifiers: Modifiers::none(),
        pressed_button: None,
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn ai_model_tooltips_strip_models_prefix_and_wait_three_seconds(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    // Navigate to Settings > AI and seed Gemini + Claude model IDs.
    cx.simulate_keystrokes(settings, "down down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    cx.update(|cx| {
        test_support::seed_settings_ai_models(
            settings,
            vec![
                "models/gemini-embedding-2".to_string(),
                "models/gemini-embedding-2-preview".to_string(),
                "models/gemini-flash-latest".to_string(),
                "models/gemini-robotics-er-2.5-preview".to_string(),
            ],
            Some("models/gemini-embedding-2-preview".to_string()),
            cx,
        )
        .unwrap()
        .unwrap();
    });
    cx.run_until_parked();
    let mut ui = VisualTestContext::from_window(settings, cx);

    // Resting model trigger: tooltip waits 3s and strips "models/".
    let trigger_center = ui
        .debug_bounds("ai-model-display")
        .expect("ai-model-display bounds")
        .center();
    move_mouse(&mut ui, trigger_center);
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none(),
        "resting trigger tooltip must not show immediately on hover"
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(2900));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none(),
        "resting trigger tooltip must stay hidden before 3 seconds"
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(150));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_some(),
        "resting trigger tooltip must show stripped model name after 3 seconds"
    );
    assert!(
        ui.debug_bounds("hover-tooltip:models/gemini-embedding-2-preview")
            .is_none(),
        "resting trigger tooltip must never include models/ prefix"
    );

    // Open the AI model dropdown menu (click hides the trigger tooltip immediately).
    click_control(&mut ui, "ai-model-list");
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none()
    );

    let row0 = ui
        .debug_bounds("ai-model-item-0")
        .expect("ai-model-item-0 bounds")
        .center();
    let row1 = ui
        .debug_bounds("ai-model-item-1")
        .expect("ai-model-item-1 bounds")
        .center();
    let row3 = ui
        .debug_bounds("ai-model-item-3")
        .expect("ai-model-item-3 bounds")
        .center();

    // Hover row 1 ("models/gemini-embedding-2-preview"): hidden immediately and before 3s.
    move_mouse(&mut ui, row1);
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none()
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(2000));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none()
    );

    // Moving from row 1 to row 3 before 3s resets the 3s timer cleanly.
    move_mouse(&mut ui, row3);
    ui.background_executor
        .advance_clock(Duration::from_millis(2000));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none(),
        "row 1 timer must be cancelled when moving to row 3"
    );
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-robotics-er-2.5-preview")
            .is_none(),
        "row 3 must wait a full 3 seconds after pointer enters it"
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(1100));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-robotics-er-2.5-preview")
            .is_some(),
        "row 3 tooltip must appear after 3 seconds with models/ stripped"
    );
    assert!(
        ui.debug_bounds("hover-tooltip:models/gemini-robotics-er-2.5-preview")
            .is_none()
    );

    // Move back to row 1: row 3 hides immediately, row 1 appears after 3s with stripped name.
    move_mouse(&mut ui, row1);
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-robotics-er-2.5-preview")
            .is_none()
    );
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none()
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(3050));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_some(),
        "row 1 tooltip must show gemini-embedding-2-preview after 3 seconds"
    );
    assert!(
        ui.debug_bounds("hover-tooltip:models/gemini-embedding-2-preview")
            .is_none(),
        "row 1 tooltip must never include models/ prefix"
    );

    // Non-truncated Gemini row ("models/gemini-embedding-2") shows no redundant tooltip.
    move_mouse(&mut ui, row0);
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none()
    );
    ui.background_executor
        .advance_clock(Duration::from_millis(3500));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2")
            .is_none()
    );
    assert!(
        ui.debug_bounds("hover-tooltip:models/gemini-embedding-2")
            .is_none()
    );

    // Clicking row 1 closes the menu, hides any tooltip, and preserves raw model ID in Prefs.
    move_mouse(&mut ui, row1);
    ui.background_executor
        .advance_clock(Duration::from_millis(3050));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_some()
    );
    click(&mut ui, f32::from(row1.x), f32::from(row1.y));
    assert!(
        ui.debug_bounds("hover-tooltip:gemini-embedding-2-preview")
            .is_none(),
        "clicking a model row must hide its tooltip immediately"
    );
    let saved_model = editor
        .update(&mut ui, |ws, _, _| {
            test_support::workspace_prefs(ws).ai_model
        })
        .unwrap();
    assert_eq!(
        saved_model, "models/gemini-embedding-2-preview",
        "Prefs.ai_model must preserve the raw provider model ID underneath"
    );
}

#[gpui::test]
fn predictive_text_toggle_in_general_persists_and_syncs_across_windows(cx: &mut TestAppContext) {
    // Legacy prefs JSON without `predictive_text` defaults cleanly to `true`.
    let legacy = thoughtbox::prefs::Prefs::from_json(r#"{"sound":false}"#).unwrap();
    assert!(legacy.predictive_text);

    let editor = document(cx);
    let sibling = cx
        .update(|cx| {
            test_support::open_sibling(
                editor,
                "Second draft".to_string(),
                size(px(1100.), px(720.)),
                cx,
            )
        })
        .unwrap();
    let settings = open_settings(editor, cx);
    let mut ui = VisualTestContext::from_window(settings, cx);

    assert!(
        editor
            .update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .predictive_text)
            .unwrap(),
        "predictive_text should default to enabled"
    );

    // Toggle Predictive text OFF in Settings -> General -> Writing.
    click_control(&mut ui, "general-predictive-text");
    for win in [editor, sibling] {
        assert!(
            !win.update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .predictive_text)
                .unwrap(),
            "toggling predictive_text off must sync to every open window"
        );
    }
    let effects = editor
        .update(cx, |ws, _, cx| test_support::recorded_effects(ws, cx))
        .unwrap();
    assert!(effects.contains(&test_support::OutsideEffect::WritePrefs));

    // Toggle Predictive text back ON.
    click_control(&mut ui, "general-predictive-text");
    for win in [editor, sibling] {
        assert!(
            win.update(cx, |ws, _, _| test_support::workspace_prefs(ws)
                .predictive_text)
                .unwrap()
        );
    }
}
