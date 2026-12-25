//! Startup helpers: CLI launch option parsing (`LaunchOptions`, `parse_args`) and
//! parallel warm-up for macOS Metal device, shader library, and render pipelines.
//!
//! Because Thoughtbox uses `gpui_apple/runtime_shaders` (so builds succeed on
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

/// The tutorial, with its shortcuts spelled for this platform.
pub(super) fn welcome_doc() -> Editor {
    Editor::decode(&crate::design::keycap::localize_prose(include_str!(
        "../welcome.md"
    )))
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
    pub lab_model: Option<String>,
    pub lab_elapsed: Option<u64>,
    pub scan_progress: Option<f32>,
    pub scan_reveal: Option<f32>,
    pub scan_style: Option<prefs::ScanStyle>,
    pub lab_walk: bool,
    pub lab_hover: Option<usize>,
    pub no_caret: bool,
    pub sample_reviews: bool,
    pub sound_on: bool,
    pub scroll_y: Option<f32>,
    pub sidebar_scroll_y: Option<f32>,
    pub theme_transition_preview: Option<f32>,
    pub theme_transition_from: Option<String>,
    pub theme_transition_origin: Option<[f32; 2]>,
    pub smoke_prediction: Option<String>,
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
            lab_model: None,
            lab_elapsed: None,
            scan_progress: None,
            scan_reveal: None,
            scan_style: None,
            lab_walk: false,
            lab_hover: None,
            no_caret: false,
            sample_reviews: false,
            sound_on: false,
            scroll_y: None,
            sidebar_scroll_y: None,
            theme_transition_preview: None,
            theme_transition_from: None,
            theme_transition_origin: None,
            smoke_prediction: None,
        }
    }
}

fn parse_uv_origin(raw: &str) -> Option<[f32; 2]> {
    let (x, y) = raw.split_once(',')?;
    let x = x.parse::<f32>().ok()?;
    let y = y.parse::<f32>().ok()?;
    (x.is_finite() && y.is_finite()).then_some([x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)])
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
            "--lab-model" => opts.lab_model = Some(next_arg(&mut args, "--lab-model")),
            "--lab-elapsed" => {
                let raw = next_arg(&mut args, "--lab-elapsed");
                let Ok(secs) = raw.parse::<u64>() else {
                    eprintln!("Invalid --lab-elapsed seconds: {raw:?}");
                    std::process::exit(2);
                };
                opts.lab_elapsed = Some(secs);
            }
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
            "--lab-hover" => {
                let raw = next_arg(&mut args, "--lab-hover");
                let Ok(idx) = raw.parse::<usize>() else {
                    eprintln!("Invalid --lab-hover index: {raw:?}");
                    std::process::exit(2);
                };
                opts.lab_hover = Some(idx);
            }
            "--no-caret" => opts.no_caret = true,
            "--sample-reviews" => opts.sample_reviews = true,
            "--sound" => opts.sound_on = true,
            "--scroll" => opts.scroll_y = Some(parse_f32_arg(&mut args, "--scroll")),
            "--sidebar-scroll" => {
                opts.sidebar_scroll_y = Some(parse_f32_arg(&mut args, "--sidebar-scroll").max(0.0));
            }
            "--theme-transition-preview" => {
                opts.theme_transition_preview =
                    Some(parse_f32_arg(&mut args, "--theme-transition-preview").clamp(0.0, 1.0));
            }
            "--theme-transition-from" => {
                opts.theme_transition_from = Some(next_arg(&mut args, "--theme-transition-from"));
            }
            "--theme-transition-origin" => {
                let raw = next_arg(&mut args, "--theme-transition-origin");
                let Some(parsed) = parse_uv_origin(&raw) else {
                    eprintln!("Invalid --theme-transition-origin X,Y: {raw:?}");
                    std::process::exit(2);
                };
                opts.theme_transition_origin = Some(parsed);
            }
            "--smoke-prediction" => {
                opts.smoke_prediction = Some(next_arg(&mut args, "--smoke-prediction"));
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

pub(super) struct ThemePreviewConfig {
    pub target_theme: String,
    pub progress: f32,
    pub origin_uv: Option<[f32; 2]>,
}

pub(super) fn apply_cli_prefs(
    opts: &LaunchOptions,
    loaded_prefs: &mut prefs::Prefs,
    is_smoke: bool,
) -> Option<ThemePreviewConfig> {
    if let Some(theme) = &opts.theme {
        loaded_prefs.set_theme(theme);
    }
    let preview = opts.theme_transition_preview.map(|progress| {
        let target_theme = loaded_prefs.theme.clone();
        let from = opts
            .theme_transition_from
            .as_deref()
            .unwrap_or_else(|| crate::theme_transition::default_preview_from_theme(&target_theme));
        loaded_prefs.set_theme(from);
        ThemePreviewConfig {
            target_theme,
            progress,
            origin_uv: opts.theme_transition_origin,
        }
    });
    if let Some(font) = &opts.font {
        loaded_prefs.set_font(font);
    }
    if let Some(fs) = opts.font_size {
        loaded_prefs.font_size = prefs::font_size_from(fs);
    }
    if let Some(w) = opts.width {
        loaded_prefs.width = w;
        loaded_prefs.sanitize();
    }
    if let Some(scale) = opts.ui_scale {
        loaded_prefs.ui_scale = scale;
        loaded_prefs.sanitize();
    }
    if let Some(sw) = opts.sidebar_width {
        loaded_prefs.sidebar_width = sw;
        loaded_prefs.sanitize();
    }
    if is_smoke && !matches!(opts.panel.as_deref(), Some("settings-window" | "settings")) {
        // Offscreen editor smoke captures render opaque unless `--translucent` is passed,
        // keeping visual golden PNGs solid-alpha while Settings smoke shows the true default.
        loaded_prefs.translucent = opts.translucent;
    } else if opts.translucent {
        loaded_prefs.translucent = true;
    }
    if opts.highlight_current_line {
        loaded_prefs.highlight_current_line = true;
    }
    if let Some(style) = opts.scan_style {
        loaded_prefs.scan_style = style;
    }
    if opts.vim.is_some() {
        loaded_prefs.vim_mode = true;
    }
    if let Some(model) = &opts.lab_model {
        loaded_prefs.ai_model = model.clone();
    }
    if is_smoke && matches!(opts.panel.as_deref(), Some("settings-window" | "settings")) {
        // Smoke captures force Sound off unless `--sound` is explicitly requested.
        loaded_prefs.sound = opts.sound_on;
    }
    preview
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

    /// Releases the background Metal warm-up handle once the real window renderer is created.
    pub(crate) fn release(self) {}
}

pub(super) fn seed_sample_reviews(ws: &mut crate::control::workspace::Workspace) {
    if let Some(params) = serde_json::json!({
        "quote": "experiment",
        "occurrence": 1,
        "body": "Strong verb; keep this concrete.",
        "author": "Reviewer",
    })
    .as_object()
        && let Err(err) = ws.handle("review.comment", params)
    {
        eprintln!("thoughtbox: sample review comment failed: {}", err.message);
    }
    if let Some(sug) = serde_json::json!({
        "quote": "swap",
        "occurrence": 1,
        "replace": "switch",
        "body": "Tighter verb choice.",
        "author": "Reviewer",
    })
    .as_object()
        && let Err(err) = ws.handle("review.suggest", sug)
    {
        eprintln!(
            "thoughtbox: sample review suggestion failed: {}",
            err.message
        );
    }
}
