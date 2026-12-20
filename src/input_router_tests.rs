use super::Direction::{Next, Previous};
use super::InputDecision as D;
use super::*;
use crate::lab::{LabMenuKey, LabScopeChoice};

const CLOSED: DrawerVisibility = DrawerVisibility::Closed;
const OPEN: DrawerVisibility = DrawerVisibility::Open;
const ESC: InputKey<'static> = plain("escape");
const TAB: InputKey<'static> = plain("tab");
const SHIFT_TAB: InputKey<'static> = InputKey { shift: true, ..TAB };
const CMD_K: InputKey<'static> = InputKey {
    cmd: true,
    ..plain("k")
};
const CTRL_BRACKET: InputKey<'static> = InputKey {
    ctrl: true,
    ..plain("[")
};
const KEYS: [InputKey<'static>; 12] = [
    ESC,
    TAB,
    SHIFT_TAB,
    plain("enter"),
    CMD_K,
    plain("up"),
    plain("down"),
    plain("left"),
    plain("right"),
    plain("home"),
    plain("end"),
    plain("n"),
];
const MODES: [VimInput; 6] = [
    vim(VimMode::Off),
    vim(VimMode::Normal),
    vim(VimMode::Insert),
    vim(VimMode::Visual),
    vim(VimMode::VisualLine),
    VimInput {
        mode: VimMode::Normal,
        pending: true,
    },
];

const LABS: [LabInput; 5] = [
    LabInput::Idle,
    LabInput::Scanning,
    LabInput::Proposal {
        family: LabFamily::Typos,
        has_items: true,
        caret_item: Some(3),
    },
    LabInput::Walking(LabFamily::Typos),
    LabInput::Failed,
];

const fn plain(name: &str) -> InputKey<'_> {
    InputKey {
        name,
        cmd: false,
        ctrl: false,
        alt: false,
        shift: false,
        function: false,
    }
}

const fn vim(mode: VimMode) -> VimInput {
    VimInput {
        mode,
        pending: false,
    }
}

fn context(
    overlay: Overlay,
    vim: VimInput,
    lab: LabInput,
    key: InputKey<'static>,
) -> InputContext<'static> {
    let (focus, alternatives, lab_menu) = (
        match overlay {
            Overlay::Palette => FocusTarget::PaletteField,
            Overlay::ThemePicker | Overlay::FontPicker => FocusTarget::PickerField,
            Overlay::Link { .. } => FocusTarget::LinkField,
            Overlay::None | Overlay::ContextMenu => FocusTarget::Editor,
            _ => FocusTarget::OverlayCard,
        },
        false,
        false,
    );
    InputContext {
        overlay,
        focus,
        vim,
        lab,
        lab_menu,
        alternatives,
        right_drawer: false,
        has_inline_prediction: false,
        composing: false,
        key,
        command: (key.name == "k" && key.cmd).then_some("lab"),
    }
}

#[test]
fn overlay_by_vim_lab_and_key_precedence_matrix() {
    use D::*;
    use MenuKey::{Activate, First, Last, Step};
    const CARD: [D<'static>; 12] = [
        CloseOverlay,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
    ];
    const PICKER: [D<'static>; 12] = [
        CloseOverlay,
        Consume,
        Consume,
        Pass,
        Consume,
        PickerStep(Previous),
        PickerStep(Next),
        Pass,
        Pass,
        Pass,
        Pass,
        Pass,
    ];
    let layers = [
        (Overlay::Palette, PICKER),
        (Overlay::ThemePicker, PICKER),
        (Overlay::FontPicker, PICKER),
        (Overlay::Shortcuts, CARD),
        (Overlay::LabGuide, CARD),
        (Overlay::Source, CARD),
        (Overlay::Link { existing: true }, CARD),
        (
            Overlay::Share,
            [
                CloseOverlay,
                Pass,
                Pass,
                Menu(Activate),
                Pass,
                Menu(Step(Previous)),
                Menu(Step(Next)),
                Pass,
                Pass,
                Menu(First),
                Menu(Last),
                Pass,
            ],
        ),
        (
            Overlay::ContextMenu,
            [
                CloseOverlay,
                CloseContextAndPass,
                CloseContextAndPass,
                Menu(Activate),
                CloseContextAndPass,
                Menu(Step(Previous)),
                Menu(Step(Next)),
                CloseContextAndPass,
                CloseContextAndPass,
                CloseContextAndPass,
                CloseContextAndPass,
                CloseContextAndPass,
            ],
        ),
    ];
    for (overlay, expected) in layers {
        for mode in MODES {
            for lab in LABS {
                for (key, expected) in KEYS.into_iter().zip(expected) {
                    let ctx = context(overlay, mode, lab, key);
                    let before_gpui = overlay == Overlay::ContextMenu;
                    assert_eq!(
                        InputRouter::intercept(ctx),
                        if before_gpui { expected } else { Pass },
                        "intercept: {ctx:?}"
                    );
                    if !before_gpui {
                        assert_eq!(
                            InputRouter::overlay(overlay, key, ctx.command),
                            expected,
                            "overlay capture: {ctx:?}"
                        );
                    }
                    assert_eq!(
                        InputRouter::bubble(ctx, None),
                        Pass,
                        "covered Lab must not react at the root: {ctx:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn editor_vim_lab_and_key_precedence_matrix() {
    use D::*;
    // Columns: Off, Normal, Insert, Visual, VisualLine, operator pending.
    let modal = [Pass, Vim, Pass, Vim, Vim, Vim];
    let tab_row = [InsertTab, Vim, InsertTab, Vim, Vim, Vim];
    let shift_tab_row = [Consume, Vim, Consume, Vim, Vim, Vim];
    let editor = [
        [Pass, Vim, Vim, Vim, Vim, Vim],
        tab_row,
        shift_tab_row,
        modal,
        [Command("lab"); 6],
        modal,
        modal,
        modal,
        modal,
        modal,
        modal,
        modal,
    ];
    let none = [Pass; 6];
    let scanning_escape = [LabEscape, LabEscape, Pass, Pass, Pass, Pass];
    let item = LabItem {
        index: 3,
        shift: false,
    };
    let walk = LabAction(CardActionKind::Walk);
    let idle = [none; 12];
    let scanning = [
        scanning_escape,
        none,
        none,
        none,
        none,
        none,
        none,
        none,
        none,
        none,
        none,
        none,
    ];
    let proposal = [
        scanning_escape,
        none,
        none,
        [Pass, item, Pass, item, item, item],
        none,
        none,
        none,
        none,
        none,
        none,
        none,
        [walk, walk, Pass, walk, walk, walk],
    ];
    let walking = [
        [LabEscape; 6],
        [Consume; 6],
        none,
        [Consume; 6],
        none,
        [Consume; 6],
        [Consume; 6],
        [Consume; 6],
        [Consume; 6],
        [Consume; 6],
        [Consume; 6],
        [LabAction(CardActionKind::Step(WalkCommand::Next)); 6],
    ];
    for (lab, claims) in LABS
        .into_iter()
        .zip([idle, scanning, proposal, walking, scanning])
    {
        for (i, mode) in MODES.into_iter().enumerate() {
            for ((key, before), local) in KEYS.into_iter().zip(claims).zip(editor) {
                let ctx = context(Overlay::None, mode, lab, key);
                assert_eq!(InputRouter::intercept(ctx), before[i], "intercept: {ctx:?}");
                if before[i] == Pass {
                    assert_eq!(
                        InputRouter::editor(key, mode, false, false, false, CLOSED, ctx.command,),
                        local[i],
                        "editor: {ctx:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn settings_lab_menu_and_sidebars_own_their_focused_keys() {
    use D::*;
    let shift_esc = InputKey { shift: true, ..ESC };
    let ctrl_enter = InputKey {
        ctrl: true,
        ..plain("enter")
    };
    let cmd_enter = InputKey {
        cmd: true,
        ..plain("enter")
    };
    let f8 = plain("f8");
    assert_eq!(InputRouter::settings(ESC, false, false), SettingsEscape);
    assert_eq!(InputRouter::settings(CMD_K, true, true), Pass);
    assert_eq!(
        InputRouter::settings(InputKey { name: "f", ..CMD_K }, true, false),
        SettingsFind
    );
    for key in [TAB, SHIFT_TAB] {
        assert_eq!(InputRouter::settings(key, false, true), Consume);
        assert_eq!(InputRouter::settings(key, false, false), Pass);
    }
    for (chord, command, expected) in [
        ("Escape", None, LabMenuKey::Close),
        ("Cmd+K", Some("lab"), LabMenuKey::Close),
        ("Tab", None, LabMenuKey::Level(1)),
        ("Shift+Tab", None, LabMenuKey::Level(-1)),
        ("Return", None, LabMenuKey::Run),
        ("Down", None, LabMenuKey::Row(1)),
        ("Up", None, LabMenuKey::Row(-1)),
        ("Ctrl+N", None, LabMenuKey::Row(1)),
        ("Ctrl+P", None, LabMenuKey::Row(-1)),
        ("Ctrl+J", None, LabMenuKey::Row(1)),
        ("Ctrl+K", None, LabMenuKey::Row(-1)),
        ("Left", None, LabMenuKey::Scope(LabScopeChoice::Selection)),
    ] {
        assert_eq!(InputRouter::lab_menu(true, chord, command), expected);
    }
    assert_eq!(
        InputRouter::sidebar(FocusTarget::AlternativesRow(2), shift_esc, None, None),
        CloseAlternatives
    );
    assert_eq!(
        InputRouter::sidebar(FocusTarget::OverflowField, ESC, None, None),
        Pass
    );
    // Overflow "use" respects resolved command ID (default Cmd+Return or any rebind like F8)
    // and never triggers on hardcoded Ctrl+Return when unbound.
    assert_eq!(
        InputRouter::sidebar(
            FocusTarget::OverflowField,
            cmd_enter,
            Some("Cmd+Return"),
            Some("use")
        ),
        OverflowUse
    );
    assert_eq!(
        InputRouter::sidebar(FocusTarget::OverflowField, f8, Some("F8"), Some("use")),
        OverflowUse
    );
    assert_eq!(
        InputRouter::sidebar(
            FocusTarget::OverflowField,
            ctrl_enter,
            Some("Ctrl+Return"),
            None
        ),
        Pass
    );
    assert_eq!(
        InputRouter::sidebar(
            FocusTarget::AlternativesRow(0),
            cmd_enter,
            Some("Cmd+Return"),
            Some("use")
        ),
        Pass
    );
    assert_eq!(
        InputRouter::sidebar(
            FocusTarget::OverflowField,
            CMD_K,
            Some("Cmd+K"),
            Some("lab")
        ),
        Command("lab")
    );
    assert_eq!(
        InputRouter::sidebar(
            FocusTarget::OverflowField,
            InputKey { name: "z", ..CMD_K },
            Some("Cmd+Z"),
            Some("undo")
        ),
        Pass
    );
    assert_eq!(TAB.tab_direction(), Some(Next));
    assert_eq!(SHIFT_TAB.tab_direction(), Some(Previous));

    // ReviewPanel focused keys: arrows/j/k/Ctrl+N/P/J/K step cards, Return applies,
    // e resolves, Esc closes, and global commands (including Cmd+Z undo) pass through.
    assert_eq!(InputRouter::review_panel(ESC, None), CloseRightDrawer);
    for (key, expected) in [
        (plain("down"), Review(ReviewKey::Step(Next))),
        (plain("up"), Review(ReviewKey::Step(Previous))),
        (plain("j"), Review(ReviewKey::Step(Next))),
        (plain("k"), Review(ReviewKey::Step(Previous))),
        (
            InputKey {
                ctrl: true,
                ..plain("n")
            },
            Review(ReviewKey::Step(Next)),
        ),
        (
            InputKey {
                ctrl: true,
                ..plain("p")
            },
            Review(ReviewKey::Step(Previous)),
        ),
        (plain("enter"), Review(ReviewKey::Apply)),
        (plain("return"), Review(ReviewKey::Apply)),
        (plain("e"), Review(ReviewKey::Resolve)),
    ] {
        assert_eq!(
            InputRouter::review_panel(key, None),
            expected,
            "key={key:?}"
        );
    }
    assert_eq!(
        InputRouter::review_panel(InputKey { name: "z", ..CMD_K }, Some("undo")),
        Command("undo")
    );
    assert_eq!(InputRouter::review_panel(cmd_enter, Some("use")), Pass);
}

#[test]
fn escape_chain_preserves_ime_pending_and_focus_exceptions() {
    use D::*;
    let mut ctx = context(Overlay::None, vim(VimMode::Insert), LabInput::Idle, ESC);
    ctx.alternatives = true;
    assert_eq!(InputRouter::intercept(ctx), CloseAlternatives);
    ctx.lab = LabInput::Scanning;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    ctx.lab_menu = true;
    assert_eq!(InputRouter::bubble(ctx, None), CloseLabMenu);
    ctx.lab_menu = false;
    ctx.alternatives = false;
    ctx.key = CTRL_BRACKET;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    assert_eq!(
        InputRouter::editor(ctx.key, ctx.vim, false, false, false, CLOSED, None,),
        Vim
    );
    ctx.vim = vim(VimMode::Normal);
    ctx.key = ESC;
    ctx.composing = true;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    assert_eq!(
        InputRouter::editor(ctx.key, ctx.vim, true, false, false, CLOSED, None,),
        Pass
    );
    ctx.composing = false;
    ctx.focus = FocusTarget::OverflowField;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    assert_eq!(InputRouter::bubble(ctx, None), LabEscape);
    assert_eq!(
        InputRouter::lab_card(InputKey { shift: true, ..ESC }, None, None),
        LabEscape
    );
}

#[test]
fn inline_prediction_key_precedence_matrix() {
    use D::*;
    use PredictionKey::{Accept, Dismiss, Trigger};

    let opt_esc = InputKey { alt: true, ..ESC };
    let f5 = plain("f5");

    // Non-Vim mode with active prediction: Tab accepts (beats internal InsertTab), Esc dismisses,
    // Option+Esc / F5 trigger/cycle, Shift+Tab retains editor focus (Consume).
    assert_eq!(
        InputRouter::editor(TAB, vim(VimMode::Off), false, true, false, CLOSED, None,),
        Prediction(Accept)
    );
    assert_eq!(
        InputRouter::editor(ESC, vim(VimMode::Off), false, true, false, CLOSED, None,),
        Prediction(Dismiss)
    );
    assert_eq!(
        InputRouter::editor(
            SHIFT_TAB,
            vim(VimMode::Off),
            false,
            true,
            false,
            CLOSED,
            None,
        ),
        Consume
    );
    assert_eq!(
        InputRouter::editor(
            opt_esc,
            vim(VimMode::Off),
            false,
            false,
            false,
            CLOSED,
            None,
        ),
        Prediction(Trigger)
    );
    assert_eq!(
        InputRouter::editor(f5, vim(VimMode::Off), false, true, false, CLOSED, None,),
        Prediction(Trigger)
    );
    // Without an active prediction, Tab inserts a tab internally and Esc passes.
    assert_eq!(
        InputRouter::editor(TAB, vim(VimMode::Off), false, false, false, CLOSED, None,),
        InsertTab
    );
    assert_eq!(
        InputRouter::editor(ESC, vim(VimMode::Off), false, false, false, CLOSED, None,),
        Pass
    );

    // Vim Insert mode: Tab accepts prediction, Option+Esc triggers, but Esc still exits to Normal!
    assert_eq!(
        InputRouter::editor(TAB, vim(VimMode::Insert), false, true, false, CLOSED, None,),
        Prediction(Accept)
    );
    assert_eq!(
        InputRouter::editor(ESC, vim(VimMode::Insert), false, true, false, CLOSED, None,),
        Vim
    );
    assert_eq!(
        InputRouter::editor(
            opt_esc,
            vim(VimMode::Insert),
            false,
            false,
            false,
            CLOSED,
            None,
        ),
        Prediction(Trigger)
    );

    // Vim modal modes (Normal / Visual / VisualLine): predictions never hijack Tab/Esc/Option+Esc.
    for mode in [
        vim(VimMode::Normal),
        vim(VimMode::Visual),
        vim(VimMode::VisualLine),
    ] {
        assert_eq!(
            InputRouter::editor(TAB, mode, false, true, false, CLOSED, None),
            Vim
        );
        assert_eq!(
            InputRouter::editor(ESC, mode, false, true, false, CLOSED, None),
            Vim
        );
        assert_eq!(
            InputRouter::editor(opt_esc, mode, false, true, false, CLOSED, None,),
            Vim
        );
    }

    // Active IME composition always yields to IME first.
    assert_eq!(
        InputRouter::editor(TAB, vim(VimMode::Off), true, true, false, CLOSED, None,),
        Pass
    );
    assert_eq!(
        InputRouter::editor(ESC, vim(VimMode::Off), true, true, false, CLOSED, None,),
        Pass
    );
}

#[test]
fn table_tab_routing_respects_prediction_and_vim_precedence() {
    use D::*;
    use Direction::{Next, Previous};
    use PredictionKey::Accept;

    // Inside a table in normal editing or Vim Insert: Tab / Shift+Tab navigate cells.
    for mode in [vim(VimMode::Off), vim(VimMode::Insert)] {
        assert_eq!(
            InputRouter::editor(TAB, mode, false, false, true, CLOSED, None,),
            TableTab(Next)
        );
        assert_eq!(
            InputRouter::editor(SHIFT_TAB, mode, false, false, true, CLOSED, None,),
            TableTab(Previous)
        );
        // Active inline prediction still takes precedence over Tab, while Shift+Tab still steps back.
        assert_eq!(
            InputRouter::editor(TAB, mode, false, true, true, CLOSED, None),
            Prediction(Accept)
        );
        assert_eq!(
            InputRouter::editor(SHIFT_TAB, mode, false, true, true, CLOSED, None,),
            TableTab(Previous)
        );
    }
    // Vim modal mode still owns Tab/Shift+Tab for cycling Alternatives.
    assert_eq!(
        InputRouter::editor(TAB, vim(VimMode::Normal), false, false, true, CLOSED, None,),
        Vim
    );
    assert_eq!(
        InputRouter::editor(
            SHIFT_TAB,
            vim(VimMode::Normal),
            false,
            false,
            true,
            CLOSED,
            None,
        ),
        Vim
    );
}

#[test]
fn unified_list_nav_and_rebound_modal_closes() {
    use D::*;
    let ctrl = |name: &'static str| InputKey {
        ctrl: true,
        ..plain(name)
    };
    let next_keys = [plain("down"), ctrl("n"), ctrl("j")];
    let prev_keys = [plain("up"), ctrl("p"), ctrl("k")];

    for overlay in [Overlay::Palette, Overlay::ThemePicker, Overlay::FontPicker] {
        for k in next_keys {
            assert_eq!(InputRouter::overlay(overlay, k, None), PickerStep(Next));
        }
        for k in prev_keys {
            assert_eq!(InputRouter::overlay(overlay, k, None), PickerStep(Previous));
        }
    }
    for overlay in [Overlay::ContextMenu, Overlay::Share] {
        for k in next_keys {
            assert_eq!(
                InputRouter::overlay(overlay, k, None),
                Menu(MenuKey::Step(Next))
            );
        }
        for k in prev_keys {
            assert_eq!(
                InputRouter::overlay(overlay, k, None),
                Menu(MenuKey::Step(Previous))
            );
        }
    }

    // Modal closes and Settings open follow resolved command IDs rather than hardcoded Cmd+P/L/,.
    let cmd_p = InputKey {
        cmd: true,
        ..plain("p")
    };
    let cmd_l = InputKey {
        cmd: true,
        ..plain("l")
    };
    let cmd_comma = InputKey {
        cmd: true,
        ..plain(",")
    };
    let f9 = plain("f9");
    assert_eq!(InputRouter::overlay(Overlay::Palette, cmd_p, None), Consume);
    assert_eq!(
        InputRouter::overlay(Overlay::Palette, f9, Some("palette")),
        CloseOverlay
    );
    assert_eq!(
        InputRouter::overlay(Overlay::Palette, cmd_comma, None),
        Consume
    );
    assert_eq!(
        InputRouter::overlay(Overlay::Palette, f9, Some("settings")),
        Command("settings")
    );
    assert_eq!(
        InputRouter::overlay(Overlay::Link { existing: false }, cmd_l, None),
        Pass
    );
    assert_eq!(
        InputRouter::overlay(Overlay::Link { existing: false }, f9, Some("link")),
        CloseOverlay
    );
}

#[test]
fn right_drawer_escape_precedence_and_overflow_smart_escape_matrix() {
    use D::*;
    use OverflowEscAction as O;

    // Main editor focused while a right drawer (Overflow or Review) is open:
    // Esc closes the right drawer ONLY when no higher-precedence layer/mode consumes it.
    let mut ctx = context(Overlay::None, vim(VimMode::Off), LabInput::Idle, ESC);
    ctx.right_drawer = true;
    assert_eq!(InputRouter::intercept(ctx), CloseRightDrawer);

    // Inline prediction beats right drawer in Vim Off.
    ctx.has_inline_prediction = true;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    ctx.has_inline_prediction = false;

    // Vim Normal (no pending) closes right drawer; Insert / Visual / VisualLine / pending yield to Vim first.
    ctx.vim = vim(VimMode::Normal);
    assert_eq!(InputRouter::intercept(ctx), CloseRightDrawer);
    for mode in [
        vim(VimMode::Insert),
        vim(VimMode::Visual),
        vim(VimMode::VisualLine),
        VimInput {
            mode: VimMode::Normal,
            pending: true,
        },
    ] {
        ctx.vim = mode;
        assert_eq!(
            InputRouter::intercept(ctx),
            Pass,
            "vim mode {mode:?} must consume Esc before right drawer"
        );
    }

    // Alternatives left drawer closes before right drawer; Lab / LabMenu / Overlay / IME beat right drawer.
    ctx.vim = vim(VimMode::Off);
    ctx.alternatives = true;
    assert_eq!(InputRouter::intercept(ctx), CloseAlternatives);
    ctx.alternatives = false;

    ctx.lab = LabInput::Scanning;
    assert_eq!(InputRouter::intercept(ctx), LabEscape);
    ctx.lab = LabInput::Idle;

    ctx.lab_menu = true;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    ctx.lab_menu = false;

    ctx.composing = true;
    assert_eq!(InputRouter::intercept(ctx), Pass);
    ctx.composing = false;

    // Option+Esc (prediction trigger) never closes the right drawer on intercept or bubble.
    ctx.key = InputKey { alt: true, ..ESC };
    assert_eq!(InputRouter::intercept(ctx), Pass);
    assert_eq!(InputRouter::bubble(ctx, None), Pass);

    // Overflow smart Esc cascade (Vim ON vs OFF, selection vs no selection, pending vs idle).
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Insert), false),
        O::VimEscape
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Insert), true),
        O::VimEscape
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Visual), true),
        O::VimEscape
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::VisualLine), true),
        O::VimEscape
    );
    assert_eq!(
        InputRouter::overflow_escape(
            VimInput {
                mode: VimMode::Normal,
                pending: true
            },
            false
        ),
        O::VimEscape
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Normal), true),
        O::ClearSelection
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Normal), false),
        O::CloseDrawer
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Off), true),
        O::ClearSelection
    );
    assert_eq!(
        InputRouter::overflow_escape(vim(VimMode::Off), false),
        O::CloseDrawer
    );
}

#[test]
fn lab_walk_routes_lower_and_shifted_keys_in_all_vim_modes_and_focus_targets() {
    use D::*;
    let cases = [
        ("f", WalkCommand::Fix),
        ("k", WalkCommand::Keep),
        ("n", WalkCommand::Next),
        ("p", WalkCommand::Prev),
    ];
    for focus in [FocusTarget::Editor, FocusTarget::LabCard] {
        for mode in MODES {
            for (name, cmd) in cases {
                for shift in [false, true] {
                    let mut ctx = context(
                        Overlay::None,
                        mode,
                        LabInput::Walking(LabFamily::Typos),
                        InputKey {
                            shift,
                            ..plain(name)
                        },
                    );
                    ctx.focus = focus;
                    assert_eq!(
                        InputRouter::intercept(ctx),
                        LabAction(CardActionKind::Step(cmd)),
                        "focus={focus:?} mode={mode:?} key={name} shift={shift}"
                    );
                }
            }
            // Shift+Tab must still pass through intercept without matching a walk key.
            let mut tab_ctx = context(
                Overlay::None,
                mode,
                LabInput::Walking(LabFamily::Typos),
                SHIFT_TAB,
            );
            tab_ctx.focus = focus;
            assert_eq!(InputRouter::intercept(tab_ctx), Pass);
        }
    }
}

#[test]
fn alt_shift_f_resolves_format_markdown_in_all_vim_modes_and_blocks_overlays_and_ime() {
    use D::*;
    let alt_shift_f = InputKey {
        alt: true,
        shift: true,
        ..plain("f")
    };

    // Resolves to Command("format.markdown") across all 6 VimInput modes in Editor focus
    // (both outside and inside tables).
    for mode in MODES {
        for in_table in [false, true] {
            assert_eq!(
                InputRouter::editor(
                    alt_shift_f,
                    mode,
                    false,
                    false,
                    in_table,
                    CLOSED,
                    Some("format.markdown"),
                ),
                Command("format.markdown"),
                "Alt+Shift+F must trigger format.markdown in mode={mode:?} in_table={in_table}"
            );
            // Must NOT trigger during IME composition.
            assert_eq!(
                InputRouter::editor(
                    alt_shift_f,
                    mode,
                    true,
                    false,
                    in_table,
                    CLOSED,
                    Some("format.markdown"),
                ),
                Pass,
                "Alt+Shift+F must pass through during IME composition in mode={mode:?}"
            );
        }
    }

    // Must NOT trigger when any modal overlay is open.
    for overlay in [
        Overlay::Palette,
        Overlay::ThemePicker,
        Overlay::FontPicker,
        Overlay::Link { existing: false },
        Overlay::Shortcuts,
        Overlay::Source,
        Overlay::Share,
        Overlay::ContextMenu,
    ] {
        let mut ctx = context(overlay, vim(VimMode::Off), LabInput::Idle, alt_shift_f);
        ctx.command = Some("format.markdown");
        let decision = InputRouter::intercept(ctx);
        assert_ne!(
            decision,
            Command("format.markdown"),
            "Alt+Shift+F must not trigger format.markdown in overlay={overlay:?}"
        );
    }
}

#[test]
fn checklist_and_toggle_checkbox_shortcuts_resolve_in_editor_and_block_ime_and_overlays() {
    use D::*;
    let cases = [
        (
            InputKey {
                cmd: true,
                shift: true,
                ..plain("6")
            },
            "list.task",
        ),
        (
            InputKey {
                cmd: true,
                shift: true,
                ..plain("l")
            },
            "task.toggle",
        ),
    ];

    for (key, cmd) in cases {
        for mode in MODES {
            for in_table in [false, true] {
                assert_eq!(
                    InputRouter::editor(key, mode, false, false, in_table, CLOSED, Some(cmd),),
                    Command(cmd),
                    "{cmd} must trigger in mode={mode:?} in_table={in_table}"
                );
                assert_eq!(
                    InputRouter::editor(key, mode, true, false, in_table, CLOSED, Some(cmd),),
                    Pass,
                    "{cmd} must pass through during IME composition in mode={mode:?}"
                );
            }
        }
        for overlay in [
            Overlay::Palette,
            Overlay::ThemePicker,
            Overlay::FontPicker,
            Overlay::Link { existing: false },
            Overlay::Shortcuts,
            Overlay::Source,
            Overlay::Share,
            Overlay::ContextMenu,
        ] {
            let mut ctx = context(overlay, vim(VimMode::Off), LabInput::Idle, key);
            ctx.command = Some(cmd);
            assert_ne!(
                InputRouter::intercept(ctx),
                Command(cmd),
                "{cmd} must not trigger in overlay={overlay:?}"
            );
        }
    }
}

#[test]
fn overflow_use_in_editor_requires_open_overflow_pane() {
    use D::*;
    let cmd_enter = InputKey {
        cmd: true,
        ..plain("enter")
    };
    let f8 = plain("f8");

    for key in [cmd_enter, f8] {
        for mode in MODES {
            for in_table in [false, true] {
                assert_eq!(
                    InputRouter::editor(key, mode, false, false, in_table, CLOSED, Some("use"),),
                    Consume,
                    "closed Overflow must consume 'use' without running command or leaking newline (key={key:?}, mode={mode:?}, in_table={in_table})"
                );
                assert_eq!(
                    InputRouter::editor(key, mode, false, false, in_table, OPEN, Some("use"),),
                    Command("use"),
                    "open Overflow must allow 'use' in editor (key={key:?}, mode={mode:?}, in_table={in_table})"
                );
                assert_eq!(
                    InputRouter::editor(key, mode, true, false, in_table, CLOSED, Some("use"),),
                    Pass,
                    "IME composition must still pass through"
                );
            }
        }
        assert_eq!(
            InputRouter::lab_card(key, None, Some("use")),
            Consume,
            "LabCard must never dispatch overflow 'use'"
        );
    }
}
