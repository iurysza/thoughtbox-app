//! Native GPUI editor view layer ported from `refs/quiet-md/src/editor/`,
//! driving the pure [`editor::Editor`] document model.

pub mod bidi;
mod current_line;
mod inline_pill;
pub mod keymap;
mod lab_hit;
mod links;
pub mod metrics;
mod paint_marks;
mod render;
mod review_fx;
mod scan;
mod selection;
mod selection_morph;
mod shaped_cache;
pub mod text;
pub mod view;
mod vim_fx;
mod wrap;

pub use links::{DISPLAY_HREF_MAX_LEN, HoveredLink, display_href, format_link_tooltip};
pub use view::{
    AlternateMarks, BlockSelection, CaretVisibility, EditorLabView, EditorMode, EditorView,
    EditorViewEvent, EditorViewOptions, LabPaintItem, LabPaintKind, RenderMode,
};
#[cfg(feature = "test-support")]
pub use view::{FrameStats, PaintedInlineAlt};

/// Registers bundled writing and UI fonts (`IBM Plex Mono` + `Caveat`) with GPUI.
pub fn load_fonts(cx: &mut gpui::App) {
    let fonts: &[&'static [u8]] = &[
        include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../../assets/fonts/IBMPlexMono-Bold.ttf"),
        include_bytes!("../../assets/fonts/IBMPlexMono-Italic.ttf"),
        include_bytes!("../../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
        include_bytes!("../../assets/fonts/Caveat-Variable.ttf"),
    ];
    if let Err(err) = cx.text_system().add_fonts(
        fonts
            .iter()
            .map(|f| std::borrow::Cow::Borrowed(*f))
            .collect(),
    ) {
        eprintln!("thoughtbox: failed to load bundled writing fonts: {err}");
    }
}
