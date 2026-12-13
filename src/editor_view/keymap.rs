//! Focus-scoped GPUI actions and keybindings ported from `refs/quiet-md/src/editor/keymap.rs`.
//!
//! Each surface declares its own `key_context(...)` (`"Editor"`, `"EditorRO"`, `"EditorVim"`,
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
        Undo,
        Redo,
    ]
);

pub fn bind_keys(cx: &mut App) {
    // Movement, selection, and copy work in Editor and Read-Only Editor.
    for c in [Some("Editor"), Some("EditorRO")] {
        cx.bind_keys([
            KeyBinding::new("left", MoveLeft, c),
            KeyBinding::new("right", MoveRight, c),
            KeyBinding::new("up", MoveUp, c),
            KeyBinding::new("down", MoveDown, c),
            KeyBinding::new("shift-left", SelectLeft, c),
            KeyBinding::new("shift-right", SelectRight, c),
            KeyBinding::new("shift-up", SelectUp, c),
            KeyBinding::new("shift-down", SelectDown, c),
            KeyBinding::new("alt-left", WordLeft, c),
            KeyBinding::new("alt-right", WordRight, c),
            KeyBinding::new("alt-shift-left", SelectWordLeft, c),
            KeyBinding::new("alt-shift-right", SelectWordRight, c),
            KeyBinding::new("cmd-left", LineStart, c),
            KeyBinding::new("cmd-right", LineEnd, c),
            KeyBinding::new("home", LineStart, c),
            KeyBinding::new("end", LineEnd, c),
            KeyBinding::new("cmd-shift-left", SelectLineStart, c),
            KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
            KeyBinding::new("shift-home", SelectLineStart, c),
            KeyBinding::new("shift-end", SelectLineEnd, c),
            KeyBinding::new("cmd-up", DocStart, c),
            KeyBinding::new("cmd-down", DocEnd, c),
            KeyBinding::new("cmd-shift-up", SelectToDocStart, c),
            KeyBinding::new("cmd-shift-down", SelectToDocEnd, c),
            KeyBinding::new("pageup", PageUp, c),
            KeyBinding::new("pagedown", PageDown, c),
            KeyBinding::new("cmd-a", SelectAll, c),
            KeyBinding::new("cmd-c", Copy, c),
        ]);
    }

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

    // Editing actions bind ONLY to `"Editor"` (never `"EditorRO"`, `"EditorVim"`, `"TextField"`, or `"Dialog"`).
    let ed = Some("Editor");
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
        KeyBinding::new("cmd-z", Undo, ed),
        KeyBinding::new("cmd-shift-z", Redo, ed),
    ]);
}
