//! Native macOS menu bar for Thoughtbox.
//!
//! Uses GPUI's `Menu` / `MenuItem` API so macOS renders the authentic top menu bar
//! (Thoughtbox, File, Edit, Format, View, Tools, Window, Help) and dispatches every
//! item directly to the frontmost `Page` or app handler.

use std::rc::Rc;

use gpui::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, SystemMenuType,
    actions,
};

use crate::design::keycap;
use crate::platform::MACOS;
use crate::prefs::Keybindings;

actions!(
    thoughtbox,
    [
        AboutApp,
        CheckForUpdates,
        OpenSettings,
        HideApp,
        HideOthers,
        ShowAll,
        QuitApp,
        NewWindow,
        OpenFile,
        CloseWindow,
        SaveFile,
        SaveFileAs,
        PostTwitter,
        PostThreads,
        PostLinkedIn,
        ExportObsidian,
        UndoAction,
        RedoAction,
        CutAction,
        CopyAction,
        PasteAction,
        PastePlainAction,
        SelectAllAction,
        ToggleBold,
        ToggleItalic,
        ToggleUnderline,
        ToggleCode,
        EditLink,
        Heading1,
        Heading2,
        Heading3,
        ToggleCodeBlock,
        ToggleQuote,
        ToggleBulletList,
        ToggleNumberedList,
        ToggleTaskList,
        ToggleTaskChecked,
        FormatMarkdown,
        TogglePalette,
        PickTheme,
        PickFont,
        ToggleReadMode,
        ToggleAlternates,
        ToggleOverflow,
        ToggleReview,
        ToggleSource,
        FontLarger,
        FontSmaller,
        FontReset,
        ToggleVim,
        ToggleTranslucent,
        ToggleAlternatives,
        TriggerAiAlternatives,
        ToggleGhost,
        StashOverflow,
        ToggleLab,
        MinimizeWindow,
        ZoomWindow,
        BringAllToFront,
        ShowShortcuts,
        ShowWelcome,
    ]
);

/// Builds the complete macOS menu bar matching `MainMenu.swift`.
pub fn menu_bar() -> Vec<Menu> {
    vec![
        Menu {
            name: "Thoughtbox".into(),
            items: vec![
                MenuItem::action("About Thoughtbox", AboutApp),
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide Thoughtbox", HideApp),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit Thoughtbox", QuitApp),
            ],
            disabled: false,
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New", NewWindow),
                MenuItem::action("Open…", OpenFile),
                MenuItem::separator(),
                MenuItem::action("Close", CloseWindow),
                MenuItem::action("Save…", SaveFile),
                MenuItem::action("Save As…", SaveFileAs),
                MenuItem::separator(),
                MenuItem::action("Post to Twitter", PostTwitter),
                MenuItem::action("Post to Threads", PostThreads),
                MenuItem::action("Post to LinkedIn", PostLinkedIn),
                MenuItem::action("Export to Obsidian", ExportObsidian),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::action("Undo", UndoAction),
                MenuItem::action("Redo", RedoAction),
                MenuItem::separator(),
                MenuItem::action("Cut", CutAction),
                MenuItem::action("Copy", CopyAction),
                MenuItem::action("Paste", PasteAction),
                MenuItem::action("Paste and Match Style", PastePlainAction),
                MenuItem::action("Select All", SelectAllAction),
            ],
            disabled: false,
        },
        Menu {
            name: "Format".into(),
            items: vec![
                MenuItem::action("Bold", ToggleBold),
                MenuItem::action("Italic", ToggleItalic),
                MenuItem::action("Underline", ToggleUnderline),
                MenuItem::action("Inline Code", ToggleCode),
                MenuItem::action("Link", EditLink),
                MenuItem::separator(),
                MenuItem::action("Heading 1", Heading1),
                MenuItem::action("Heading 2", Heading2),
                MenuItem::action("Heading 3", Heading3),
                MenuItem::separator(),
                MenuItem::action("Code Block", ToggleCodeBlock),
                MenuItem::action("Blockquote", ToggleQuote),
                MenuItem::action("Bulleted List", ToggleBulletList),
                MenuItem::action("Numbered List", ToggleNumberedList),
                MenuItem::action("Checklist", ToggleTaskList),
                MenuItem::action("Toggle Checkbox", ToggleTaskChecked),
                MenuItem::separator(),
                MenuItem::action("Format Markdown", FormatMarkdown),
            ],
            disabled: false,
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Command Palette", TogglePalette),
                MenuItem::action("Pick Theme…", PickTheme),
                MenuItem::action("Pick Font…", PickFont),
                MenuItem::separator(),
                MenuItem::action("Read Mode", ToggleReadMode),
                MenuItem::action("Alternates", ToggleAlternates),
                MenuItem::separator(),
                MenuItem::action("Overflow", ToggleOverflow),
                MenuItem::action("Review", ToggleReview),
                MenuItem::action("Export", ToggleSource),
                MenuItem::separator(),
                MenuItem::action("Larger Text", FontLarger),
                MenuItem::action("Smaller Text", FontSmaller),
                MenuItem::action("Default Text Size", FontReset),
                MenuItem::separator(),
                MenuItem::action("Toggle Vim Mode", ToggleVim),
                MenuItem::action("Toggle Translucency", ToggleTranslucent),
            ],
            disabled: false,
        },
        Menu {
            name: "Tools".into(),
            items: vec![
                MenuItem::action("Alternatives", ToggleAlternatives),
                MenuItem::action("AI Alternatives", TriggerAiAlternatives),
                MenuItem::separator(),
                MenuItem::action("Ghost or Revive", ToggleGhost),
                MenuItem::action("Stash in Overflow", StashOverflow),
                MenuItem::separator(),
                MenuItem::action("Lens", ToggleLab),
            ],
            disabled: false,
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Minimize", MinimizeWindow),
                MenuItem::action("Zoom", ZoomWindow),
                MenuItem::separator(),
                MenuItem::action("Bring All to Front", BringAllToFront),
            ],
            disabled: false,
        },
        Menu {
            name: "Help".into(),
            items: vec![
                MenuItem::action("Keyboard Shortcuts", ShowShortcuts),
                MenuItem::action("Tutorial", ShowWelcome),
            ],
            disabled: false,
        },
    ]
}

struct MenusInstalled;
impl Global for MenusInstalled {}

struct SyncedKeybindings(Keybindings);
impl Global for SyncedKeybindings {}

/// Converts a canonical Thoughtbox chord or chord sequence (e.g. `"Cmd+Shift+R"`, `"Cmd+-"`,
/// `"Cmd+Return"`, `"Cmd+Shift+`"`) into a GPUI keybinding string (`"cmd-shift-r"`, `"cmd--"`,
/// `"cmd-enter"`, ``"cmd-shift-`"``).
pub(crate) fn chord_to_gpui(keys: &str) -> String {
    keys.split_whitespace()
        .map(single_chord_to_gpui)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn single_chord_to_gpui(chord: &str) -> String {
    let chord = chord.trim();
    if chord.is_empty() {
        return String::new();
    }
    let (mods_str, raw_key) = if chord == "+" {
        ("", "+")
    } else if let Some(prefix) = chord.strip_suffix("++") {
        (prefix, "+")
    } else if let Some((prefix, key)) = chord.rsplit_once('+') {
        (prefix, key)
    } else {
        ("", chord)
    };
    let mut parts: Vec<String> = Vec::new();
    for m in mods_str.split('+').filter(|p| !p.trim().is_empty()) {
        let mapped = match m.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "ctrl",
            "alt" | "option" | "opt" => "alt",
            "shift" => "shift",
            "cmd" | "command" | "meta" | "super" => "cmd",
            _ => continue,
        };
        parts.push(mapped.to_string());
    }
    let key = match raw_key.trim().to_ascii_lowercase().as_str() {
        "return" | "enter" => "enter".to_string(),
        "escape" | "esc" => "escape".to_string(),
        "tab" => "tab".to_string(),
        "space" => "space".to_string(),
        "backspace" => "backspace".to_string(),
        "delete" | "del" => "delete".to_string(),
        "up" | "arrowup" => "up".to_string(),
        "down" | "arrowdown" => "down".to_string(),
        "left" | "arrowleft" => "left".to_string(),
        "right" | "arrowright" => "right".to_string(),
        "home" => "home".to_string(),
        "end" => "end".to_string(),
        "pageup" => "pageup".to_string(),
        "pagedown" => "pagedown".to_string(),
        other => other.to_string(),
    };
    parts.push(key);
    parts.join("-")
}

fn push_binding(
    out: &mut Vec<KeyBinding>,
    gpui_keys: &str,
    action: Box<dyn Action>,
    predicate: Option<Rc<KeyBindingContextPredicate>>,
    cx: &App,
) {
    if gpui_keys.is_empty() {
        return;
    }
    match KeyBinding::load(gpui_keys, action, predicate, false, None, cx) {
        Ok(binding) => out.push(binding),
        Err(err) => eprintln!("thoughtbox: skipping invalid keybinding {gpui_keys:?}: {err}"),
    }
}

fn push_command_bindings<A: Action + Clone>(
    out: &mut Vec<KeyBinding>,
    bindings: &Keybindings,
    command: &str,
    action: A,
    predicate: Option<Rc<KeyBindingContextPredicate>>,
    cx: &App,
) {
    let keys = bindings.keys_for(command);
    for chord in keycap::prefer_cmd_first(&keys) {
        let gpui_keys = chord_to_gpui(chord);
        push_binding(
            out,
            &gpui_keys,
            Box::new(action.clone()),
            predicate.clone(),
            cx,
        );
    }
}

/// Rebuilds the GPUI keymap from `keybindings.json` + focus-scoped editor/widget bindings and
/// refreshes the macOS menu bar equivalents when installed.
///
/// Global app/window actions (`HideApp`, `HideOthers`, `QuitApp`, `MinimizeWindow`,
/// `CloseWindow`, `OpenSettings`) are bound with context `None` so they work reliably across
/// the main window, Settings, Command Palette, and QuickPicker. All other menu actions are
/// bound under `"MenuDisplay"` so macOS `NSMenu` displays live, accurate equivalents without
/// bypassing `InputRouter` precedence in Vim, Palette, Overflow, or Lab.
pub fn sync_gpui_keymap(bindings: &Keybindings, cx: &mut App) {
    if cx
        .try_global::<SyncedKeybindings>()
        .is_some_and(|prev| prev.0 == *bindings)
    {
        return;
    }
    cx.set_global(SyncedKeybindings(bindings.clone()));
    cx.clear_key_bindings();
    crate::editor_view::keymap::bind_keys(cx);
    crate::text_field::bind_keys(cx);
    crate::ui::link::bind_keys(cx);

    let mut out = Vec::new();
    // On Linux Close is Ctrl+W, which deletes a word in Vim Insert mode.
    let close_ctx = (!MACOS)
        .then(|| KeyBindingContextPredicate::parse("!VimInsert").ok())
        .flatten()
        .map(Rc::new);
    // Global macOS app/window shortcuts (active across main window, Settings, Palette, Picker).
    if MACOS {
        push_binding(&mut out, "cmd-h", Box::new(HideApp), None, cx);
        push_binding(&mut out, "cmd-alt-h", Box::new(HideOthers), None, cx);
    }
    push_command_bindings(&mut out, bindings, "quit", QuitApp, None, cx);
    push_command_bindings(&mut out, bindings, "minimize", MinimizeWindow, None, cx);
    push_command_bindings(&mut out, bindings, "close", CloseWindow, close_ctx, cx);
    push_command_bindings(&mut out, bindings, "settings", OpenSettings, None, cx);

    // Display-only menu bar bindings so every bound macOS menu item shows its live shortcut.
    let menu_ctx = KeyBindingContextPredicate::parse("MenuDisplay")
        .ok()
        .map(Rc::new);
    push_binding(&mut out, "cmd-x", Box::new(CutAction), menu_ctx.clone(), cx);
    push_binding(
        &mut out,
        "cmd-c",
        Box::new(CopyAction),
        menu_ctx.clone(),
        cx,
    );
    push_binding(
        &mut out,
        "cmd-v",
        Box::new(PasteAction),
        menu_ctx.clone(),
        cx,
    );
    push_binding(
        &mut out,
        "cmd-a",
        Box::new(SelectAllAction),
        menu_ctx.clone(),
        cx,
    );

    type ActionFactory = fn() -> Box<dyn Action>;
    let menu_commands: &[(&str, ActionFactory)] = &[
        ("new", || Box::new(NewWindow)),
        ("open", || Box::new(OpenFile)),
        ("save", || Box::new(SaveFile)),
        ("save-as", || Box::new(SaveFileAs)),
        ("post", || Box::new(PostTwitter)),
        ("post.threads", || Box::new(PostThreads)),
        ("post.linkedin", || Box::new(PostLinkedIn)),
        ("export.obsidian", || Box::new(ExportObsidian)),
        ("undo", || Box::new(UndoAction)),
        ("redo", || Box::new(RedoAction)),
        ("paste.plain", || Box::new(PastePlainAction)),
        ("bold", || Box::new(ToggleBold)),
        ("italic", || Box::new(ToggleItalic)),
        ("underline", || Box::new(ToggleUnderline)),
        ("code", || Box::new(ToggleCode)),
        ("link", || Box::new(EditLink)),
        ("heading.1", || Box::new(Heading1)),
        ("heading.2", || Box::new(Heading2)),
        ("heading.3", || Box::new(Heading3)),
        ("codeblock", || Box::new(ToggleCodeBlock)),
        ("quote", || Box::new(ToggleQuote)),
        ("list.bullet", || Box::new(ToggleBulletList)),
        ("list.number", || Box::new(ToggleNumberedList)),
        ("list.task", || Box::new(ToggleTaskList)),
        ("task.toggle", || Box::new(ToggleTaskChecked)),
        ("format.markdown", || Box::new(FormatMarkdown)),
        ("palette", || Box::new(TogglePalette)),
        ("view.pickTheme", || Box::new(PickTheme)),
        ("view.pickFont", || Box::new(PickFont)),
        ("read", || Box::new(ToggleReadMode)),
        ("alternates", || Box::new(ToggleAlternates)),
        ("overflow", || Box::new(ToggleOverflow)),
        ("review", || Box::new(ToggleReview)),
        ("source", || Box::new(ToggleSource)),
        ("view.fontLarger", || Box::new(FontLarger)),
        ("view.fontSmaller", || Box::new(FontSmaller)),
        ("view.fontReset", || Box::new(FontReset)),
        ("vim.toggle", || Box::new(ToggleVim)),
        ("alternatives", || Box::new(ToggleAlternatives)),
        ("ai-alternatives", || Box::new(TriggerAiAlternatives)),
        ("ghost", || Box::new(ToggleGhost)),
        ("stash", || Box::new(StashOverflow)),
        ("lab", || Box::new(ToggleLab)),
        ("shortcuts", || Box::new(ShowShortcuts)),
    ];
    for (command, make_action) in menu_commands {
        let keys = bindings.keys_for(command);
        for chord in keycap::prefer_cmd_first(&keys) {
            let gpui_keys = chord_to_gpui(chord);
            push_binding(&mut out, &gpui_keys, make_action(), menu_ctx.clone(), cx);
        }
    }

    cx.bind_keys(out);
    if !MACOS {
        crate::platform_input::bind_linux_keys(cx);
    }
    if cx.has_global::<MenusInstalled>() {
        cx.set_menus(menu_bar());
    }
}

/// Registers global app-level macOS menu action handlers (safe in both live and test apps).
pub fn register_global_actions(cx: &mut App) {
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &QuitApp, cx| cx.quit());
}

/// Registers the menu bar and global app-level macOS menu actions.
pub fn install(cx: &mut App) {
    register_global_actions(cx);
    cx.set_global(MenusInstalled);
    cx.set_menus(menu_bar());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_has_all_eight_top_level_menus() {
        let menus = menu_bar();
        let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(
            names,
            vec![
                "Thoughtbox",
                "File",
                "Edit",
                "Format",
                "View",
                "Tools",
                "Window",
                "Help"
            ]
        );
        let help = menus.iter().find(|m| m.name.as_ref() == "Help").unwrap();
        let help_labels: Vec<&str> = help
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { name, .. } => Some(name.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(help_labels, vec!["Keyboard Shortcuts", "Tutorial"]);
    }

    #[test]
    fn chord_to_gpui_converts_all_default_commands_and_special_keys() {
        assert_eq!(chord_to_gpui("Cmd+B"), "cmd-b");
        assert_eq!(chord_to_gpui("Cmd+Shift+`"), "cmd-shift-`");
        assert_eq!(chord_to_gpui("Cmd+="), "cmd-=");
        assert_eq!(chord_to_gpui("Cmd+-"), "cmd--");
        assert_eq!(chord_to_gpui("Cmd+,"), "cmd-,");
        assert_eq!(chord_to_gpui("Cmd+Return"), "cmd-enter");
        assert_eq!(chord_to_gpui("Alt+]"), "alt-]");
        assert_eq!(chord_to_gpui("Ctrl+Shift+["), "ctrl-shift-[");
        assert_eq!(chord_to_gpui("Cmd+Alt+H"), "cmd-alt-h");
        for def in crate::prefs::DEFAULT_COMMANDS {
            for &key in def.keys {
                let gpui_str = chord_to_gpui(key);
                assert!(
                    !gpui_str.is_empty(),
                    "empty gpui binding for {} ({key})",
                    def.command
                );
                assert!(
                    gpui::Keystroke::parse_with_os(&gpui_str, gpui::OperatingSystem::Mac).is_ok(),
                    "failed to parse GPUI keystroke {gpui_str:?} for {} ({key})",
                    def.command
                );
            }
        }
    }

    #[gpui::test]
    fn sync_gpui_keymap_binds_global_and_menu_actions_and_updates_on_rebind(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut bindings = Keybindings::default();
            sync_gpui_keymap(&bindings, cx);
            {
                let km = cx.key_bindings();
                let km = km.borrow();
                // Global app/window actions must be bound with no context predicate.
                for action in [
                    Box::new(HideApp) as Box<dyn Action>,
                    Box::new(HideOthers),
                    Box::new(QuitApp),
                    Box::new(MinimizeWindow),
                    Box::new(CloseWindow),
                    Box::new(OpenSettings),
                ] {
                    let list: Vec<_> = km.bindings_for_action(action.as_ref()).collect();
                    assert!(
                        !list.is_empty(),
                        "expected global binding for {}",
                        action.name()
                    );
                    assert!(
                        list[0].predicate().is_none(),
                        "expected global (None) context for {}",
                        action.name()
                    );
                }
                // Representative customizable & Edit menu actions have menu bindings.
                for action in [
                    Box::new(ToggleBold) as Box<dyn Action>,
                    Box::new(Heading1),
                    Box::new(ToggleCodeBlock),
                    Box::new(ToggleSource),
                    Box::new(ToggleReview),
                    Box::new(FontLarger),
                    Box::new(UndoAction),
                    Box::new(CutAction),
                    Box::new(CopyAction),
                    Box::new(PasteAction),
                    Box::new(SelectAllAction),
                ] {
                    assert!(
                        km.bindings_for_action(action.as_ref()).next().is_some(),
                        "expected menu binding for {}",
                        action.name()
                    );
                }
                // Unbound default commands have no menu binding.
                assert!(km.bindings_for_action(&PostTwitter).next().is_none());
            }

            // Rebinding a command updates cx.keymap live.
            bindings.set("bold", &["F8"]).unwrap();
            bindings.set("source", &[]).unwrap();
            sync_gpui_keymap(&bindings, cx);
            let km = cx.key_bindings();
            let km = km.borrow();
            let bold_ks: Vec<String> = km
                .bindings_for_action(&ToggleBold)
                .map(|b| b.keystrokes()[0].key().to_string())
                .collect();
            assert_eq!(bold_ks, vec!["f8"]);
            assert!(km.bindings_for_action(&ToggleSource).next().is_none());
        });
    }
}
