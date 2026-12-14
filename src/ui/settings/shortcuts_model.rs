//! Pure shortcut recording, conflict resolution, and filtering model for Settings > Shortcuts.
//!
//! Kept GPUI-free so recording transitions, Escape step priority, text search, and reverse
//! keystroke search can be tested directly without constructing a window.

use crate::design::keycap;
use crate::panels::command_group;
use crate::prefs::{self, DEFAULT_COMMANDS, KeyError, Keybindings};

/// Group order of `keys/catalog.ts`.
pub(super) const GROUPS: [&str; 8] = [
    "Writing",
    "Alternatives",
    "Review",
    "Overflow & Lab",
    "View",
    "File",
    "Window & App",
    "Other",
];

/// A recorded chord another command already holds, waiting for Cancel or Replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Conflict {
    pub(super) command: &'static str,
    pub(super) chord: String,
    pub(super) owners: Vec<&'static str>,
}

impl Conflict {
    pub(super) fn message(&self) -> String {
        let names: Vec<String> = self
            .owners
            .iter()
            .map(|c| format!("“{}”", label(c)))
            .collect();
        format!(
            "{} is already used by {}. Replace it?",
            keycap::format_chord(&self.chord),
            names.join(", ")
        )
    }
}

/// The banner and recorder state (`ShortcutsBannerState`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Banner {
    #[default]
    Idle,
    Recording(&'static str),
    Conflict(Conflict),
    Notice(String),
}

/// What a recorded chord or a Replace click does to the bindings.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Unchanged,
    Notice(String),
    Prompt(Conflict),
    Apply(Keybindings),
}

/// How the App Shortcuts list is filtered: by text query or by pressing a shortcut chord.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum SearchMode {
    #[default]
    Text,
    /// Reverse-search by keystroke: `None` while waiting for a shortcut, `Some(chord)` while
    /// filtering to commands currently bound to that canonical chord. Stays active for
    /// consecutive shortcut presses until toggled off or dismissed with Escape.
    ByKey(Option<String>),
}

/// Active filter passed to [`visible`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SearchFilter<'a> {
    Text(&'a str),
    Chord(&'a str),
}

/// What Escape does on this page. The slice contract: Escape closes Settings unless a
/// recorder, pending conflict, or reverse-search capture is active.
/// The text search filter is left alone (the Swift baseline cleared it first).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum EscapeStep {
    CancelRecording,
    CancelConflict(&'static str),
    ClearReverseChord,
    ExitReverseSearch,
    Pass,
}

pub(super) fn escape_step(banner: &Banner, search_mode: &SearchMode) -> EscapeStep {
    match (banner, search_mode) {
        (Banner::Recording(_), _) => EscapeStep::CancelRecording,
        (Banner::Conflict(c), _) => EscapeStep::CancelConflict(c.command),
        (_, SearchMode::ByKey(Some(_))) => EscapeStep::ClearReverseChord,
        (_, SearchMode::ByKey(None)) => EscapeStep::ExitReverseSearch,
        _ => EscapeStep::Pass,
    }
}

pub(super) fn label(command: &str) -> &str {
    prefs::command_def(command).map_or(command, |d| d.label)
}

fn overlaps(held: &str, chord: &str) -> bool {
    held == chord
        || held.starts_with(&format!("{chord} "))
        || chord.starts_with(&format!("{held} "))
}

fn owners(bindings: &Keybindings, command: &str, chord: &str) -> Vec<&'static str> {
    DEFAULT_COMMANDS
        .iter()
        .filter(|d| d.command != command && !prefs::scopes_compatible(command, d.command))
        .filter(|d| {
            bindings
                .keys_for(d.command)
                .iter()
                .any(|k| overlaps(k, chord))
        })
        .map(|d| d.command)
        .collect()
}

pub(super) fn must_keep(command: &str) -> bool {
    matches!(
        Keybindings::default().set(command, &[]),
        Err(KeyError::MustKeepKey(_))
    )
}

fn replace(bindings: &Keybindings, conflict: &Conflict) -> Result<Keybindings, String> {
    let mut next = bindings.clone();
    match next.set_replacing(conflict.command, &[conflict.chord.as_str()]) {
        Ok(()) => Ok(next),
        Err(KeyError::MustKeepKey(owner)) => Err(format!(
            "{} is the only shortcut for “{owner}”, which cannot be left without a key.",
            keycap::format_chord(&conflict.chord)
        )),
        Err(err) => Err(format!("{err}.")),
    }
}

fn assign(bindings: &Keybindings, command: &str, chord: &str) -> Outcome {
    let mut next = bindings.clone();
    match next.set(command, &[chord]) {
        Ok(()) => Outcome::Apply(next),
        Err(err) => Outcome::Notice(format!("{err}.")),
    }
}

/// A chord pressed while `command` records (`handleRecordedEvent`).
pub(super) fn record(bindings: &Keybindings, command: &'static str, chord: &str) -> Outcome {
    if let Some(reason) = prefs::reserved_reason(chord, command) {
        return Outcome::Notice(reason);
    }
    if bindings.keys_for(command) == [chord] && !bindings.keys.contains_key(command) {
        return Outcome::Unchanged;
    }
    let held_by = owners(bindings, command, chord);
    if held_by.is_empty() {
        return assign(bindings, command, chord);
    }
    let conflict = Conflict {
        command,
        chord: chord.to_owned(),
        owners: held_by,
    };
    match replace(bindings, &conflict) {
        Ok(_) => Outcome::Prompt(conflict),
        Err(message) => Outcome::Notice(message),
    }
}

/// Replace on a pending conflict, checked again against the current bindings
/// (`confirmConflict`): new owners ask again instead of being overwritten silently.
pub(super) fn confirm(bindings: &Keybindings, pending: &Conflict) -> Outcome {
    if let Some(reason) = prefs::reserved_reason(&pending.chord, pending.command) {
        return Outcome::Notice(reason);
    }
    let fresh = owners(bindings, pending.command, &pending.chord);
    if fresh.is_empty() {
        return assign(bindings, pending.command, &pending.chord);
    }
    let conflict = Conflict {
        owners: fresh,
        ..pending.clone()
    };
    match replace(bindings, &conflict) {
        Err(message) => Outcome::Notice(message),
        Ok(_) if conflict.owners.iter().any(|o| !pending.owners.contains(o)) => {
            Outcome::Prompt(conflict)
        }
        Ok(next) => Outcome::Apply(next),
    }
}

fn matches_query(command: &str, keys: &[String], query: &str) -> bool {
    let wanted = query.trim().to_lowercase();
    if wanted.is_empty() {
        return true;
    }
    let hit = |text: &str| text.to_lowercase().contains(&wanted);
    hit(label(command))
        || hit(command_group(command))
        || hit(command)
        || keys.iter().any(|k| hit(k) || hit(&keycap::format_chord(k)))
        || prefs::parse_keys(query.trim()).is_ok_and(|parsed| keys.contains(&parsed))
}

pub(super) fn matches_chord(keys: &[String], chord: &str) -> bool {
    let Ok(wanted) = prefs::parse_chord(chord) else {
        return false;
    };
    let matches_target = |target: &str| {
        keys.iter()
            .any(|k| k == target || prefs::parse_keys(k).ok().as_deref() == Some(target))
    };
    matches_target(&wanted) || prefs::equivalent_lookup_chord(&wanted).is_some_and(matches_target)
}

pub(super) struct Entry {
    pub(super) command: &'static str,
    pub(super) keys: Vec<String>,
    pub(super) custom: bool,
}

/// Visible rows grouped in catalog order.
pub(super) fn visible(
    bindings: &Keybindings,
    filter: SearchFilter<'_>,
) -> Vec<(&'static str, Vec<Entry>)> {
    GROUPS
        .iter()
        .map(|group| {
            let entries = DEFAULT_COMMANDS
                .iter()
                .filter(|d| command_group(d.command) == *group)
                .map(|d| Entry {
                    command: d.command,
                    keys: bindings.keys_for(d.command),
                    custom: bindings.keys.contains_key(d.command),
                })
                .filter(|e| match filter {
                    SearchFilter::Text(query) => matches_query(e.command, &e.keys, query),
                    SearchFilter::Chord(chord) => matches_chord(&e.keys, chord),
                })
                .collect::<Vec<_>>();
            (*group, entries)
        })
        .filter(|(_, entries)| !entries.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_keys_and_reserved_chords_become_notices() {
        let keys = Keybindings::default();
        assert!(matches!(record(&keys, "read", "G"), Outcome::Notice(_)));
        assert!(matches!(record(&keys, "read", "Cmd+C"), Outcome::Notice(_)));
    }

    #[test]
    fn the_same_default_key_changes_nothing() {
        let keys = Keybindings::default();
        assert_eq!(record(&keys, "read", "Cmd+Shift+R"), Outcome::Unchanged);
    }

    #[test]
    fn a_free_chord_applies_and_a_held_one_asks() {
        let keys = Keybindings::default();
        let Outcome::Apply(next) = record(&keys, "read", "F5") else {
            panic!("free chord applies");
        };
        assert_eq!(next.keys_for("read"), ["F5"]);
        let Outcome::Prompt(conflict) = record(&keys, "read", "Cmd+K") else {
            panic!("held chord asks");
        };
        assert_eq!(conflict.owners, ["lab"]);
        assert_eq!(
            conflict.message(),
            "⌘K is already used by “The Lab”. Replace it?"
        );
        let Outcome::Apply(next) = confirm(&keys, &conflict) else {
            panic!("replace applies");
        };
        assert_eq!(next.keys_for("read"), ["Cmd+K"]);
        assert!(next.keys_for("lab").is_empty());
    }

    #[test]
    fn replace_asks_again_when_a_new_owner_appeared() {
        let keys = Keybindings::default();
        let Outcome::Prompt(conflict) = record(&keys, "read", "Cmd+K") else {
            panic!("held chord asks");
        };
        let mut changed = keys.clone();
        changed.set_replacing("palette", &["Cmd+K"]).unwrap();
        let Outcome::Prompt(again) = confirm(&changed, &conflict) else {
            panic!("new owner asks again");
        };
        assert_eq!(again.owners, ["palette"]);
    }

    #[test]
    fn the_last_key_of_a_must_keep_command_is_not_taken() {
        let mut keys = Keybindings::default();
        keys.set("quit", &["Ctrl+Alt+Q"]).unwrap();
        let Outcome::Notice(message) = record(&keys, "read", "Ctrl+Alt+Q") else {
            panic!("must-keep owner blocks");
        };
        assert!(message.contains("only shortcut for “Quit”"), "{message}");
        assert!(must_keep("quit") && !must_keep("read"));
    }

    #[test]
    fn escape_cancels_recorder_conflict_or_reverse_search() {
        let conflict = Banner::Conflict(Conflict {
            command: "read",
            chord: "Cmd+K".into(),
            owners: vec!["lab"],
        });
        assert_eq!(
            escape_step(&Banner::Recording("read"), &SearchMode::Text),
            EscapeStep::CancelRecording
        );
        assert_eq!(
            escape_step(&conflict, &SearchMode::Text),
            EscapeStep::CancelConflict("read")
        );
        assert_eq!(
            escape_step(&Banner::Idle, &SearchMode::ByKey(Some("Cmd+K".into()))),
            EscapeStep::ClearReverseChord
        );
        assert_eq!(
            escape_step(&Banner::Idle, &SearchMode::ByKey(None)),
            EscapeStep::ExitReverseSearch
        );
        assert_eq!(
            escape_step(&Banner::Notice("x".into()), &SearchMode::Text),
            EscapeStep::Pass
        );
        assert_eq!(
            escape_step(&Banner::Idle, &SearchMode::Text),
            EscapeStep::Pass
        );
    }

    #[test]
    fn search_matches_label_group_command_and_keys() {
        let keys = Keybindings::default();
        let commands = |q: &str| -> Vec<&str> {
            visible(&keys, SearchFilter::Text(q))
                .into_iter()
                .flat_map(|(_, e)| e.into_iter().map(|e| e.command))
                .collect()
        };
        assert!(commands("read mode").contains(&"read"));
        assert!(commands("cmd+shift+r").contains(&"read"));
        assert!(commands("review").contains(&"review.next"));
        assert!(commands("zzz-nothing").is_empty());
        let all = commands("");
        assert_eq!(all.len(), DEFAULT_COMMANDS.len());
        assert!(!all.contains(&"text.tab"));
        assert!(!all.contains(&"text.tabBack"));
    }

    #[test]
    fn reverse_search_matches_exact_custom_normalized_and_unbound_chords() {
        let mut keys = Keybindings::default();
        let by_chord = |bindings: &Keybindings, chord: &str| -> Vec<&str> {
            visible(bindings, SearchFilter::Chord(chord))
                .into_iter()
                .flat_map(|(_, e)| e.into_iter().map(|e| e.command))
                .collect()
        };

        // Exact default chords.
        assert_eq!(by_chord(&keys, "Cmd+K"), vec!["lab"]);
        assert_eq!(by_chord(&keys, "Cmd+/"), vec!["ghost"]);
        assert_eq!(by_chord(&keys, "Cmd+B"), vec!["bold"]);
        assert!(by_chord(&keys, "Ctrl+B").is_empty());
        assert!(by_chord(&keys, "Tab").is_empty());
        assert!(by_chord(&keys, "Shift+Tab").is_empty());

        // Modifier order, case, and Cmd+Shift+= -> Cmd+= zoom normalization.
        assert_eq!(by_chord(&keys, "shift+cmd+r"), vec!["read"]);
        assert_eq!(by_chord(&keys, "cmd+1"), vec!["heading.1"]);
        assert_eq!(by_chord(&keys, "shift+cmd+return"), vec!["lab.walk"]);
        assert_eq!(by_chord(&keys, "Cmd+Shift+="), vec!["view.fontLarger"]);

        // Unbound chord returns empty.
        assert!(by_chord(&keys, "Cmd+Shift+J").is_empty());
        assert!(by_chord(&keys, "Alt+Up").is_empty());

        // Custom rebound chord matches the new owner and no longer matches the old chord.
        keys.set("read", &["Cmd+Shift+J"]).unwrap();
        assert_eq!(by_chord(&keys, "Shift+Cmd+j"), vec!["read"]);
        assert!(by_chord(&keys, "Cmd+Shift+R").is_empty());
    }
}
