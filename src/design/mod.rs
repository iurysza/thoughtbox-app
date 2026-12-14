//! Ported GPUI design primitives from `refs/quiet-md/src/design/` (MIT),
//! backed by Thoughtbox's [`crate::chrome::ThemePalette`].

pub mod dialog;
pub mod focus;
pub mod keycap;
pub(crate) mod menu;
pub mod motion;
pub mod scroll;

use std::cell::Cell;

use gpui::Hsla;

use crate::chrome::{THOUGHTBOX_DARK, ThemePalette};

thread_local! {
    static ACTIVE_PALETTE: Cell<ThemePalette> = const { Cell::new(THOUGHTBOX_DARK) };
}

/// Sets the active palette for the current render pass so ported `design`
/// primitives (`focus::ring`, `scroll::ScrollBar`, `dialog::scrim`) match all 12 themes.
pub fn set_palette(palette: ThemePalette) {
    ACTIVE_PALETTE.with(|p| p.set(palette));
}

pub fn palette() -> ThemePalette {
    ACTIVE_PALETTE.with(Cell::get)
}

pub fn alpha(mut h: Hsla, a: f32) -> Hsla {
    h.a *= a;
    h
}

pub mod color {
    use super::{alpha, palette};
    use gpui::Hsla;

    pub fn muted_thumb(a: f32) -> Hsla {
        let p = palette();
        if p.dark {
            alpha(p.text_hsla(), a)
        } else {
            alpha(p.dim_text_hsla(), a)
        }
    }
}
