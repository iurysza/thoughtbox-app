//! Unified native macOS keycap and shortcut formatter & GPUI builder.
//!
//! Every shortcut surface across Thoughtbox (Keyboard Shortcuts card, Settings > Shortcuts,
//! Command Palette, Context Menu, Share popover, Link popover, Lab card, Review/Overflow footers,
//! Export header, and Chrome hover tooltips) renders chords through this module so modifier
//! glyphs (`⌃ ⌥ ⇧ ⌘`) and special keys (`↩ ⌫ ⌦ ⇥ Esc ↑ ↓ ← →`) always appear in Apple's
//! canonical modifier order, rendered in macOS SF Pro (`UI_FONT`) with crisp optical sizing
//! and spacing—never squashed in a monospace fallback font or written as raw `Ctrl+` / `^`.

use gpui::{prelude::*, *};

use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::platform::{MACOS, rewrite_glyph_chords};

/// macOS system UI font (SF Pro) with first-class modifier and key glyphs.
pub const UI_FONT: &str = crate::platform::copy(".AppleSystemUIFont", ".SystemUIFont");

/// Standard Apple modifier display order: Control, Option, Shift, Command.
const MODIFIER_ORDER: [(u8, &str); 4] = [
    (0, "\u{2303}"), // ⌃ Control
    (1, "\u{2325}"), // ⌥ Option / Alt
    (2, "\u{21e7}"), // ⇧ Shift
    (3, "\u{2318}"), // ⌘ Command
];

fn modifier_bit(token: &str) -> Option<u8> {
    match token.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" | "^" | "\u{2303}" => Some(0),
        "alt" | "option" | "opt" | "\u{2325}" => Some(1),
        "shift" | "\u{21e7}" => Some(2),
        "cmd" | "command" | "meta" | "super" | "\u{2318}" => Some(3),
        _ => None,
    }
}

fn modifier_bit_char(c: char) -> Option<u8> {
    match c {
        '\u{2303}' => Some(0), // ⌃
        '\u{2325}' => Some(1), // ⌥
        '\u{21e7}' => Some(2), // ⇧
        '\u{2318}' => Some(3), // ⌘
        _ => None,
    }
}

fn format_key_token(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "return" | "enter" | "\u{21b5}" | "\u{21a9}" | "\u{23ce}" => "\u{21a9}".into(), // ↩
        "backspace" | "\u{232b}" => "\u{232b}".into(),                                  // ⌫
        "delete" | "del" | "\u{2326}" => "\u{2326}".into(),                             // ⌦
        "tab" | "\u{21e5}" => "\u{21e5}".into(),                                        // ⇥
        "escape" | "esc" => "Esc".into(),
        "up" | "arrowup" | "\u{2191}" => "\u{2191}".into(), // ↑
        "down" | "arrowdown" | "\u{2193}" => "\u{2193}".into(), // ↓
        "left" | "arrowleft" | "\u{2190}" => "\u{2190}".into(), // ←
        "right" | "arrowright" | "\u{2192}" => "\u{2192}".into(), // →
        "space" => "Space".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" | "pgup" => "PgUp".into(),
        "pagedown" | "pgdn" => "PgDn".into(),
        other => {
            if let Some(num) = other.strip_prefix('f')
                && let Ok(n) = num.parse::<u32>()
                && (1..=24).contains(&n)
            {
                return format!("F{n}");
            }
            let mut chars = trimmed.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
                (Some(c), None) => c.to_string(),
                _ => trimmed.to_string(),
            }
        }
    }
}

/// Parses a single chord (either canonical like `"Cmd+Alt+1"`, `"Ctrl+Shift+Return"`, `"esc"`,
/// or already-symbolized like `"⇧⌘↵"`, `"⌘⌫"`, `"⌃⇧]"`) into ordered macOS display tokens.
pub fn parse_chord_tokens(chord: &str) -> Vec<String> {
    let chord = chord.trim();
    if chord.is_empty() {
        return Vec::new();
    }

    let mut mods_mask: u8 = 0;

    // Case 1: `+`-separated canonical chord (e.g. "Ctrl+Shift+A", "Cmd++", "Cmd+Alt+1").
    if chord.contains('+') && chord != "+" {
        let ends_with_plus = chord.ends_with("++");
        let body = if ends_with_plus {
            chord[..chord.len() - 1].trim_end_matches('+')
        } else {
            chord
        };
        let mut parts: Vec<&str> = body.split('+').filter(|p| !p.trim().is_empty()).collect();
        let key_part = if ends_with_plus {
            "+"
        } else {
            parts.pop().unwrap_or_default()
        };
        for part in parts {
            if let Some(bit) = modifier_bit(part) {
                mods_mask |= 1 << bit;
            }
        }
        return assemble_tokens(mods_mask, &format_key_token(key_part));
    }

    // Case 2: Already-symbolized chord (e.g. "⇧⌘↵", "⌘⌫", "⌃⇧]", "⌃/").
    let mut chars = chord.chars().peekable();
    let mut saw_mod = false;
    while let Some(&c) = chars.peek() {
        if let Some(bit) = modifier_bit_char(c) {
            mods_mask |= 1 << bit;
            saw_mod = true;
            chars.next();
        } else {
            break;
        }
    }
    if saw_mod {
        let rest: String = chars.collect();
        return assemble_tokens(mods_mask, &format_key_token(&rest));
    }

    // Case 3: Single key or named key ("Tab", "Escape", "esc", "N", "+", "F5").
    let key = format_key_token(chord);
    assemble_tokens(0, &key)
}

fn assemble_tokens(mods_mask: u8, key: &str) -> Vec<String> {
    assemble_tokens_on(MACOS, mods_mask, key)
}

/// Glyphs in Apple's order on macOS; `Ctrl` `+` `Shift` `+` `A` elsewhere, where Cmd is Ctrl.
fn assemble_tokens_on(macos: bool, mods_mask: u8, key: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(5);
    if macos {
        for (bit, glyph) in MODIFIER_ORDER {
            if mods_mask & (1 << bit) != 0 {
                out.push(glyph.to_string());
            }
        }
        if !key.is_empty() {
            out.push(key.to_string());
        }
        return out;
    }
    let mut parts = Vec::with_capacity(4);
    for (mask, name) in [(0b1001, "Ctrl"), (0b0010, "Alt"), (0b0100, "Shift")] {
        if mods_mask & mask != 0 {
            parts.push(name);
        }
    }
    parts.push(match key {
        "\u{21a9}" => "Enter",
        "\u{232b}" => "Backspace",
        "\u{2326}" => "Delete",
        "\u{21e5}" => "Tab",
        other => other,
    });
    for part in parts.into_iter().filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push("+".to_string());
        }
        out.push(part.to_string());
    }
    out
}

/// Spells the shortcuts inside prose for this platform (`⇧⌘A` becomes `Ctrl+Shift+A`).
pub fn localize_prose(text: &str) -> String {
    if MACOS {
        return text.to_owned();
    }
    rewrite_glyph_chords(text, format_chord)
}

/// Splits a whitespace-separated binding sequence (e.g. `"g g"` or `"Ctrl+K Ctrl+S"`) into
/// per-chord token lists.
pub fn parse_sequence_tokens(keys: &str) -> Vec<Vec<String>> {
    keys.split_whitespace()
        .map(parse_chord_tokens)
        .filter(|t| !t.is_empty())
        .collect()
}

/// Formats any chord or sequence into compact canonical macOS symbols:
/// - `"Cmd+Shift+Return"` -> `"⇧⌘↩"`
/// - `"Cmd+Alt+1"` -> `"⌥⌘1"`
/// - `"Ctrl+/"` -> `"⌃/"`
/// - `"Escape"` / `"esc"` -> `"Esc"`
/// - `"g g"` -> `"G G"`
pub fn format_chord(keys: &str) -> String {
    parse_sequence_tokens(keys)
        .into_iter()
        .map(|tokens| tokens.concat())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Orders multiple bindings for one command so macOS `Cmd+…` appears before `Ctrl+…`
/// while preserving relative order among other bindings.
pub fn prefer_cmd_first(chords: &[String]) -> Vec<&str> {
    let mut cmd_first: Vec<&str> = Vec::with_capacity(chords.len());
    let mut others: Vec<&str> = Vec::with_capacity(chords.len());
    for chord in chords {
        if chord.contains("Cmd+") && !chord.contains("Ctrl+") {
            cmd_first.push(chord.as_str());
        } else {
            others.push(chord.as_str());
        }
    }
    cmd_first.extend(others);
    cmd_first
}

/// Returns the single primary canonical chord for `command` (preferring macOS `Cmd+…`
/// when a legacy user `keybindings.json` lists multiple keys for one command).
pub fn primary_chord(bindings: &crate::prefs::Keybindings, command: &str) -> Option<String> {
    let keys = bindings.keys_for(command);
    prefer_cmd_first(&keys)
        .into_iter()
        .next()
        .map(str::to_owned)
}

/// Returns the single primary chord formatted with native macOS symbols (`⌘B`, `⇧⌘↩`),
/// or `None` when `command` is unbound.
pub fn display_primary_chord(
    bindings: &crate::prefs::Keybindings,
    command: &str,
) -> Option<String> {
    primary_chord(bindings, command).map(|k| format_chord(&k))
}

/// Returns `true` if `text` is a valid Thoughtbox keybinding chord or sequence
/// (and not a plain-text label like `"Share"` or a status note).
pub fn is_chord(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && crate::prefs::parse_keys(trimmed).is_ok()
}

// ---------------------------------------------------------------------------
// GPUI rendering primitives
// ---------------------------------------------------------------------------

/// Visual parameters for a rendered keycap pill.
#[derive(Clone, Copy, Debug)]
pub struct PillStyle {
    pub font_size: f32,
    pub min_width: f32,
    pub height: f32,
    pub pad_x: f32,
    pub radius: f32,
    pub token_gap: f32,
    pub fg: Hsla,
    pub bg: Hsla,
    pub border: Hsla,
}

impl PillStyle {
    /// Standard pill for Keyboard Shortcuts card and Command Palette rows, sized to match
    /// `popovers.css #card .shortcut .keys` so all groups and rows fit cleanly above the fold.
    pub fn standard(palette: &ThemePalette, scale: f32) -> Self {
        Self {
            font_size: 11.5 * scale,
            min_width: 20.0 * scale,
            height: 19.0 * scale,
            pad_x: 6.0,
            radius: 5.0,
            token_gap: 1.5,
            fg: hsla_hex_alpha(palette.text, 0.78),
            bg: palette.keycap_bg_hsla(),
            border: palette.keycap_edge_hsla(),
        }
    }

    /// Slightly dimmed pill for disabled rows (e.g. Command Palette unavailable actions).
    pub fn muted(palette: &ThemePalette, scale: f32) -> Self {
        Self {
            fg: hsla_hex_alpha(palette.text, 0.28),
            bg: hsla_hex_alpha(palette.text, 0.025),
            border: hsla_hex_alpha(palette.text, 0.07),
            ..Self::standard(palette, scale)
        }
    }

    /// Pill inside Lab pass card action buttons (`22px` height, `12.5px` SF Pro).
    pub fn lab_card(palette: &ThemePalette, scale: f32) -> Self {
        Self {
            font_size: 12.5 * scale,
            min_width: 22.0 * scale,
            height: 22.0 * scale,
            pad_x: 6.0,
            radius: 4.5,
            token_gap: 1.5,
            fg: hsla_hex_alpha(palette.text, 0.80),
            bg: palette.keycap_bg_hsla(),
            border: palette.keycap_edge_hsla(),
        }
    }
}

/// Renders one chord's ordered tokens in `UI_FONT` with crisp symbol fallbacks and spacing.
fn render_chord_tokens(tokens: &[String], font_size: f32, token_gap: f32, fg: Hsla) -> Div {
    let mut row = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(token_gap))
        .font(Font {
            family: UI_FONT.into(),
            weight: FontWeight::MEDIUM,
            fallbacks: Some(crate::chrome::symbol_font_fallbacks()),
            ..Default::default()
        })
        .text_size(px(font_size))
        .line_height(px((font_size * 1.15).ceil()))
        .text_color(fg)
        .whitespace_nowrap();
    for token in tokens {
        row = row.child(token.clone());
    }
    row
}

/// Renders a chord (or multi-step sequence like `G G`) inside a styled keycap pill.
pub fn pill_styled(keys: &str, style: PillStyle) -> Div {
    let chords = parse_sequence_tokens(keys);
    let mut container = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0));
    for tokens in chords {
        container = container.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(style.min_width))
                .h(px(style.height))
                .px(px(style.pad_x))
                .rounded(px(style.radius))
                .bg(style.bg)
                .border_1()
                .border_color(style.border)
                .child(render_chord_tokens(
                    &tokens,
                    style.font_size,
                    style.token_gap,
                    style.fg,
                )),
        );
    }
    container
}

/// Standard themed keycap pill (`Shortcuts` card, `Command Palette` enabled rows).
pub fn pill(keys: &str, palette: &ThemePalette, scale: f32) -> Div {
    pill_styled(keys, PillStyle::standard(palette, scale))
}

/// Dimmed themed keycap pill (`Command Palette` disabled rows).
pub fn pill_muted(keys: &str, palette: &ThemePalette, scale: f32) -> Div {
    pill_styled(keys, PillStyle::muted(palette, scale))
}

/// Crisp `Esc` keycap button with hover highlight, shared across Shortcuts card, Lab Guide,
/// Command Palette, and Export overlay.
pub fn esc_button(id: impl Into<ElementId>, palette: &ThemePalette, scale: f32) -> Stateful<Div> {
    let hover_bg = palette.row_lit_hsla();
    let hover_fg = palette.text_hsla();
    let font_size = 11.5 * scale;
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(22.0 * scale))
        .px(px(7.5))
        .rounded(px(5.5))
        .bg(palette.keycap_bg_hsla())
        .border_1()
        .border_color(palette.keycap_edge_hsla())
        .font_family(UI_FONT)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(font_size))
        .line_height(px((font_size * 1.15).ceil()))
        .text_color(hsla_hex_alpha(palette.text, 0.72))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .child("Esc")
}

/// Borderless inline macOS chord in `UI_FONT` with crisp spacing (Context Menu, Share popover,
/// Chrome tooltips, Review / Overflow footers).
pub fn inline(keys: &str, fg: Hsla, font_size: f32) -> Div {
    let chords = parse_sequence_tokens(keys);
    let token_gap = if font_size >= 12.0 { 2.0 } else { 1.5 };
    let mut row = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .whitespace_nowrap();
    for tokens in chords {
        row = row.child(render_chord_tokens(&tokens, font_size, token_gap, fg));
    }
    row
}

/// Footer shortcut strip such as Review's `⌃⇧] next · ⌃⇧↩ apply · ⌃⇧E resolve` or
/// Overflow's single-item `⌃↩ or drag into the page to use`, rendered in `UI_FONT` so
/// modifier symbols and action labels share crisp optical sizing and baseline alignment.
pub fn footer_hints(items: &[(&str, &str)], palette: &ThemePalette, scale: f32) -> Div {
    let font_size = 11.5 * scale;
    let key_fg = hsla_hex_alpha(palette.text, 0.72);
    let label_fg = palette.dim_text_hsla();
    let dot_fg = hsla_hex_alpha(palette.text, 0.28);
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .whitespace_nowrap()
        .overflow_hidden();
    for (idx, (chord, label)) in items.iter().enumerate() {
        if idx > 0 {
            row = row.child(
                div()
                    .font_family(UI_FONT)
                    .text_size(px(font_size))
                    .line_height(px((font_size * 1.25).ceil()))
                    .text_color(dot_fg)
                    .child("\u{00b7}"),
            );
        }
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(inline(chord, key_fg, font_size))
                .child(
                    div()
                        .font_family(UI_FONT)
                        .text_size(px(font_size))
                        .line_height(px((font_size * 1.25).ceil()))
                        .text_color(label_fg)
                        .child((*label).to_string()),
                ),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    #[test]
    fn canonical_chords_use_apple_modifier_order_and_native_symbols() {
        assert_eq!(format_chord("Ctrl+Shift+A"), "⌃⇧A");
        assert_eq!(format_chord("Cmd+Alt+1"), "⌥⌘1");
        assert_eq!(format_chord("Cmd+Shift+Return"), "⇧⌘↩");
        assert_eq!(format_chord("Ctrl+Shift+Return"), "⌃⇧↩");
        assert_eq!(format_chord("Ctrl+Return"), "⌃↩");
        assert_eq!(format_chord("ctrl+return"), "⌃↩");
        assert_eq!(format_chord("Cmd+Backspace"), "⌘⌫");
        assert_eq!(format_chord("Cmd+Delete"), "⌘⌦");
        assert_eq!(format_chord("Shift+Tab"), "⇧⇥");
        assert_eq!(format_chord("Tab"), "⇥");
        assert_eq!(format_chord("Escape"), "Esc");
        assert_eq!(format_chord("esc"), "Esc");
        assert_eq!(format_chord("Ctrl+/"), "⌃/");
        assert_eq!(format_chord("Ctrl+Shift+]"), "⌃⇧]");
        assert_eq!(format_chord("Cmd+="), "⌘=");
        assert_eq!(format_chord("Cmd+-"), "⌘-");
        assert_eq!(format_chord("Cmd+0"), "⌘0");
        assert_eq!(format_chord("Cmd++"), "⌘+");
        assert_eq!(format_chord("+"), "+");
        assert_eq!(format_chord("Ctrl+Alt+Shift+Cmd+K"), "⌃⌥⇧⌘K");
        assert_eq!(format_chord("Cmd+Shift+Alt+Ctrl+k"), "⌃⌥⇧⌘K");
        assert_eq!(format_chord("Space"), "Space");
        assert_eq!(format_chord("Up"), "↑");
        assert_eq!(format_chord("Down"), "↓");
        assert_eq!(format_chord("Left"), "←");
        assert_eq!(format_chord("Right"), "→");
        assert_eq!(format_chord("f5"), "F5");
    }

    #[test]
    fn linux_chords_are_words_with_ctrl_for_cmd() {
        let linux = |mask, key| assemble_tokens_on(false, mask, key).concat();
        assert_eq!(linux(0b1100, "A"), "Ctrl+Shift+A");
        assert_eq!(linux(0b1001, "K"), "Ctrl+K");
        assert_eq!(linux(0b0110, "\u{21a9}"), "Alt+Shift+Enter");
        assert_eq!(linux(0b1000, "+"), "Ctrl++");
        assert_eq!(linux(0, "Esc"), "Esc");
    }

    #[test]
    fn the_tutorial_still_parses_with_linux_shortcuts() {
        let linux = rewrite_glyph_chords(include_str!("../welcome.md"), |chord| {
            let mask = chord
                .chars()
                .filter_map(modifier_bit_char)
                .fold(0, |m, b| m | 1 << b);
            let key = chord.trim_start_matches(|c| modifier_bit_char(c).is_some());
            assemble_tokens_on(false, mask, &format_key_token(key)).concat()
        });
        assert!(linux.contains("`Ctrl+Shift+A`") && linux.contains("Ctrl+Enter"));
        assert!(!linux.contains(['\u{2318}', '\u{2325}', '\u{21e7}', '\u{2303}']));
        let parsed = editor::format::parse(&linux);
        assert_eq!(parsed.note, None);
        let doc = editor::Editor::decode(&linux);
        assert_eq!(doc.alternatives().len(), 5);
    }

    #[test]
    fn symbolized_inputs_normalize_return_and_modifier_order() {
        assert_eq!(format_chord("⌘↵"), "⌘↩");
        assert_eq!(format_chord("⇧⌘↵"), "⇧⌘↩");
        assert_eq!(format_chord("⌘⌥1"), "⌥⌘1");
        assert_eq!(format_chord("⌘⌫"), "⌘⌫");
        assert_eq!(format_chord("⌃⇧]"), "⌃⇧]");
        assert_eq!(format_chord("N"), "N");
        assert_eq!(format_chord("Esc"), "Esc");
        assert_eq!(format_chord("g g"), "G G");
        assert_eq!(format_chord("Ctrl+K Ctrl+S"), "⌃K ⌃S");
    }

    #[test]
    fn prefer_cmd_first_puts_cmd_before_ctrl() {
        let bold = vec!["Ctrl+B".to_string(), "Cmd+B".to_string()];
        assert_eq!(prefer_cmd_first(&bold), vec!["Cmd+B", "Ctrl+B"]);

        let undo = vec!["Cmd+Z".to_string(), "Ctrl+Z".to_string()];
        assert_eq!(prefer_cmd_first(&undo), vec!["Cmd+Z", "Ctrl+Z"]);

        let single = vec!["Ctrl+/".to_string()];
        assert_eq!(prefer_cmd_first(&single), vec!["Ctrl+/"]);
    }

    #[test]
    fn is_chord_distinguishes_bindings_from_prose() {
        assert!(is_chord("Ctrl+S"));
        assert!(is_chord("Cmd+K"));
        assert!(is_chord("Ctrl+Shift+D"));
        assert!(is_chord("F5"));
        assert!(!is_chord("Share"));
        assert!(!is_chord("Too long to fill in: it is on the clipboard."));
        assert!(!is_chord(""));
    }
}
