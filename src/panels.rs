//! Shared panel action dispatch type and command grouping for Thoughtbox.

use std::sync::Arc;

use gpui::{App, Window};

/// Shared callback invoked when a user interacts with an overlay control.
pub type PanelCallback = Arc<dyn Fn(PanelAction, &mut Window, &mut App)>;

/// Interactive actions emitted by overlay views back to `AppWindow`.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    CloseOverlays,
    CheckUpdatesNow,
    FocusReview(String),
    ApplyReview(String),
    ResolveReview(String),
    RunCommand(String),
    HoverPaletteRow(usize),
    HoverPickerRow(usize),
    ApplyPickerItem(usize),
    HoverContextMenuRow(usize),
    ShareTo(String),
    ExportCopy,
    ExportSave,
    SetLink(String),
    RemoveLink,
}

/// Maps any command id in `DEFAULT_COMMANDS` to its category group matching `keys/catalog.ts`.
pub fn command_group(command: &str) -> &'static str {
    match command {
        "bold" | "italic" | "underline" | "code" | "link" | "heading.1" | "heading.2"
        | "heading.3" | "codeblock" | "quote" | "list.bullet" | "list.number" | "list.task"
        | "task.toggle" | "format.markdown" | "ghost" | "undo" | "redo" | "paste.plain" => {
            "Writing"
        }
        "alternatives"
        | "ai-alternatives"
        | "alternatives.next"
        | "alternatives.previous"
        | "alternates" => "Alternatives",
        "review" | "review.next" | "review.previous" | "review.apply" | "review.resolve"
        | "review.copySkill" => "Review",
        "stash" | "overflow" | "use" | "lab" | "lab.apply" | "lab.walk" => "Overflow & Lens",
        "read" | "source" | "palette" | "view.fontLarger" | "view.fontSmaller"
        | "view.fontReset" | "view.pickTheme" | "view.pickFont" | "shortcuts" => "View",
        "new" | "open" | "save" | "save-as" | "post" | "post.threads" | "post.linkedin"
        | "export.obsidian" | "share" => "File",
        "settings" | "close" | "minimize" | "quit" | "vim.toggle" => "Window & App",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::DEFAULT_COMMANDS;

    #[test]
    fn paste_plain_is_in_writing_and_no_default_command_lands_in_other() {
        assert_eq!(command_group("paste.plain"), "Writing");
        for def in DEFAULT_COMMANDS {
            assert_ne!(
                command_group(def.command),
                "Other",
                "{} fell through to Other",
                def.command
            );
        }
    }
}
