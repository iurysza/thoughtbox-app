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
    ui.simulate_input("Lens:");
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

#[gpui::test]
fn ai_settings_provider_presets_and_cloud_local_switch(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes(settings, "down down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    let mut ui = VisualTestContext::from_window(settings, cx);

    // Fresh default is Cloud + Google Gemini with Address/Format collapsed behind disclosure.
    assert!(ui.debug_bounds("ai-mode-0").is_some());
    assert!(ui.debug_bounds("ai-mode-1").is_some());
    assert!(ui.debug_bounds("ai-provider").is_some());
    assert!(ui.debug_bounds("ai-customize-endpoint").is_some());
    assert!(
        ui.debug_bounds("ai-format").is_none(),
        "endpoint & format stay collapsed by default for preset providers"
    );

    // Expanding Customize endpoint reveals Format & Address; clicking again collapses them.
    click_control(&mut ui, "ai-customize-endpoint");
    assert!(ui.debug_bounds("ai-format").is_some());
    click_control(&mut ui, "ai-customize-endpoint");
    assert!(ui.debug_bounds("ai-format").is_none());

    // Switch through Cloud presets: OpenRouter (0), Gemini (1), OpenAI (2), Anthropic (3),
    // LunaRoute (4), Custom (5), then back to Gemini (1).
    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-2");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "openai");
    assert_eq!(p.ai_model, "gpt-4o-mini");

    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-3");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "anthropic");
    assert_eq!(p.ai_model, "claude-sonnet-4-5");

    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-4");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "gateway");
    assert_eq!(p.ai_model, "glm-5.3");

    // Custom reveals Address & Format directly with no disclosure row.
    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-5");
    assert!(ui.debug_bounds("ai-customize-endpoint").is_none());
    assert!(ui.debug_bounds("ai-format").is_some());
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "custom");

    // Back to Google Gemini -> gemini-4-hydrogen default, endpoint collapsed again.
    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-1");
    assert!(ui.debug_bounds("ai-customize-endpoint").is_some());
    assert!(ui.debug_bounds("ai-format").is_none());
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "gemini");
    assert_eq!(p.ai_model, "gemini-4-hydrogen");

    // Cloud mode exposes the Local fallback toggle (default ON) and persists changes cleanly.
    assert!(ui.debug_bounds("ai-local-fallback").is_some());
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert!(p.ai_local_fallback);
    click_control(&mut ui, "ai-local-fallback");
    assert!(
        !editor
            .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws)
                .ai_local_fallback)
            .unwrap()
    );
    click_control(&mut ui, "ai-local-fallback");
    assert!(
        editor
            .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws)
                .ai_local_fallback)
            .unwrap()
    );

    // Seed Ollama local server with a single model (qwen3.5:27b) and switch Cloud -> Local.
    drop(ui);
    cx.update(|cx| {
        test_support::seed_settings_ai_local_ollama(
            settings,
            "http://127.0.0.1:11434/v1".to_string(),
            vec!["qwen3.5:27b".to_string()],
            cx,
        )
        .unwrap()
        .unwrap();
    });
    cx.run_until_parked();
    let mut ui = VisualTestContext::from_window(settings, cx);
    click_control(&mut ui, "ai-mode-1");
    assert!(ui.debug_bounds("ai-local-status").is_some());
    assert!(ui.debug_bounds("ai-local-model").is_some());
    assert!(ui.debug_bounds("ai-provider").is_none());
    assert!(ui.debug_bounds("ai-local-fallback").is_none());
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "local");
    assert_eq!(p.ai_endpoint, "http://127.0.0.1:11434/v1");
    assert_eq!(p.ai_model, "qwen3.5:27b");

    // Selecting the local model and clicking Test must NEVER overwrite ai_model with Cloud's gemini-4-hydrogen.
    click_control(&mut ui, "ai-local-model");
    click_control(&mut ui, "ai-local-model-item-0");
    click_control(&mut ui, "ai-test");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "local");
    assert_eq!(p.ai_endpoint, "http://127.0.0.1:11434/v1");
    assert_eq!(
        p.ai_model, "qwen3.5:27b",
        "clicking Test in Local mode must never leak Cloud model gemini-4-hydrogen into Local prefs"
    );

    // Switching back to Cloud restores Gemini cleanly without leaking the loopback URL or local model.
    click_control(&mut ui, "ai-mode-0");
    assert!(ui.debug_bounds("ai-provider").is_some());
    assert!(ui.debug_bounds("ai-local-fallback").is_some());
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "gemini");
    assert!(p.ai_endpoint.is_empty());
    assert_eq!(p.ai_model, "gemini-4-hydrogen");

    // Switching back to Local again restores qwen3.5:27b cleanly.
    click_control(&mut ui, "ai-mode-1");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "local");
    assert_eq!(p.ai_endpoint, "http://127.0.0.1:11434/v1");
    assert_eq!(p.ai_model, "qwen3.5:27b");
}

#[gpui::test]
fn ai_key_input_saves_on_paste_and_blur_and_renders_masked_saved_state(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes(settings, "down down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    let mut ui = VisualTestContext::from_window(settings, cx);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-key-input").is_some());
    assert!(ui.debug_bounds("ai-key-saved-display").is_none());

    // Focusing an empty KeyInput places the caret at the left edge BEFORE the placeholder text.
    click_control(&mut ui, "ai-key-input");
    let input_box = ui.debug_bounds("ai-key-input").expect("ai-key-input");
    let caret_box = ui.debug_bounds("ai-key-caret").expect("ai-key-caret");
    let text_box = ui.debug_bounds("ai-key-text").expect("ai-key-text");
    assert!(
        (f32::from(caret_box.origin.x) - f32::from(input_box.origin.x)).abs() < 1.0,
        "empty focused caret must sit at the left edge of the input"
    );
    assert!(
        caret_box.origin.x < text_box.origin.x,
        "empty focused caret must render before placeholder text, not after it"
    );

    // Typing places the caret after the masked bullets.
    ui.simulate_input("ab");
    let caret_after = ui
        .debug_bounds("ai-key-caret")
        .expect("ai-key-caret after typing");
    let bullets_box = ui
        .debug_bounds("ai-key-text")
        .expect("ai-key-text after typing");
    assert!(
        caret_after.origin.x >= bullets_box.right() - px(1.0),
        "non-empty caret must render after typed bullets"
    );
    ui.simulate_keystrokes("cmd-backspace");
    ui.run_until_parked();

    // Paste into KeyInput -> auto-saves immediately into one calm row: masked box + neutral check + ×.
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "AIza-test-paste-key".into(),
        ));
    });
    ui.simulate_keystrokes("cmd-v");
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("ai-key-saved-display").is_some(),
        "pasting a key must save immediately and show the masked filled key box"
    );
    assert!(
        ui.debug_bounds("ai-key-saved-check").is_some(),
        "saved key field must show the neutral check glyph"
    );
    assert!(ui.debug_bounds("ai-remove-key").is_some());
    assert!(
        ui.debug_bounds("ai-key-saved-badge").is_none(),
        "green Saved pill badge must not appear"
    );
    assert!(
        ui.debug_bounds("ai-change-key").is_none(),
        "extra Change button must not appear"
    );

    // Click directly in the masked field to edit; no Cancel button; caret starts at left edge.
    click_control(&mut ui, "ai-key-saved-display");
    assert!(ui.debug_bounds("ai-key-input").is_some());
    assert!(ui.debug_bounds("ai-key-saved-display").is_none());
    assert!(ui.debug_bounds("ai-cancel-key").is_none());
    let edit_caret = ui
        .debug_bounds("ai-key-caret")
        .expect("edit caret at start");
    let edit_text = ui.debug_bounds("ai-key-text").expect("edit placeholder");
    assert!(edit_caret.origin.x < edit_text.origin.x);

    // Esc quietly restores the saved masked key without closing Settings.
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert!(cx.update(|cx| test_support::settings_window(cx).is_some()));
    assert!(
        ui.debug_bounds("ai-key-saved-display").is_some(),
        "Esc during direct edit must restore the masked saved key"
    );
    assert!(ui.debug_bounds("ai-key-saved-check").is_some());

    // Direct click-to-edit followed by empty blur quietly keeps the existing saved key.
    click_control(&mut ui, "ai-key-saved-display");
    assert!(ui.debug_bounds("ai-key-input").is_some());
    click_control(&mut ui, "ai-model-display");
    assert!(
        ui.debug_bounds("ai-key-saved-display").is_some(),
        "blurring empty replacement edit must keep the existing saved key"
    );
    assert!(ui.debug_bounds("ai-key-saved-check").is_some());

    // Compact × button removes the saved key back to empty KeyInput.
    click_control(&mut ui, "ai-remove-key");
    assert!(ui.debug_bounds("ai-key-saved-display").is_none());
    assert!(ui.debug_bounds("ai-remove-key").is_none());
    assert!(ui.debug_bounds("ai-key-input").is_some());

    // Typing a key and blurring the input saves automatically without pressing Return or Test.
    click_control(&mut ui, "ai-key-input");
    ui.simulate_input("sk-blur");
    click_control(&mut ui, "ai-model-display");
    assert!(
        ui.debug_bounds("ai-key-saved-display").is_some(),
        "blurring KeyInput with a typed key must auto-save and show masked saved state"
    );
    assert!(ui.debug_bounds("ai-key-saved-check").is_some());
    assert!(ui.debug_bounds("ai-remove-key").is_some());
}

#[gpui::test]
fn ai_models_fetch_auto_selects_gemini_4_hydrogen_over_stale_model(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes(settings, "down down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    // Seed a stale model ("glm-5.3") under Google Gemini, then deliver /models containing gemini-4-hydrogen.
    cx.update(|cx| {
        test_support::seed_settings_ai_models(settings, vec![], Some("glm-5.3".into()), cx)
            .unwrap()
            .unwrap();
        test_support::apply_fetched_settings_ai_models(
            settings,
            vec![
                "models/gemini-embedding-2".to_string(),
                "models/gemini-4-hydrogen".to_string(),
                "models/gemini-2.5-flash".to_string(),
            ],
            cx,
        )
        .unwrap()
        .unwrap();
    });
    cx.run_until_parked();
    let mut ui = VisualTestContext::from_window(settings, cx);

    let saved = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(saved.ai_model, "models/gemini-4-hydrogen");
    assert!(
        ui.debug_bounds("ai-model-note").is_some(),
        "auto-selection note should appear when a stale model is replaced"
    );
}

#[gpui::test]
fn openrouter_pkce_states_paste_fallback_and_searchable_models(cx: &mut TestAppContext) {
    let editor = document(cx);
    let settings = open_settings(editor, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes(settings, "down down");
    assert_eq!(snapshot(cx, settings).section, "AI");
    let mut ui = VisualTestContext::from_window(settings, cx);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();

    // Save a Gemini key first to verify OpenRouter key isolation later.
    click_control(&mut ui, "ai-key-input");
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("AIza-gemini-only".into()));
    });
    ui.simulate_keystrokes("cmd-v");
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-key-saved-display").is_some());

    // Select OpenRouter (item 0, at top of Provider dropdown).
    click_control(&mut ui, "ai-provider");
    click_control(&mut ui, "ai-provider-item-0");
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_provider, "openrouter");
    assert_eq!(p.ai_model, "anthropic/claude-sonnet-4");

    // State 1 (Disconnected): Gemini key did NOT leak; Address/Format/Customize endpoint are hidden.
    assert!(ui.debug_bounds("ai-openrouter-connect").is_some());
    assert!(ui.debug_bounds("ai-openrouter-paste-toggle").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model-locked").is_some());
    assert!(ui.debug_bounds("ai-customize-endpoint").is_none());
    assert!(ui.debug_bounds("ai-format").is_none());
    assert!(ui.debug_bounds("ai-openrouter-disconnect").is_none());

    // Toggle inline paste-API-key fallback and back to browser sign-in.
    click_control(&mut ui, "ai-openrouter-paste-toggle");
    assert!(ui.debug_bounds("ai-key-input").is_some());
    assert!(ui.debug_bounds("ai-openrouter-browser-toggle").is_some());
    assert!(ui.debug_bounds("ai-openrouter-connect").is_none());
    click_control(&mut ui, "ai-openrouter-browser-toggle");
    assert!(ui.debug_bounds("ai-openrouter-connect").is_some());

    // State 2 (Waiting for browser): clicking Connect opens openrouter.ai/auth PKCE URL hermetically.
    click_control(&mut ui, "ai-openrouter-connect");
    assert!(ui.debug_bounds("ai-openrouter-waiting").is_some());
    assert!(ui.debug_bounds("ai-openrouter-cancel").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model-locked").is_some());
    let effects = editor
        .update(&mut ui, |ws, _, cx| test_support::recorded_effects(ws, cx))
        .unwrap();
    let opened_auth = effects.iter().any(|ef| {
        matches!(
            ef,
            test_support::OutsideEffect::OpenUrl(url)
                if url.starts_with("https://openrouter.ai/auth?callback_url=http%3A%2F%2F127.0.0.1%3A")
                    && url.contains("&code_challenge=")
                    && url.ends_with("&code_challenge_method=S256")
        )
    });
    assert!(
        opened_auth,
        "Connect OpenRouter must launch official PKCE auth URL via EffectsPort::open_url"
    );

    // Clicking Cancel cleanly returns to State 1.
    click_control(&mut ui, "ai-openrouter-cancel");
    assert!(ui.debug_bounds("ai-openrouter-connect").is_some());
    assert!(ui.debug_bounds("ai-openrouter-waiting").is_none());

    // Pasting an API key in paste-key fallback transitions directly to State 3 (Connected).
    click_control(&mut ui, "ai-openrouter-paste-toggle");
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("sk-or-v1-test-key".into()));
    });
    ui.simulate_keystrokes("cmd-v");
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-openrouter-status").is_some());
    assert!(ui.debug_bounds("ai-openrouter-disconnect").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model-locked").is_none());

    // Seed State 3 with credit balance ($4.82) and catalog models, then search and pick a model.
    drop(ui);
    cx.update(|cx| {
        test_support::seed_settings_openrouter_connected(
            settings,
            Some(4.82),
            vec![
                "deepseek/deepseek-r1".to_string(),
                "google/gemini-2.5-flash".to_string(),
                "anthropic/claude-sonnet-4".to_string(),
                "openai/gpt-4.1-mini".to_string(),
            ],
            Some("anthropic/claude-sonnet-4".to_string()),
            cx,
        )
        .unwrap()
        .unwrap();
    });
    cx.run_until_parked();
    let mut ui = VisualTestContext::from_window(settings, cx);
    assert!(ui.debug_bounds("ai-openrouter-zero-balance").is_none());

    click_control(&mut ui, "ai-openrouter-model");
    assert!(ui.debug_bounds("ai-openrouter-model-popover").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model-search").is_some());
    // Type "deepseek" into search field and press Enter to select deepseek/deepseek-r1.
    ui.simulate_input("deepseek");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    let p = editor
        .update(&mut ui, |ws, _, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert_eq!(p.ai_model, "deepseek/deepseek-r1");
    assert!(ui.debug_bounds("ai-openrouter-model-popover").is_none());

    // Seeding $0.00 balance displays clean zero-balance warning.
    drop(ui);
    cx.update(|cx| {
        test_support::seed_settings_openrouter_connected(
            settings,
            Some(0.0),
            vec!["anthropic/claude-sonnet-4".to_string()],
            Some("anthropic/claude-sonnet-4".to_string()),
            cx,
        )
        .unwrap()
        .unwrap();
    });
    cx.run_until_parked();
    let mut ui = VisualTestContext::from_window(settings, cx);
    assert!(ui.debug_bounds("ai-openrouter-zero-balance").is_some());

    // Clicking Disconnect deletes OpenRouter key and returns cleanly to State 1.
    click_control(&mut ui, "ai-openrouter-disconnect");
    assert!(ui.debug_bounds("ai-openrouter-connect").is_some());
    assert!(ui.debug_bounds("ai-openrouter-model-locked").is_some());
    assert!(ui.debug_bounds("ai-openrouter-disconnect").is_none());
}
