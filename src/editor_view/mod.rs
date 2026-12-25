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

/// Locates the directory containing Thoughtbox's bundled `.ttf` fonts:
/// 1. `<exe>/../Resources/Fonts` when running inside `Thoughtbox.app`
/// 2. `<exe>/../share/thoughtbox/fonts` when installed on Linux
/// 3. `<CARGO_MANIFEST_DIR>/assets/fonts` when running via `cargo` / tests / dev binaries
fn bundled_font_dir() -> Option<std::path::PathBuf> {
    match std::env::current_exe() {
        Ok(exe) => {
            if let Some(contents) = exe.parent().and_then(|macos| macos.parent()) {
                let bundle_fonts = contents.join("Resources").join("Fonts");
                if bundle_fonts.is_dir() {
                    return Some(bundle_fonts);
                }
                let linux_fonts = contents.join("share/thoughtbox/fonts");
                if !cfg!(target_os = "macos") && linux_fonts.is_dir() {
                    return Some(linux_fonts);
                }
            }
        }
        Err(err) => {
            eprintln!("thoughtbox: failed to resolve current executable path: {err}");
        }
    }
    let dev_fonts = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("fonts");
    dev_fonts.is_dir().then_some(dev_fonts)
}

fn bundled_ttf_paths() -> Vec<std::path::PathBuf> {
    let Some(dir) = bundled_font_dir() else {
        eprintln!("thoughtbox: bundled font directory not found");
        return Vec::new();
    };
    // arch:allow-blocking-io: one-time startup font asset load cached in OnceLock
    match std::fs::read_dir(&dir) {
        Ok(entries) => {
            let mut paths: Vec<std::path::PathBuf> = entries
                .filter_map(|entry| match entry {
                    Ok(e) => {
                        let path = e.path();
                        let is_ttf = path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf"));
                        is_ttf.then_some(path)
                    }
                    Err(err) => {
                        eprintln!("thoughtbox: failed to read font dir entry: {err}");
                        None
                    }
                })
                .collect();
            paths.sort();
            paths
        }
        Err(err) => {
            eprintln!(
                "thoughtbox: failed to inspect bundled font directory {}: {err}",
                dir.display()
            );
            Vec::new()
        }
    }
}

fn read_bundled_font_files() -> Vec<Vec<u8>> {
    let mut loaded = Vec::new();
    for path in bundled_ttf_paths() {
        // arch:allow-blocking-io: one-time startup font asset load cached in OnceLock
        match std::fs::read(&path) {
            Ok(bytes) => loaded.push(bytes),
            Err(err) => {
                eprintln!(
                    "thoughtbox: failed to read bundled font {}: {err}",
                    path.display()
                );
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        for path in [
            "/System/Library/Fonts/NewYork.ttf",
            "/System/Library/Fonts/NewYorkItalic.ttf",
        ] {
            // arch:allow-blocking-io: one-time startup macOS New York system face load cached in OnceLock
            match std::fs::read(path) {
                Ok(bytes) => loaded.push(bytes),
                Err(err) => {
                    eprintln!("thoughtbox: macOS system face unavailable at {path}: {err}");
                }
            }
        }
    }

    loaded
}

/// Registers Thoughtbox's bundled `.ttf` faces with macOS CoreText at process scope so
/// `kCTFontCascadeListAttribute` (`FontFallbacks`) resolves `"Paper Mono"` consistently in
/// dev binaries and headless tests just as `ATSApplicationFontsPath` does inside `Thoughtbox.app`.
#[cfg(target_os = "macos")]
fn register_coretext_bundled_fonts() {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::sync::Once;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            buf_len: isize,
            is_directory: u8,
        ) -> *const c_void;
        fn CFErrorGetCode(err: *const c_void) -> isize;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerRegisterFontsForURL(
            font_url: *const c_void,
            scope: u32,
            error: *mut *const c_void,
        ) -> u8;
    }

    const CT_FONT_MANAGER_SCOPE_PROCESS: u32 = 1;
    // `kCTFontManagerErrorAlreadyRegistered` in CoreText/CTFontManagerErrors.h.
    const CT_FONT_MANAGER_ERROR_ALREADY_REGISTERED: isize = 105;
    static REGISTER_ONCE: Once = Once::new();
    REGISTER_ONCE.call_once(|| {
        for path in bundled_ttf_paths() {
            let bytes = path.as_os_str().as_bytes();
            let Ok(len) = isize::try_from(bytes.len()) else {
                continue;
            };
            // SAFETY: `bytes` is a valid Unix path slice of length `len`; passing `null`
            // allocator uses `kCFAllocatorDefault`, and any returned `CFErrorRef` is released.
            unsafe {
                let url = CFURLCreateFromFileSystemRepresentation(
                    std::ptr::null(),
                    bytes.as_ptr(),
                    len,
                    0,
                );
                if !url.is_null() {
                    let mut err: *const c_void = std::ptr::null();
                    let ok = CTFontManagerRegisterFontsForURL(
                        url,
                        CT_FONT_MANAGER_SCOPE_PROCESS,
                        &mut err,
                    );
                    if ok == 0 && !err.is_null() {
                        let code = CFErrorGetCode(err);
                        if code != CT_FONT_MANAGER_ERROR_ALREADY_REGISTERED {
                            eprintln!(
                                "thoughtbox: CoreText font registration failed for {} (code {code})",
                                path.display()
                            );
                        }
                        CFRelease(err);
                    }
                    CFRelease(url);
                }
            }
        }
    });
}

fn cached_font_bytes() -> &'static [Vec<u8>] {
    static FONT_BYTES: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    FONT_BYTES.get_or_init(read_bundled_font_files)
}

/// Registers Thoughtbox's bundled writing/UI variable fonts (`Paper Mono`, `Geist Mono`,
/// `JetBrains Mono`, `Newsreader`, `Geist`, `Caveat`) with GPUI from `Contents/Resources/Fonts/`
/// (when running inside `Thoughtbox.app`) or `CARGO_MANIFEST_DIR/assets/fonts/` (in dev/tests),
/// plus macOS's dot-prefixed `New York` system face that CoreText hides from family lookup
/// unless registered in memory.
pub fn load_fonts(cx: &mut gpui::App) {
    #[cfg(target_os = "macos")]
    register_coretext_bundled_fonts();
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = cached_font_bytes()
        .iter()
        .map(|bytes| std::borrow::Cow::Borrowed(bytes.as_slice()))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("thoughtbox: failed to load bundled writing fonts: {err}");
    }
}

#[cfg(test)]
mod font_loader_tests {
    use super::{bundled_font_dir, cached_font_bytes, load_fonts};
    use crate::prefs::FONTS;
    #[cfg(target_os = "macos")]
    use crate::prefs::resolve_font_family;
    use gpui::TestAppContext;
    #[cfg(target_os = "macos")]
    use gpui::{Font, FontFeatures, FontId, FontStyle, FontWeight};
    #[cfg(target_os = "macos")]
    use std::collections::HashSet;

    #[cfg(target_os = "macos")]
    fn make_font(family: &str, weight: FontWeight, style: FontStyle) -> Font {
        Font {
            family: family.to_string().into(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight,
            style,
        }
    }

    #[gpui::test]
    fn bundled_font_assets_exist_and_load_cleanly_in_gpui(cx: &mut TestAppContext) {
        assert_eq!(FONTS.len(), 7);
        let dir = bundled_font_dir().expect("bundled font directory must exist in dev/tests");
        assert!(dir.join("LICENSES.txt").is_file());
        assert!(
            cached_font_bytes().len() >= 10,
            "expected 10+ font files (9 editor TTFs + Caveat + macOS New York), got {}",
            cached_font_bytes().len()
        );
        cx.update(load_fonts);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn curated_seven_fonts_resolve_distinctly_with_regular_bold_and_italic() {
        use gpui::PlatformTextSystem;

        let ts = gpui_apple::AppleTextSystem::new();
        let fonts: Vec<std::borrow::Cow<'static, [u8]>> = cached_font_bytes()
            .iter()
            .map(|bytes| std::borrow::Cow::Borrowed(bytes.as_slice()))
            .collect();
        ts.add_fonts(fonts)
            .expect("AppleTextSystem must register all bundled fonts");

        let sys_sans = ts
            .font_id(&make_font(
                ".AppleSystemUIFont",
                FontWeight::NORMAL,
                FontStyle::Normal,
            ))
            .expect("system sans baseline");

        let mut regular_ids: HashSet<FontId> = HashSet::new();
        for (idx, &display_name) in FONTS.iter().enumerate() {
            let family = resolve_font_family(display_name);
            let regular = ts
                .font_id(&make_font(family, FontWeight::NORMAL, FontStyle::Normal))
                .unwrap_or_else(|err| {
                    panic!(
                        "failed to resolve Regular for {display_name:?} (family {family:?}): {err}"
                    )
                });
            let bold = ts
                .font_id(&make_font(family, FontWeight::BOLD, FontStyle::Normal))
                .unwrap_or_else(|err| {
                    panic!("failed to resolve Bold for {display_name:?} (family {family:?}): {err}")
                });
            let italic = ts
                .font_id(&make_font(family, FontWeight::NORMAL, FontStyle::Italic))
                .unwrap_or_else(|err| {
                    panic!(
                        "failed to resolve Italic for {display_name:?} (family {family:?}): {err}"
                    )
                });

            assert_ne!(
                regular, sys_sans,
                "{display_name:?} (family {family:?}) unexpectedly fell back to .AppleSystemUIFont"
            );
            assert!(
                regular_ids.insert(regular),
                "{display_name:?} (family {family:?}) collided with another font's FontId ({regular:?})"
            );
            assert_ne!(
                regular, bold,
                "{display_name:?}: Bold must resolve distinctly from Regular"
            );
            assert_ne!(
                regular, italic,
                "{display_name:?}: Italic must resolve distinctly from Regular"
            );

            let gi = ts.glyph_for_char(regular, 'i').expect("glyph 'i'");
            let gm = ts.glyph_for_char(regular, 'm').expect("glyph 'm'");
            let wi = ts.advance(regular, gi).expect("advance 'i'").width;
            let wm = ts.advance(regular, gm).expect("advance 'm'").width;
            let is_mono = idx < 3;
            if is_mono {
                assert!(
                    (wi - wm).abs() < 1.0,
                    "{display_name:?} should be monospaced: advance('i')={wi} vs advance('m')={wm}"
                );
            } else {
                assert!(
                    wi < wm * 0.7,
                    "{display_name:?} should be proportional: advance('i')={wi} vs advance('m')={wm}"
                );
            }
        }
        assert_eq!(regular_ids.len(), 7);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn paper_mono_and_symbol_fallbacks_cover_all_macos_shortcut_glyphs() {
        use super::register_coretext_bundled_fonts;
        use crate::chrome::{MONO_FONT, symbol_font_fallbacks};
        use crate::design::keycap::UI_FONT;
        use gpui::{FontRun, PlatformTextSystem, px};

        register_coretext_bundled_fonts();
        let ts = gpui_apple::AppleTextSystem::new();
        let fonts: Vec<std::borrow::Cow<'static, [u8]>> = cached_font_bytes()
            .iter()
            .map(|bytes| std::borrow::Cow::Borrowed(bytes.as_slice()))
            .collect();
        ts.add_fonts(fonts)
            .expect("AppleTextSystem must register all bundled fonts");

        let fallbacks = symbol_font_fallbacks();
        assert_eq!(
            fallbacks.fallback_list(),
            &[MONO_FONT.to_string(), UI_FONT.to_string()]
        );

        let paper_id = ts
            .font_id(&make_font(MONO_FONT, FontWeight::NORMAL, FontStyle::Normal))
            .expect("Paper Mono must resolve");
        let symbols = ['⌥', '⇧', '⌘', '↵', '↩', '⌃'];
        for ch in symbols {
            assert!(
                ts.glyph_for_char(paper_id, ch).is_some(),
                "Paper Mono must natively contain macOS symbol {ch:?}"
            );
        }

        // Verify every curated writing font + UI_FONT shapes all shortcut symbols cleanly via
        // Paper Mono / SF Pro fallbacks (never dropping to Menlo or Lucida Grande).
        let menlo_id = ts
            .font_id(&make_font("Menlo", FontWeight::NORMAL, FontStyle::Normal))
            .ok();
        let lucida_id = ts
            .font_id(&make_font(
                "Lucida Grande",
                FontWeight::NORMAL,
                FontStyle::Normal,
            ))
            .ok();
        let sample = "⌥] ⌥[ ⇧⌘A ⇧⌘G ⌘↵ ⌘↩ ⌃/";
        let mut families: Vec<&str> = FONTS.iter().map(|f| resolve_font_family(f)).collect();
        families.push(UI_FONT);

        for family in families {
            let mut face = make_font(family, FontWeight::NORMAL, FontStyle::Normal);
            face.fallbacks = Some(fallbacks.clone());
            let fid = ts
                .font_id(&face)
                .unwrap_or_else(|e| panic!("failed to resolve {family:?} with fallbacks: {e}"));
            let line = ts.layout_line(
                sample,
                px(20.0),
                &[FontRun {
                    len: sample.len(),
                    font_id: fid,
                }],
            );
            let total_glyphs: usize = line.runs.iter().map(|r| r.glyphs.len()).sum();
            assert_eq!(
                total_glyphs,
                sample.chars().count(),
                "{family:?} must shape every glyph in {sample:?}"
            );
            for run in &line.runs {
                assert_ne!(
                    Some(run.font_id),
                    menlo_id,
                    "{family:?} unexpectedly fell back to Menlo"
                );
                assert_ne!(
                    Some(run.font_id),
                    lucida_id,
                    "{family:?} unexpectedly fell back to Lucida Grande"
                );
                // Any fallback run's glyphs must match Paper Mono's glyph coverage for symbols.
                if run.font_id != fid {
                    for g in &run.glyphs {
                        let ch = sample[g.index..].chars().next().unwrap();
                        let fallback_gid = ts.glyph_for_char(run.font_id, ch);
                        let paper_gid = ts.glyph_for_char(paper_id, ch);
                        assert_eq!(
                            fallback_gid, paper_gid,
                            "{family:?} fallback for {ch:?} should resolve to Paper Mono"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn inline_code_pill_bleed_tightens_against_adjacent_punctuation() {
        use super::paint_marks::code_pill_pad_x;
        let open = code_pill_pad_x(20.0, false);
        let tight = code_pill_pad_x(20.0, true);
        assert!(
            (2.0..=3.5).contains(&open),
            "open pad_x {open} should stay crisp inside proportional spaces"
        );
        assert!(
            (0.5..=1.0).contains(&tight),
            "tight pad_x {tight} must not swallow adjacent parentheses"
        );
        assert!(tight < open);
    }
}
