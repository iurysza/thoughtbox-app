//! Native GPUI editor view layer ported from `refs/quiet-md/src/editor/`,
//! driving the pure [`editor::Editor`] document model.

mod alt_geom;
pub mod autocomplete;
pub mod bidi;
mod checkbox;
mod clipboard_ops;
mod current_line;
mod inline_pill;
pub mod keymap;
mod lab_hit;
mod links;
pub mod metrics;
mod overflow_preview;
mod paint_marks;
mod render;
mod review_fx;
mod scan;
mod selection;
mod selection_morph;
mod shaped_cache;
mod table;
pub mod text;
pub mod view;
mod vim_fx;
mod wrap;

pub use autocomplete::PredictionPolicy;
pub use links::{DISPLAY_HREF_MAX_LEN, HoveredLink, display_href, format_link_tooltip};
pub use overflow_preview::OverflowLanding;
pub use view::{
    AlternateMarks, BlockSelection, CaretVisibility, ClipboardMode, EditorLabView, EditorMode,
    EditorView, EditorViewEvent, EditorViewOptions, LabPaintItem, LabPaintKind, RenderMode,
};
#[cfg(feature = "test-support")]
pub use view::{FrameStats, PaintedInlineAlt};
pub(crate) use vim_fx::keystroke_to_vim_chord;

/// Registers bundled writing and UI fonts (`IBM Plex Mono` + `Caveat`) with GPUI,
/// plus macOS's dot-prefixed system faces (`SF Mono` and `New York`) that CoreText
/// hides from family lookup unless registered in memory.
pub fn load_fonts(cx: &mut gpui::App) {
    let mut fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/fonts/IBMPlexMono-Bold.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/fonts/IBMPlexMono-Italic.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!(
            "../../assets/fonts/IBMPlexMono-BoldItalic.ttf"
        )),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/fonts/Caveat-Variable.ttf")),
    ];
    #[cfg(target_os = "macos")]
    {
        static MACOS_SYSTEM_FACES: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
        let faces = MACOS_SYSTEM_FACES.get_or_init(|| {
            [
                "/System/Library/Fonts/SFNSMono.ttf",
                "/System/Library/Fonts/SFNSMonoItalic.ttf",
                "/System/Library/Fonts/NewYork.ttf",
                "/System/Library/Fonts/NewYorkItalic.ttf",
            ]
            .into_iter()
            .filter_map(|p| std::fs::read(p).ok())
            .collect()
        });
        for bytes in faces {
            fonts.push(std::borrow::Cow::Borrowed(bytes.as_slice()));
        }
    }
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("thoughtbox: failed to load bundled writing fonts: {err}");
    }
}
