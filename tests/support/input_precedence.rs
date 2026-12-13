//! Cross-layer cases complement the exhaustive pure router matrix.
use super::*;
use thoughtbox::lab::{LabKind, LabPhase};

fn start(vcx: &mut VisualTestContext, handle: Handle, proposal: bool) {
    handle
        .update(vcx, |ws, w, cx| {
            test_support::start_lab(ws, LabKind::Filler, w, cx);
            if proposal {
                test_support::deliver_offline_lab(ws, cx);
            }
        })
        .expect("window open");
    vcx.run_until_parked();
}

#[gpui::test]
fn palette_masks_lab_and_vim_until_focus_returns(cx: &mut TestAppContext) {
    cx.update(app::init);
    for (mode, setup, proposal) in [
        ("NORMAL", "", false),
        ("INSERT", "i", true),
        ("VISUAL", "v l", true),
        ("VISUAL LINE", "shift-v", true),
        ("NORMAL · d", "d", true),
    ] {
        let prefs = Prefs {
            vim_mode: true,
            ..quiet_prefs()
        };
        let (mut vcx, handle) = open_window(
            cx,
            "This is really basically just a test.\n\nAnother line.",
            prefs,
        );
        start(&mut vcx, handle, proposal);
        if !setup.is_empty() {
            vcx.simulate_keystrokes(setup);
        }
        let before = snap(&mut vcx, handle);
        assert_eq!(before.chrome.vim_badge.as_deref(), Some(mode));
        assert!(before.lab.is_open());

        vcx.simulate_keystrokes("cmd-p down up tab shift-tab cmd-k");
        let palette = snap(&mut vcx, handle);
        assert_eq!(palette.focus, FocusTarget::PaletteField, "{mode}");
        assert!(
            matches!(palette.overlay, ActiveOverlay::Palette(_)),
            "{mode}"
        );
        assert!(palette.lab_menu.is_none(), "{mode}");
        assert_eq!(palette.lab, before.lab, "{mode}");
        assert_eq!(palette.markdown, before.markdown, "{mode}");

        vcx.simulate_keystrokes("escape");
        let closed = snap(&mut vcx, handle);
        assert_eq!(closed.overlay, ActiveOverlay::None, "{mode}");
        assert_eq!(closed.focus, FocusTarget::Editor, "{mode}");
        assert_eq!(closed.lab, before.lab, "{mode}");
        assert_eq!(closed.chrome.vim_badge, before.chrome.vim_badge, "{mode}");
        vcx.simulate_keystrokes("escape");
        let after = snap(&mut vcx, handle);
        assert_eq!(after.chrome.vim_badge.as_deref(), Some("NORMAL"), "{mode}");
        assert_eq!(after.lab.is_open(), mode != "NORMAL", "{mode}");
    }
}

#[gpui::test]
fn share_menu_enter_and_navigation_win_during_lab_walk(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_with_prefs(
        cx,
        "This is really basically just a test.\n\nAnother line.",
        Prefs {
            vim_mode: true,
            ..all_share_prefs()
        },
    );
    start(&mut vcx, handle, true);
    vcx.simulate_keystrokes("n");
    let walking = snap(&mut vcx, handle);
    assert!(matches!(walking.lab, LabPhase::Walking { .. }));
    // A configured command can open an overlay even while the walk owns plain keys.
    open_share(&mut vcx, handle);
    let share = snap(&mut vcx, handle);
    assert!(matches!(share.overlay, ActiveOverlay::Share { .. }));
    vcx.simulate_keystrokes("home down end tab shift-tab cmd-k");
    let selected = snap(&mut vcx, handle);
    assert!(matches!(selected.overlay, ActiveOverlay::Share { .. }));
    assert_ne!(selected.overlay, share.overlay);
    assert_eq!(selected.lab, walking.lab);
    assert!(selected.lab_menu.is_none());
    vcx.simulate_keystrokes("enter");
    let after = snap(&mut vcx, handle);
    assert!(
        matches!(after.overlay, ActiveOverlay::Source(_)),
        "End then Enter must choose Export"
    );
    assert_eq!(after.lab, walking.lab);
    vcx.simulate_keystrokes("escape");
    let after = snap(&mut vcx, handle);
    assert_eq!(after.overlay, ActiveOverlay::None);
    assert_eq!(after.lab, walking.lab);
}
