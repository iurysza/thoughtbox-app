//! Startup helpers: CLI launch option parsing (`LaunchOptions`, `parse_args`) and
//! parallel warm-up for macOS Metal device, shader library, and render pipelines.
//!
//! Because Thought Box RS uses `gpui_apple/runtime_shaders` (so builds succeed on
//! CommandLineTools-only Macs without Xcode's `metal` compiler), the first `MetalRenderer::new`
//! pays Metal device discovery, `newLibraryWithSource`, and 12 render pipeline compilations.
//! Running this on a background thread at process entry overlaps it with main-thread Carbon TIS
//! and AppKit initialization; when `cx.open_window` subsequently constructs its renderer, Metal
//! hits its in-process library and PSO caches in ~1 ms.

use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::sync::mpsc::{self, Receiver, SyncSender};
#[cfg(target_os = "macos")]
use std::thread;

use editor::Editor;

use crate::chrome;
use crate::prefs;
use crate::startup_trace;
use crate::ui::settings::Section;

/// Typed CLI selection target for deterministic `--smoke` captures (`--select`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SmokeSelection {
    /// `--select <block>:<start>..<end_block>:<end>` (character offsets in 0-based non-blank blocks).
    Range {
        start_block: usize,
        start_char: usize,
        end_block: usize,
        end_char: usize,
    },
    /// `--select block:<index>` (whole-paragraph selection with block frame + rail).
    WholeBlock(usize),
}

fn parse_smoke_selection(raw: &str) -> Option<SmokeSelection> {
    if let Some(rest) = raw.strip_prefix("block:") {
        return rest.parse::<usize>().ok().map(SmokeSelection::WholeBlock);
    }
    let (lhs, rhs) = raw.split_once("..")?;
    let (sb, sc) = lhs.split_once(':')?;
    let (eb, ec) = rhs.split_once(':')?;
    Some(SmokeSelection::Range {
        start_block: sb.parse().ok()?,
        start_char: sc.parse().ok()?,
        end_block: eb.parse().ok()?,
        end_char: ec.parse().ok()?,
    })
}

pub(super) fn apply_smoke_selection(doc: &mut Editor, sel: &SmokeSelection) {
    let content_lines: Vec<_> = doc
        .lines()
        .into_iter()
        .filter(|l| l.kind != editor::LineKind::Blank)
        .collect();
    let text = doc.text().to_string();
    let char_to_byte = |block_range: &std::ops::Range<usize>, ch: usize| -> usize {
        let slice = &text[block_range.clone()];
        slice
            .char_indices()
            .nth(ch)
            .map_or(block_range.end, |(rel, _)| block_range.start + rel)
    };
    match sel {
        SmokeSelection::WholeBlock(idx) => {
            if let Some(line) = content_lines.get(*idx) {
                doc.select(line.range.clone());
            }
        }
        SmokeSelection::Range {
            start_block,
            start_char,
            end_block,
            end_char,
        } => {
            if let (Some(s_line), Some(e_line)) = (
                content_lines.get(*start_block),
                content_lines.get(*end_block),
            ) {
                let start = char_to_byte(&s_line.range, *start_char);
                let end = char_to_byte(&e_line.range, *end_char);
                doc.select(start..end);
            }
        }
    }
}

pub(super) struct LaunchOptions {
    pub smoke: Option<PathBuf>,
    pub file: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub size: (f32, f32),
    pub output_size: Option<(u32, u32)>,
    pub edit: bool,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<f32>,
    pub width: Option<f32>,
    pub ui_scale: Option<f32>,
    pub sidebar_width: Option<f32>,
    pub translucent: bool,
    pub highlight_current_line: bool,
    pub panel: Option<String>,
    pub palette_query: Option<String>,
    pub select: Option<SmokeSelection>,
    pub selection_morph: Option<f32>,
    pub settings_tab: Option<Section>,
    pub settings_scroll: f32,
    pub settings_menu: Option<String>,
    pub vim: Option<String>,
    pub lab_mode: Option<String>,
    pub lab_scan: bool,
    pub scan_progress: Option<f32>,
    pub scan_reveal: Option<f32>,
    pub scan_style: Option<prefs::ScanStyle>,
    pub lab_walk: bool,
    pub no_caret: bool,
    pub sample_reviews: bool,
    pub sound_on: bool,
    pub scroll_y: Option<f32>,
    pub sidebar_scroll_y: Option<f32>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            smoke: None,
            file: None,
            socket: None,
            size: (chrome::REF_WINDOW_WIDTH, chrome::REF_WINDOW_HEIGHT),
            output_size: None,
            edit: false,
            theme: None,
            font: None,
            font_size: None,
            width: None,
            ui_scale: None,
            sidebar_width: None,
            translucent: false,
            highlight_current_line: false,
            panel: None,
            palette_query: None,
            select: None,
            selection_morph: None,
            settings_tab: None,
            settings_scroll: 0.0,
            settings_menu: None,
            vim: None,
            lab_mode: None,
            lab_scan: false,
            scan_progress: None,
            scan_reveal: None,
            scan_style: None,
            lab_walk: false,
            no_caret: false,
            sample_reviews: false,
            sound_on: false,
            scroll_y: None,
            sidebar_scroll_y: None,
        }
    }
}

fn parse_size(raw: &str) -> Option<(f32, f32)> {
    let (w, h) = raw.split_once('x').or_else(|| raw.split_once('X'))?;
    let w = w.parse::<f32>().ok()?;
    let h = h.parse::<f32>().ok()?;
    (w >= 200.0 && h >= 200.0).then_some((w, h))
}

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> String {
    match args.next() {
        Some(v) => v,
        None => {
            eprintln!("Missing value after {flag}");
            std::process::exit(2);
        }
    }
}

fn parse_f32_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> f32 {
    let raw = next_arg(args, flag);
    match raw.parse::<f32>() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("Invalid {flag} value {raw:?}: {err}");
            std::process::exit(2);
        }
    }
}

pub(super) fn parse_args() -> LaunchOptions {
    let mut opts = LaunchOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => opts.smoke = Some(PathBuf::from(next_arg(&mut args, "--smoke"))),
            "--socket" => opts.socket = Some(PathBuf::from(next_arg(&mut args, "--socket"))),
            "--size" => {
                let raw = next_arg(&mut args, "--size");
                let Some(parsed) = parse_size(&raw) else {
                    eprintln!("Invalid --size WxH: {raw:?}");
                    std::process::exit(2);
                };
                opts.size = parsed;
            }
            "--output-size" => {
                let raw = next_arg(&mut args, "--output-size");
                let Some((w, h)) = parse_size(&raw) else {
                    eprintln!("Invalid --output-size WxH: {raw:?}");
                    std::process::exit(2);
                };
                opts.output_size = Some((w as u32, h as u32));
            }
            "--edit" => opts.edit = true,
            "--theme" => opts.theme = Some(next_arg(&mut args, "--theme")),
            "--font" => opts.font = Some(next_arg(&mut args, "--font")),
            "--font-size" => opts.font_size = Some(parse_f32_arg(&mut args, "--font-size")),
            "--width" => opts.width = Some(parse_f32_arg(&mut args, "--width")),
            "--ui-scale" => opts.ui_scale = Some(parse_f32_arg(&mut args, "--ui-scale")),
            "--sidebar-width" => {
                opts.sidebar_width = Some(parse_f32_arg(&mut args, "--sidebar-width"));
            }
            "--translucent" => opts.translucent = true,
            "--highlight-current-line" => opts.highlight_current_line = true,
            "--panel" => opts.panel = Some(next_arg(&mut args, "--panel")),
            "--palette-query" => {
                opts.palette_query = Some(next_arg(&mut args, "--palette-query"));
            }
            "--select" => {
                let raw = next_arg(&mut args, "--select");
                let Some(parsed) = parse_smoke_selection(&raw) else {
                    eprintln!("Invalid --select spec (expected block:N or B:S..B:E): {raw:?}");
                    std::process::exit(2);
                };
                opts.select = Some(parsed);
            }
            "--selection-morph" => {
                opts.selection_morph = Some(parse_f32_arg(&mut args, "--selection-morph"));
            }
            "--settings-tab" => {
                let raw = next_arg(&mut args, "--settings-tab");
                opts.settings_tab = Some(Section::from_cli(&raw));
            }
            "--settings-scroll" => {
                opts.settings_scroll = parse_f32_arg(&mut args, "--settings-scroll").max(0.0);
            }
            "--settings-menu" => {
                opts.settings_menu = Some(next_arg(&mut args, "--settings-menu"));
            }
            "--vim" => opts.vim = Some(next_arg(&mut args, "--vim")),
            "--lab" => opts.lab_mode = Some(next_arg(&mut args, "--lab")),
            "--scan" => opts.lab_scan = true,
            "--scan-progress" => {
                opts.scan_progress = Some(parse_f32_arg(&mut args, "--scan-progress"));
            }
            "--scan-reveal" => {
                opts.scan_reveal = Some(parse_f32_arg(&mut args, "--scan-reveal"));
            }
            "--scan-style" => {
                let raw = next_arg(&mut args, "--scan-style");
                let Some(style) = prefs::ScanStyle::parse(&raw) else {
                    eprintln!(
                        "Invalid --scan-style (expected beam, liquid, prism, or comet): {raw:?}"
                    );
                    std::process::exit(2);
                };
                opts.scan_style = Some(style);
            }
            "--walk" => opts.lab_walk = true,
            "--no-caret" => opts.no_caret = true,
            "--sample-reviews" => opts.sample_reviews = true,
            "--sound" => opts.sound_on = true,
            "--scroll" => opts.scroll_y = Some(parse_f32_arg(&mut args, "--scroll")),
            "--sidebar-scroll" => {
                opts.sidebar_scroll_y = Some(parse_f32_arg(&mut args, "--sidebar-scroll").max(0.0));
            }
            other if !other.starts_with('-') => opts.file = Some(PathBuf::from(other)),
            other => {
                eprintln!("Unknown option: {other}");
                std::process::exit(2);
            }
        }
    }
    opts
}

pub(crate) struct MetalPrewarm {
    #[cfg(target_os = "macos")]
    ready_rx: Option<Receiver<()>>,
    #[cfg(target_os = "macos")]
    _keep_alive_tx: Option<SyncSender<()>>,
}

impl MetalPrewarm {
    /// Spawns background Metal shader & pipeline warm-up on macOS; no-op elsewhere.
    pub(crate) fn spawn() -> Self {
        #[cfg(target_os = "macos")]
        {
            let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);
            let (keep_alive_tx, keep_alive_rx) = mpsc::sync_channel::<()>(0);
            let spawned = thread::Builder::new()
                .name("metal-prewarm".into())
                .spawn(move || {
                    let t0 = startup_trace::enabled().then(std::time::Instant::now);
                    let renderer =
                        gpui_apple::metal_renderer::new_renderer(Default::default(), false, false);
                    if let Some(t0) = t0 {
                        eprintln!(
                            "[startup] bg_metal_prewarm_done         ({:>6.2}ms)",
                            t0.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    if ready_tx.send(()).is_err() {
                        return;
                    }
                    // Keep the warmed device, library, and PSOs alive until the real window's
                    // renderer has populated from Metal's in-process cache, then drop off-thread.
                    if keep_alive_rx.recv().is_err() {
                        // Main thread dropped handle immediately.
                    }
                    drop(renderer);
                });
            match spawned {
                Ok(_join) => Self {
                    ready_rx: Some(ready_rx),
                    _keep_alive_tx: Some(keep_alive_tx),
                },
                Err(err) => {
                    eprintln!("thoughtbox: metal prewarm thread unavailable: {err}");
                    Self {
                        ready_rx: None,
                        _keep_alive_tx: None,
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self {}
        }
    }

    /// Waits until background Metal warm-up has populated the in-process shader cache.
    pub(crate) fn wait_ready(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(rx) = self.ready_rx.take()
            && rx.recv().is_err()
        {
            // Prewarm thread exited without signaling.
        }
        startup_trace::mark("metal_prewarm_ready");
    }
}
