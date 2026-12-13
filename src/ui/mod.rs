//! Focused per-feature GPUI entity views built on `design/` primitives and `TextField`.
//!
//! Each sidebar owns its own `FocusHandle`, `KeyContext`, scroll state, and motion tweens,
//! emitting typed events to `AppWindow` without duplicating document or state-machine state.

pub mod alternatives;
pub(crate) mod context_menu;
pub(crate) mod export;
pub mod lab;
pub(crate) mod lab_guide;
pub(crate) mod link;
pub mod overflow;
pub(crate) mod overlay;
pub(crate) mod palette;
pub(crate) mod picker;
pub mod review;
pub(crate) mod settings;
pub(crate) mod share;
pub(crate) mod shortcuts;
pub(crate) mod sidebar_fade;

pub use alternatives::{AlternativesEvent, AlternativesPanel, AlternativesProps};
pub use overflow::{OverflowEvent, OverflowPanel, OverflowProps};
pub use review::{ReviewEvent, ReviewPanel, ReviewProps};

/// Visibility state of a sidebar drawer (replaces raw `*_open: bool` flags).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerVisibility {
    #[default]
    Closed,
    Open,
}

impl DrawerVisibility {
    pub const fn from_open(open: bool) -> Self {
        if open { Self::Open } else { Self::Closed }
    }

    pub const fn is_visible(self) -> bool {
        matches!(self, Self::Open)
    }
}

/// Matches ANY configured global keybinding while focus is inside a sidebar field
/// (`ORIGINAL-BEHAVIOUR.md` §2: global keymap only, never Vim; never drops or leaks
/// global chords into the field).
pub(crate) fn sidebar_global_command(
    e: &gpui::KeyDownEvent,
    prefs: &crate::prefs::Prefs,
) -> Option<String> {
    let m = e.keystroke.modifiers;
    // Unmodified keys (including Vim Normal-mode letters) type literally into sidebar fields.
    if !m.control && !m.platform && !m.alt {
        return None;
    }
    let chord = crate::keystroke_to_chord(&e.keystroke)?;
    // Standard single-field editing shortcuts remain local to TextField (Overflow routes
    // Cmd+Z / Cmd+Shift+Z through UndoPolicy::DelegateToOwner so document history owns them).
    if matches!(
        chord.as_str(),
        "Cmd+A" | "Cmd+C" | "Cmd+V" | "Cmd+X" | "Cmd+Z" | "Cmd+Shift+Z"
    ) {
        return None;
    }
    let cmd = prefs.keybindings.command_for(&chord)?;
    // Overflow's own Ctrl+Return ("overflow.use") is handled by OverflowPanel directly.
    if cmd == "overflow.use" {
        return None;
    }
    Some(cmd.to_string())
}

/// Frosted-glass backdrop blur radius (`web/styles/review.css:29-30`, `panels.css:27-28`).
const PANEL_BLUR_PX: f32 = 24.0;
pub(crate) const PANEL_SATURATION: f32 = 1.25;

/// Paints a full-bleed native Metal frosted-glass backdrop (`blur(24px) saturate(1.25)`)
/// behind an open sidebar drawer.
pub(crate) fn frosted_panel_backdrop(tint: gpui::Hsla) -> gpui::AnyElement {
    use gpui::{Corners, IntoElement, Styled, canvas, px};
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            w.paint_backdrop_blur(
                bounds,
                Corners::default(),
                px(PANEL_BLUR_PX),
                PANEL_SATURATION,
                tint,
            );
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
