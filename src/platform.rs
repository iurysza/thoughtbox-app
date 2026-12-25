//! The one place that says how Linux differs from macOS.
//!
//! Differences are plain values and functions rather than `cfg` blocks, so both sides
//! compile and are tested on either system.

/// True on macOS. Test builds (`cfg(test)`, `test-support`) also use macOS conventions on
/// every host, so one suite covers both systems; the Linux side is tested by calling the
/// functions that take the convention as an argument.
pub const MACOS: bool = cfg!(any(target_os = "macos", test, feature = "test-support"));

/// Freedesktop application id: names the `.desktop` file and icon, and is the Wayland app id.
pub const APP_ID: &str = "dev.iurysouza.thoughtbox";

/// `⌘,` on macOS, `Ctrl+,` elsewhere, as a literal usable inside `concat!` and `format!`.
#[cfg(any(target_os = "macos", test, feature = "test-support"))]
macro_rules! primary_key {
    ($key:literal) => {
        concat!("\u{2318}", $key)
    };
}
#[cfg(not(any(target_os = "macos", test, feature = "test-support")))]
macro_rules! primary_key {
    ($key:literal) => {
        concat!("Ctrl+", $key)
    };
}
pub(crate) use primary_key;

/// Picks the wording for this platform.
pub const fn copy(macos: &'static str, linux: &'static str) -> &'static str {
    if MACOS { macos } else { linux }
}

/// Where API keys live, as the settings name it.
pub const KEY_STORE: &str = copy("Keychain", "local key storage");

/// The `Cmd` chord a `Ctrl` chord stands for where Ctrl is the primary modifier.
/// Bindings are always stored with `Cmd`, so `keybindings.json` works on both systems.
pub fn ctrl_as_cmd(chord: &str) -> Option<String> {
    let rest = chord.strip_prefix("Ctrl+")?;
    (!rest.starts_with("Cmd+")).then(|| format!("Cmd+{rest}"))
}

/// A canonical chord as plain text names it: `Cmd+C`, or `Ctrl+C` on Linux.
pub fn chord_name(chord: &str) -> String {
    if MACOS {
        chord.to_owned()
    } else {
        chord.replace("Cmd+", "Ctrl+")
    }
}

/// Rewrites macOS key glyphs in prose (`⇧⌘A`) with `format`, one chord at a time.
pub fn rewrite_glyph_chords(text: &str, format: impl Fn(&str) -> String) -> String {
    let is_modifier = |c: char| matches!(c, '\u{2303}' | '\u{2325}' | '\u{21e7}' | '\u{2318}');
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !is_modifier(c) {
            out.push(c);
            continue;
        }
        let mut chord = String::from(c);
        while let Some(m) = chars.next_if(|c| is_modifier(*c)) {
            chord.push(m);
        }
        if let Some(key) = chars.next_if(|c| !c.is_whitespace()) {
            chord.push(key);
        }
        out.push_str(&format(&chord));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_chords_map_to_their_cmd_binding() {
        assert_eq!(ctrl_as_cmd("Ctrl+Shift+K").as_deref(), Some("Cmd+Shift+K"));
        assert_eq!(ctrl_as_cmd("Ctrl+Cmd+Q"), None);
        assert_eq!(ctrl_as_cmd("Alt+]"), None);
        assert_eq!(ctrl_as_cmd("K"), None);
    }

    #[test]
    fn glyph_chords_are_found_inside_prose_and_markup() {
        let wrap = |chord: &str| format!("[{chord}]");
        assert_eq!(
            rewrite_glyph_chords("press `⇧⌘A` or <code>⌥]</code>, then ⌘↵ now", wrap),
            "press `[⇧⌘A]` or <code>[⌥]]</code>, then [⌘↵] now"
        );
        assert_eq!(rewrite_glyph_chords("no keys here", wrap), "no keys here");
    }
}
