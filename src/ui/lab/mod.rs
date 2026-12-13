//! The Lab's floating surfaces (`web/src/features/lab.ts`, `web/styles/lab.css`).
//!
//! `LabMenuView` is the passive `Cmd+K` menu and `LabCardView` is the pass card. Each owns
//! its `FocusHandle`, `KeyContext` and motion tween; the pass and menu state live in the pure
//! `crate::lab` model held by `UiState`, and both views emit typed events back to `AppWindow`.

pub mod card;
pub mod menu;

pub use card::{LabCardEvent, LabCardView, lab_tip_view};
pub use menu::{LabMenuEvent, LabMenuView};

use gpui::Pixels;

use crate::prefs::{Motion, Prefs};

fn ui_scale(prefs: &Prefs) -> f32 {
    if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
        prefs.ui_scale
    } else {
        1.0
    }
}

fn reduced(prefs: &Prefs) -> bool {
    prefs.motion == Motion::Reduced
}

/// Rise offset for an entrance tween value (`translateY(8px)` at 0, none at 1).
fn rise(value: f32, distance: f32) -> Pixels {
    gpui::px((1.0 - value.clamp(0.0, 1.0)) * distance)
}
