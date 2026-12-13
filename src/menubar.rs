//! Native macOS menu bar mirroring `refs/original/Sources/WriteOn/MainMenu.swift`.
//!
//! Uses GPUI's `Menu` / `MenuItem` API so macOS renders the authentic top menu bar
//! (Thought Box, File, Edit, Format, View, Tools, Window, Help) and dispatches every
//! item directly to the frontmost `Page` or app handler.

use gpui::{App, Menu, MenuItem, SystemMenuType, actions};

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
            name: "Thought Box".into(),
            items: vec![
                MenuItem::action("About Thought Box", AboutApp),
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide Thought Box", HideApp),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit Thought Box", QuitApp),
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
                MenuItem::action("The Lab", ToggleLab),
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
                MenuItem::action("Welcome Document", ShowWelcome),
            ],
            disabled: false,
        },
    ]
}

/// Registers the menu bar and global app-level macOS menu actions.
pub fn install(cx: &mut App) {
    cx.set_menus(menu_bar());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &QuitApp, cx| cx.quit());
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
                "Thought Box",
                "File",
                "Edit",
                "Format",
                "View",
                "Tools",
                "Window",
                "Help"
            ]
        );
    }
}
