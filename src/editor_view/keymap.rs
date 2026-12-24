//! Focus-scoped GPUI actions and keybindings ported from `refs/quiet-md/src/editor/keymap.rs`.
//!
//! Each surface declares its own `key_context(...)` (`"Editor"`, `"EditorVim"`,
//! `"TextField"`, `"Dialog"`), so GPUI's focus tree guarantees keys only fire on the focused
//! surface and never leak into the document editor when a sidebar or modal is active.

use gpui::*;

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        LineStart,
        LineEnd,
        SelectLineStart,
        SelectLineEnd,
        DocStart,
        DocEnd,
        SelectToDocStart,
        SelectToDocEnd,
        PageUp,
        PageDown,
        Backspace,
        Delete,
        DeleteWordBack,
        DeleteWordForward,
        DeleteToLineStart,
        Enter,
        SelectAll,
        Copy,
        Cut,
        Paste,
    ]
);

pub fn bind_keys(cx: &mut App) {
    // Movement, selection, and copy in `"Editor"` (both Edit Mode and distraction-free Read Mode).
    let ed = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("left", MoveLeft, ed),
        KeyBinding::new("right", MoveRight, ed),
        KeyBinding::new("up", MoveUp, ed),
        KeyBinding::new("down", MoveDown, ed),
        KeyBinding::new("shift-left", SelectLeft, ed),
        KeyBinding::new("shift-right", SelectRight, ed),
        KeyBinding::new("shift-up", SelectUp, ed),
        KeyBinding::new("shift-down", SelectDown, ed),
        KeyBinding::new("alt-left", WordLeft, ed),
        KeyBinding::new("alt-right", WordRight, ed),
        KeyBinding::new("alt-shift-left", SelectWordLeft, ed),
        KeyBinding::new("alt-shift-right", SelectWordRight, ed),
        KeyBinding::new("cmd-left", LineStart, ed),
        KeyBinding::new("cmd-right", LineEnd, ed),
        KeyBinding::new("home", LineStart, ed),
        KeyBinding::new("end", LineEnd, ed),
        KeyBinding::new("cmd-shift-left", SelectLineStart, ed),
        KeyBinding::new("cmd-shift-right", SelectLineEnd, ed),
        KeyBinding::new("shift-home", SelectLineStart, ed),
        KeyBinding::new("shift-end", SelectLineEnd, ed),
        KeyBinding::new("cmd-up", DocStart, ed),
        KeyBinding::new("cmd-down", DocEnd, ed),
        KeyBinding::new("cmd-shift-up", SelectToDocStart, ed),
        KeyBinding::new("cmd-shift-down", SelectToDocEnd, ed),
        KeyBinding::new("pageup", PageUp, ed),
        KeyBinding::new("pagedown", PageDown, ed),
        KeyBinding::new("cmd-a", SelectAll, ed),
        KeyBinding::new("cmd-c", Copy, ed),
    ]);

    // Vim Normal/Visual/VisualLine keep standard Cmd+C/X/V/A without
    // swallowing other macOS Cmd+* chords (e.g., Cmd+H). `Editor` itself ignores
    // Cut/Paste in Vim Normal mode and applies them in Visual/VisualLine replace.
    let vim = Some("EditorVim");
    cx.bind_keys([
        KeyBinding::new("cmd-a", SelectAll, vim),
        KeyBinding::new("cmd-c", Copy, vim),
        KeyBinding::new("cmd-x", Cut, vim),
        KeyBinding::new("cmd-v", Paste, vim),
    ]);

    // Editing actions bind ONLY to `"Editor"` (never `"EditorVim"`, `"TextField"`, or `"Dialog"`).
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ed),
        KeyBinding::new("shift-backspace", Backspace, ed),
        KeyBinding::new("delete", Delete, ed),
        KeyBinding::new("alt-backspace", DeleteWordBack, ed),
        KeyBinding::new("alt-delete", DeleteWordForward, ed),
        KeyBinding::new("cmd-backspace", DeleteToLineStart, ed),
        KeyBinding::new("enter", Enter, ed),
        KeyBinding::new("cmd-x", Cut, ed),
        KeyBinding::new("cmd-v", Paste, ed),
    ]);
}

/// Word-wise and document keys as Linux editors have them.
pub(crate) fn bind_linux_keys(cx: &mut App) {
    let ed = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("ctrl-left", WordLeft, ed),
        KeyBinding::new("ctrl-right", WordRight, ed),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, ed),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, ed),
        KeyBinding::new("ctrl-backspace", DeleteWordBack, ed),
        KeyBinding::new("ctrl-delete", DeleteWordForward, ed),
        KeyBinding::new("ctrl-home", DocStart, ed),
        KeyBinding::new("ctrl-end", DocEnd, ed),
        KeyBinding::new("ctrl-shift-home", SelectToDocStart, ed),
        KeyBinding::new("ctrl-shift-end", SelectToDocEnd, ed),
    ]);
}
