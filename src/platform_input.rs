//! Keyboard and mouse conventions: Cmd is the primary modifier on macOS, Ctrl on Linux.
//!
//! Bindings are written once, with `Cmd`. On Linux a pressed `Ctrl` chord also finds its
//! `Cmd` binding, and every GPUI `cmd-` binding gets a `ctrl-` twin.

use gpui::{Action, App, KeyBinding, Keystroke, Modifiers};

use crate::platform::{MACOS, ctrl_as_cmd};
use crate::prefs::Keybindings;

/// Exactly the platform's primary modifier, whatever Shift and Alt do.
pub(crate) fn primary_held(m: &Modifiers) -> bool {
    primary_held_on(MACOS, m)
}

fn primary_held_on(macos: bool, m: &Modifiers) -> bool {
    if macos {
        m.platform && !m.control
    } else {
        m.platform != m.control
    }
}

/// Control+Click is a right-click on macOS only.
pub(crate) fn secondary_click(m: &Modifiers) -> bool {
    MACOS && m.control && !m.platform
}

/// `(cmd, ctrl)` as the input router should see them.
pub(crate) fn router_modifiers(ks: &Keystroke) -> (bool, bool) {
    router_modifiers_on(MACOS, ks)
}

fn router_modifiers_on(macos: bool, ks: &Keystroke) -> (bool, bool) {
    let m = ks.modifiers;
    // Every other Ctrl key keeps its Vim or list-navigation meaning.
    let is_cmd_key = matches!(
        ks.key.as_str(),
        "enter"
            | "return"
            | "backspace"
            | "left"
            | "right"
            | "a"
            | "c"
            | "f"
            | "m"
            | "q"
            | "v"
            | "x"
            | "z"
    );
    if !macos && m.control && !m.platform && is_cmd_key {
        (true, false)
    } else {
        (m.platform, m.control)
    }
}

/// The spelling a pressed chord is stored and compared under.
pub(crate) fn canonical_chord(chord: String) -> String {
    if MACOS {
        return chord;
    }
    ctrl_as_cmd(&chord).unwrap_or(chord)
}

/// The command bound to `chord`. An explicit `Ctrl` binding beats the `Cmd` one it stands for.
pub(crate) fn command_for_scope<'a>(
    bindings: &'a Keybindings,
    chord: &str,
    scope: &str,
) -> Option<&'a str> {
    command_on(MACOS, bindings, chord, scope)
}

fn command_on(
    macos: bool,
    bindings: &Keybindings,
    chord: &str,
    scope: &str,
) -> Option<&'static str> {
    bindings.command_for_scope(chord, scope).or_else(|| {
        let cmd = (!macos).then(|| ctrl_as_cmd(chord)).flatten()?;
        bindings.command_for_scope(&cmd, scope)
    })
}

/// Gives every `cmd-` binding a `ctrl-` twin, then the word-wise keys Linux editors use.
/// Later bindings win, so the word-wise keys replace the twins they collide with.
pub(crate) fn bind_linux_keys(cx: &mut App) {
    let twins: Vec<KeyBinding> = {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap
            .bindings()
            .filter_map(|b| {
                let keys = b
                    .keystrokes()
                    .iter()
                    .map(|k| ctrl_twin(k.inner()))
                    .collect::<Option<Vec<_>>>()?
                    .join(" ");
                load(&keys, b.action().boxed_clone(), b.predicate(), cx)
            })
            .collect()
    };
    cx.bind_keys(twins);
    crate::editor_view::keymap::bind_linux_keys(cx);
    crate::text_field::bind_linux_keys(cx);
}

fn load(
    keys: &str,
    action: Box<dyn Action>,
    predicate: Option<std::rc::Rc<gpui::KeyBindingContextPredicate>>,
    cx: &App,
) -> Option<KeyBinding> {
    KeyBinding::load(keys, action, predicate, false, None, cx)
        .inspect_err(|err| eprintln!("thoughtbox: skipping keybinding {keys:?}: {err}"))
        .ok()
}

/// `cmd-shift-k` as `ctrl-shift-k`; `None` for keys that do not use Cmd alone.
fn ctrl_twin(ks: &Keystroke) -> Option<String> {
    let m = ks.modifiers;
    if !m.platform || m.control {
        return None;
    }
    let alt = if m.alt { "alt-" } else { "" };
    let shift = if m.shift { "shift-" } else { "" };
    Some(format!("ctrl-{alt}{shift}{}", ks.key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(keys: &'static str) -> Keystroke {
        Keystroke::parse(keys).unwrap()
    }

    #[test]
    fn ctrl_is_primary_on_linux_and_cmd_on_macos() {
        let (ctrl, cmd) = (key("ctrl-c").modifiers, key("cmd-c").modifiers);
        assert!(primary_held_on(false, &ctrl) && !primary_held_on(true, &ctrl));
        assert!(primary_held_on(true, &cmd));
        assert!(!primary_held_on(false, &key("ctrl-cmd-c").modifiers));
    }

    #[test]
    fn linux_ctrl_reaches_cmd_bindings_but_an_explicit_ctrl_binding_wins() {
        let mut keys = Keybindings::default();
        let found = |keys: &Keybindings, macos, chord| command_on(macos, keys, chord, "global");
        assert_eq!(found(&keys, false, "Ctrl+K"), Some("lab"));
        assert_eq!(found(&keys, false, "Cmd+K"), Some("lab"));
        assert_eq!(found(&keys, true, "Ctrl+K"), None);
        keys.set("read", &["Ctrl+K"]).unwrap();
        assert_eq!(found(&keys, false, "Ctrl+K"), Some("read"));
    }

    #[test]
    fn the_router_keeps_ctrl_for_vim_and_lists() {
        assert_eq!(
            router_modifiers_on(false, &key("ctrl-enter")),
            (true, false)
        );
        assert_eq!(router_modifiers_on(true, &key("ctrl-enter")), (false, true));
        for vim in ["ctrl-u", "ctrl-d", "ctrl-r", "ctrl-[", "ctrl-w", "ctrl-n"] {
            assert_eq!(router_modifiers_on(false, &key(vim)), (false, true));
        }
    }

    #[test]
    fn ctrl_twins_keep_the_other_modifiers() {
        assert_eq!(
            ctrl_twin(&key("cmd-shift-k")).as_deref(),
            Some("ctrl-shift-k")
        );
        assert_eq!(ctrl_twin(&key("cmd--")).as_deref(), Some("ctrl--"));
        assert_eq!(ctrl_twin(&key("alt-]")), None);
        assert_eq!(ctrl_twin(&key("ctrl-cmd-q")), None);
    }

    #[gpui::test]
    fn every_cmd_binding_gets_a_ctrl_twin(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::menubar::sync_gpui_keymap(&Keybindings::default(), cx);
            bind_linux_keys(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let bound: std::collections::HashSet<String> = keymap
                .bindings()
                .map(|b| {
                    format!("{:?}", b.keystrokes()[0].inner().modifiers) + b.keystrokes()[0].key()
                })
                .collect();
            for b in keymap.bindings() {
                if let Some(twin) = ctrl_twin(b.keystrokes()[0].inner()) {
                    let twin =
                        Keystroke::parse_with_os(&twin, gpui::OperatingSystem::Linux).unwrap();
                    assert!(bound.contains(&(format!("{:?}", twin.modifiers) + &twin.key)));
                }
            }
        });
    }
}
