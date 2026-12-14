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
pub mod overflow_editor;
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
fn sidebar_input<'a>(
    focus: crate::state::FocusTarget,
    ks: &gpui::Keystroke,
    prefs: &'a crate::prefs::Prefs,
) -> crate::input_router::InputDecision<'a> {
    let chord = crate::keystroke_to_chord(ks);
    let scope = if focus == crate::state::FocusTarget::OverflowField {
        "overflow"
    } else {
        "global"
    };
    let cmd = crate::window_input::command_for_scope(prefs, &chord, scope);
    crate::input_router::InputRouter::sidebar(focus, ks.into(), chord.as_deref(), cmd)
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
