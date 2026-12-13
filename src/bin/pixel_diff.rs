//! Quantitative pixel comparison and geometry probe tool for Thought Box visual regression.
//!
//! Compares freshly rendered GPUI captures against canonical native golden frames
//! at matching dimensions. Always reports full-frame metrics alongside any masked metrics so
//! nonzero differences are never hidden.

use image::{ImageBuffer, Rgb, RgbImage};
use serde::Serialize;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Rect {
    fn parse(raw: &str) -> Result<Self, String> {
        let parts: Vec<&str> = raw.split(',').collect();
        if parts.len() != 4 {
            return Err(format!("expected x,y,w,h rect, got '{raw}'"));
        }
        let parse_u32 = |s: &str| {
            s.trim()
                .parse::<u32>()
                .map_err(|e| format!("invalid integer '{s}' in rect '{raw}': {e}"))
        };
        Ok(Self {
            x: parse_u32(parts[0])?,
            y: parse_u32(parts[1])?,
            w: parse_u32(parts[2])?,
            h: parse_u32(parts[3])?,
        })
    }

    fn contains(self, px: u32, py: u32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x.saturating_add(self.w)
            && py < self.y.saturating_add(self.h)
    }

    fn clamped(self, max_w: u32, max_h: u32) -> Self {
        let x = self.x.min(max_w);
        let y = self.y.min(max_h);
        let w = self.w.min(max_w.saturating_sub(x));
        let h = self.h.min(max_h.saturating_sub(y));
        Self { x, y, w, h }
    }
}

#[derive(Clone, Debug, Serialize)]
struct DiffMetrics {
    evaluated_pixels: u64,
    diff_pixels: u64,
    diff_pct: f64,
    mae_255: f64,
    mae_norm: f64,
    rmse_255: f64,
    psnr_db: Option<f64>,
    max_channel_diff: u8,
    mean_abs_r: f64,
    mean_abs_g: f64,
    mean_abs_b: f64,
}

#[derive(Clone, Debug, Serialize)]
struct RegionDiff {
    name: &'static str,
    rect: Rect,
    metrics: DiffMetrics,
}

#[derive(Clone, Debug, Serialize)]
struct CompareReport {
    reference: String,
    actual: String,
    width: u32,
    height: u32,
    crop: Rect,
    tolerance: u8,
    masks: Vec<Rect>,
    full_frame: DiffMetrics,
    unmasked: Option<DiffMetrics>,
    masked_pixels: u64,
    regions: Vec<RegionDiff>,
    diff_image: Option<String>,
    side_by_side_image: Option<String>,
    pass: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
struct ProbeBox {
    name: &'static str,
    search_rect: Rect,
    bbox: Option<Rect>,
}

#[derive(Clone, Debug, Serialize)]
struct ProbeReport {
    image: String,
    width: u32,
    height: u32,
    bg_hex: String,
    tolerance: u8,
    regions: Vec<ProbeBox>,
}

enum Command {
    Compare {
        reference: PathBuf,
        actual: PathBuf,
        tolerance: u8,
        masks: Vec<Rect>,
        crop: Option<Rect>,
        diff_out: Option<PathBuf>,
        side_by_side_out: Option<PathBuf>,
        regions: bool,
        max_diff_pct: Option<f64>,
        json: bool,
    },
    Probe {
        image: PathBuf,
        tolerance: u8,
        json: bool,
    },
    Help,
}

fn usage() -> &'static str {
    "Usage:
  pixel_diff <reference.png> <actual.png> [options]
  pixel_diff --probe <image.png> [--tolerance <u8>] [--json]

Options:
  --tolerance <u8>        Max per-channel abs delta treated as matching (default: 0)
  --mask <x,y,w,h>        Mask out a region (repeatable); full_frame is still reported
  --crop <x,y,w,h>        Restrict comparison to a sub-rectangle
  --diff-out <path.png>      Save amplified diff visualization PNG
  --side-by-side <path.png>  Save [golden | actual | amplified diff] comparison strip PNG
  --regions                  Report per-chrome-region diff metrics
  --max-diff-pct <f64>    Exit 2 if evaluated diff_pct exceeds threshold
  --json                  Emit JSON report
  -h, --help              Show this help"
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Help);
    }

    let mut i = 0;
    let mut probe_path: Option<PathBuf> = None;
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut tolerance: u8 = 0;
    let mut masks: Vec<Rect> = Vec::new();
    let mut crop: Option<Rect> = None;
    let mut diff_out: Option<PathBuf> = None;
    let mut side_by_side_out: Option<PathBuf> = None;
    let mut regions = false;
    let mut max_diff_pct: Option<f64> = None;
    let mut json = false;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--probe" => {
                i += 1;
                let p = args.get(i).ok_or("--probe requires a file path")?;
                probe_path = Some(PathBuf::from(p));
            }
            "--tolerance" | "--tol" => {
                i += 1;
                let v = args.get(i).ok_or("--tolerance requires a u8 value")?;
                tolerance = v
                    .parse::<u8>()
                    .map_err(|e| format!("invalid --tolerance '{v}': {e}"))?;
            }
            "--mask" => {
                i += 1;
                let v = args.get(i).ok_or("--mask requires x,y,w,h")?;
                masks.push(Rect::parse(v)?);
            }
            "--crop" => {
                i += 1;
                let v = args.get(i).ok_or("--crop requires x,y,w,h")?;
                crop = Some(Rect::parse(v)?);
            }
            "--diff-out" => {
                i += 1;
                let v = args.get(i).ok_or("--diff-out requires a file path")?;
                diff_out = Some(PathBuf::from(v));
            }
            "--side-by-side" => {
                i += 1;
                let v = args.get(i).ok_or("--side-by-side requires a file path")?;
                side_by_side_out = Some(PathBuf::from(v));
            }
            "--regions" => regions = true,
            "--max-diff-pct" => {
                i += 1;
                let v = args.get(i).ok_or("--max-diff-pct requires a float")?;
                let parsed = v
                    .parse::<f64>()
                    .map_err(|e| format!("invalid --max-diff-pct '{v}': {e}"))?;
                if !parsed.is_finite() || parsed < 0.0 {
                    return Err(format!("--max-diff-pct must be >= 0, got '{v}'"));
                }
                max_diff_pct = Some(parsed);
            }
            "--json" => json = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown option '{other}'"));
            }
            other => positional.push(PathBuf::from(other)),
        }
        i += 1;
    }

    if let Some(image) = probe_path {
        return Ok(Command::Probe {
            image,
            tolerance: if tolerance == 0 { 12 } else { tolerance },
            json,
        });
    }

    if positional.len() != 2 {
        return Err(format!(
            "expected 2 image paths (<reference.png> <actual.png>), got {}",
            positional.len()
        ));
    }

    Ok(Command::Compare {
        reference: positional[0].clone(),
        actual: positional[1].clone(),
        tolerance,
        masks,
        crop,
        diff_out,
        side_by_side_out,
        regions,
        max_diff_pct,
        json,
    })
}

fn load_rgb(path: &Path) -> Result<RgbImage, String> {
    let img = image::open(path).map_err(|e| format!("failed to open '{}': {e}", path.display()))?;
    Ok(img.to_rgb8())
}

#[derive(Default)]
struct Accumulator {
    evaluated: u64,
    diff_pixels: u64,
    sum_abs_r: u64,
    sum_abs_g: u64,
    sum_abs_b: u64,
    sum_sq: u128,
    max_channel_diff: u8,
}

impl Accumulator {
    fn record(&mut self, a: Rgb<u8>, b: Rgb<u8>, tolerance: u8) -> u8 {
        let dr = a[0].abs_diff(b[0]);
        let dg = a[1].abs_diff(b[1]);
        let db = a[2].abs_diff(b[2]);
        let max_d = dr.max(dg).max(db);

        self.evaluated += 1;
        if max_d > tolerance {
            self.diff_pixels += 1;
        }
        self.sum_abs_r += u64::from(dr);
        self.sum_abs_g += u64::from(dg);
        self.sum_abs_b += u64::from(db);
        self.sum_sq += u128::from(dr) * u128::from(dr)
            + u128::from(dg) * u128::from(dg)
            + u128::from(db) * u128::from(db);
        if max_d > self.max_channel_diff {
            self.max_channel_diff = max_d;
        }
        max_d
    }

    fn finish(self) -> DiffMetrics {
        if self.evaluated == 0 {
            return DiffMetrics {
                evaluated_pixels: 0,
                diff_pixels: 0,
                diff_pct: 0.0,
                mae_255: 0.0,
                mae_norm: 0.0,
                rmse_255: 0.0,
                psnr_db: None,
                max_channel_diff: 0,
                mean_abs_r: 0.0,
                mean_abs_g: 0.0,
                mean_abs_b: 0.0,
            };
        }
        let n = self.evaluated as f64;
        let channels = n * 3.0;
        let total_abs = (self.sum_abs_r + self.sum_abs_g + self.sum_abs_b) as f64;
        let mae_255 = total_abs / channels;
        let mse = (self.sum_sq as f64) / channels;
        let rmse_255 = mse.sqrt();
        let psnr_db = if mse == 0.0 {
            None
        } else {
            Some(20.0 * (255.0_f64 / rmse_255).log10())
        };
        DiffMetrics {
            evaluated_pixels: self.evaluated,
            diff_pixels: self.diff_pixels,
            diff_pct: (self.diff_pixels as f64) * 100.0 / n,
            mae_255,
            mae_norm: mae_255 / 255.0,
            rmse_255,
            psnr_db,
            max_channel_diff: self.max_channel_diff,
            mean_abs_r: (self.sum_abs_r as f64) / n,
            mean_abs_g: (self.sum_abs_g as f64) / n,
            mean_abs_b: (self.sum_abs_b as f64) / n,
        }
    }
}

fn chrome_regions(w: u32, h: u32) -> Vec<(&'static str, Rect)> {
    let sx = |f: f64| ((w as f64) * f).round() as u32;
    let sy = |f: f64| ((h as f64) * f).round() as u32;
    vec![
        (
            "top_left_wordcount",
            Rect {
                x: 0,
                y: sy(0.03),
                w: sx(0.20),
                h: sy(0.08),
            },
        ),
        (
            "top_right_shortcuts",
            Rect {
                x: sx(0.92),
                y: sy(0.03),
                w: w - sx(0.92),
                h: sy(0.08),
            },
        ),
        (
            "bottom_left_files",
            Rect {
                x: 0,
                y: sy(0.92),
                w: sx(0.14),
                h: h - sy(0.92),
            },
        ),
        (
            "bottom_center_lab_alts",
            Rect {
                x: sx(0.42),
                y: sy(0.92),
                w: sx(0.16),
                h: h - sy(0.92),
            },
        ),
        (
            "bottom_right_panels",
            Rect {
                x: sx(0.88),
                y: sy(0.92),
                w: w - sx(0.88),
                h: h - sy(0.92),
            },
        ),
        (
            "editor_column",
            Rect {
                x: sx(0.18),
                y: sy(0.14),
                w: sx(0.64),
                h: sy(0.72),
            },
        ),
    ]
}

fn compare_images(
    reference: &RgbImage,
    actual: &RgbImage,
    tolerance: u8,
    masks: &[Rect],
    crop_opt: Option<Rect>,
    want_regions: bool,
    want_diff_img: bool,
) -> Result<(CompareReport, Option<RgbImage>), String> {
    if reference.dimensions() != actual.dimensions() {
        return Err(format!(
            "dimension mismatch: reference is {}x{}, actual is {}x{} (comparisons require matching dimensions)",
            reference.width(),
            reference.height(),
            actual.width(),
            actual.height()
        ));
    }

    let (w, h) = reference.dimensions();
    let crop = crop_opt.unwrap_or(Rect { x: 0, y: 0, w, h }).clamped(w, h);

    if crop.w == 0 || crop.h == 0 {
        return Err("effective crop rectangle is empty".to_string());
    }

    let mut full_acc = Accumulator::default();
    let mut unmasked_acc = Accumulator::default();
    let mut masked_pixels: u64 = 0;

    let mut diff_img = if want_diff_img {
        Some(ImageBuffer::new(crop.w, crop.h))
    } else {
        None
    };

    for y in crop.y..(crop.y + crop.h) {
        for x in crop.x..(crop.x + crop.w) {
            let rp = *reference.get_pixel(x, y);
            let ap = *actual.get_pixel(x, y);
            let max_d = full_acc.record(rp, ap, tolerance);
            let is_masked = masks.iter().any(|m| m.contains(x, y));

            if is_masked {
                masked_pixels += 1;
            } else {
                unmasked_acc.record(rp, ap, tolerance);
            }

            if let Some(out) = diff_img.as_mut() {
                let pixel = if is_masked {
                    Rgb([rp[0] / 4, rp[1] / 4, (rp[2] / 4).saturating_add(48)])
                } else if max_d > tolerance {
                    let boost = max_d.saturating_mul(4).max(96);
                    Rgb([255, 255u8.saturating_sub(boost), boost / 2])
                } else {
                    Rgb([rp[0] / 3, rp[1] / 3, rp[2] / 3])
                };
                out.put_pixel(x - crop.x, y - crop.y, pixel);
            }
        }
    }

    let mut regions = Vec::new();
    if want_regions {
        for (name, rect) in chrome_regions(w, h) {
            let r = rect.clamped(w, h);
            let mut acc = Accumulator::default();
            for y in r.y..(r.y + r.h) {
                for x in r.x..(r.x + r.w) {
                    if !masks.iter().any(|m| m.contains(x, y)) {
                        acc.record(
                            *reference.get_pixel(x, y),
                            *actual.get_pixel(x, y),
                            tolerance,
                        );
                    }
                }
            }
            regions.push(RegionDiff {
                name,
                rect: r,
                metrics: acc.finish(),
            });
        }
    }

    let report = CompareReport {
        reference: String::new(),
        actual: String::new(),
        width: w,
        height: h,
        crop,
        tolerance,
        masks: masks.to_vec(),
        full_frame: full_acc.finish(),
        unmasked: if masks.is_empty() {
            None
        } else {
            Some(unmasked_acc.finish())
        },
        masked_pixels,
        regions,
        diff_image: None,
        side_by_side_image: None,
        pass: None,
    };

    Ok((report, diff_img))
}

fn compose_side_by_side(
    reference: &RgbImage,
    actual: &RgbImage,
    diff: &RgbImage,
    crop: Rect,
) -> RgbImage {
    const GAP: u32 = 4;
    const BANNER_H: u32 = 6;
    let total_w = crop.w * 3 + GAP * 2;
    let total_h = crop.h + BANNER_H;
    let mut out = ImageBuffer::from_pixel(total_w, total_h, Rgb([36, 38, 44]));

    let panels: [(u32, Rgb<u8>); 3] = [
        (0, Rgb([76, 175, 80])),                    // Golden (green)
        (crop.w + GAP, Rgb([66, 165, 245])),        // Actual (blue)
        (crop.w * 2 + GAP * 2, Rgb([239, 83, 80])), // Amplified diff (red)
    ];
    for (x_off, color) in panels {
        for y in 0..BANNER_H {
            for x in 0..crop.w {
                out.put_pixel(x_off + x, y, color);
            }
        }
    }

    for y in 0..crop.h {
        for x in 0..crop.w {
            out.put_pixel(
                x,
                BANNER_H + y,
                *reference.get_pixel(crop.x + x, crop.y + y),
            );
            out.put_pixel(
                crop.w + GAP + x,
                BANNER_H + y,
                *actual.get_pixel(crop.x + x, crop.y + y),
            );
            out.put_pixel(
                crop.w * 2 + GAP * 2 + x,
                BANNER_H + y,
                *diff.get_pixel(x, y),
            );
        }
    }
    out
}

fn probe_image(path: &Path, tolerance: u8) -> Result<ProbeReport, String> {
    let img = load_rgb(path)?;
    let (w, h) = img.dimensions();
    let sample_x = 5.min(w.saturating_sub(1));
    let sample_y = 5.min(h.saturating_sub(1));
    let bg = *img.get_pixel(sample_x, sample_y);

    let regions = chrome_regions(w, h)
        .into_iter()
        .map(|(name, raw_rect)| {
            let r = raw_rect.clamped(w, h);
            let mut min_x = w;
            let mut min_y = h;
            let mut max_x: Option<u32> = None;
            let mut max_y: Option<u32> = None;

            for y in r.y..(r.y + r.h) {
                for x in r.x..(r.x + r.w) {
                    let p = *img.get_pixel(x, y);
                    let d = p[0]
                        .abs_diff(bg[0])
                        .max(p[1].abs_diff(bg[1]))
                        .max(p[2].abs_diff(bg[2]));
                    if d > tolerance {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = Some(max_x.map_or(x, |v| v.max(x)));
                        max_y = Some(max_y.map_or(y, |v| v.max(y)));
                    }
                }
            }

            let bbox = match (max_x, max_y) {
                (Some(x1), Some(y1)) => Some(Rect {
                    x: min_x,
                    y: min_y,
                    w: x1 - min_x + 1,
                    h: y1 - min_y + 1,
                }),
                _ => None,
            };

            ProbeBox {
                name,
                search_rect: r,
                bbox,
            }
        })
        .collect();

    Ok(ProbeReport {
        image: path.display().to_string(),
        width: w,
        height: h,
        bg_hex: format!("#{:02x}{:02x}{:02x}", bg[0], bg[1], bg[2]),
        tolerance,
        regions,
    })
}

fn format_psnr(psnr: Option<f64>) -> String {
    match psnr {
        Some(v) => format!("{v:.2} dB"),
        None => "inf dB".to_string(),
    }
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_args(&args)? {
        Command::Help => {
            println!("{}", usage());
            Ok(ExitCode::SUCCESS)
        }
        Command::Probe {
            image,
            tolerance,
            json,
        } => {
            let report = probe_image(&image, tolerance)?;
            if json {
                let out = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{out}");
            } else {
                println!(
                    "probe {} ({}x{}, bg={}, tol={}):",
                    report.image, report.width, report.height, report.bg_hex, report.tolerance
                );
                for r in &report.regions {
                    match r.bbox {
                        Some(b) => {
                            println!("  {:24} bbox=({}, {}) {}x{}", r.name, b.x, b.y, b.w, b.h)
                        }
                        None => println!("  {:24} empty", r.name),
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Compare {
            reference,
            actual,
            tolerance,
            masks,
            crop,
            diff_out,
            side_by_side_out,
            regions,
            max_diff_pct,
            json,
        } => {
            let ref_img = load_rgb(&reference)?;
            let act_img = load_rgb(&actual)?;
            let want_diff = diff_out.is_some() || side_by_side_out.is_some();
            let (mut report, diff_img) = compare_images(
                &ref_img, &act_img, tolerance, &masks, crop, regions, want_diff,
            )?;

            report.reference = reference.display().to_string();
            report.actual = actual.display().to_string();

            if let (Some(path), Some(img)) = (diff_out.as_ref(), diff_img.as_ref()) {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create dir '{}': {e}", parent.display()))?;
                }
                img.save(path)
                    .map_err(|e| format!("failed to save diff image '{}': {e}", path.display()))?;
                report.diff_image = Some(path.display().to_string());
            }

            if let (Some(path), Some(img)) = (side_by_side_out.as_ref(), diff_img.as_ref()) {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create dir '{}': {e}", parent.display()))?;
                }
                let composite = compose_side_by_side(&ref_img, &act_img, img, report.crop);
                composite.save(path).map_err(|e| {
                    format!(
                        "failed to save side-by-side image '{}': {e}",
                        path.display()
                    )
                })?;
                report.side_by_side_image = Some(path.display().to_string());
            }

            let gate_metrics = report.unmasked.as_ref().unwrap_or(&report.full_frame);
            let exit = if let Some(limit) = max_diff_pct {
                let passed = gate_metrics.diff_pct <= limit;
                report.pass = Some(passed);
                if passed {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                }
            } else {
                ExitCode::SUCCESS
            };

            if json {
                let out = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{out}");
            } else {
                println!(
                    "pixel_diff {} vs {} ({}x{}, tol={})",
                    report.reference, report.actual, report.width, report.height, report.tolerance
                );
                println!(
                    "  full_frame: diff={}/{} ({:.4}%) mae={:.3}/255 rmse={:.3} psnr={} max_delta={}",
                    report.full_frame.diff_pixels,
                    report.full_frame.evaluated_pixels,
                    report.full_frame.diff_pct,
                    report.full_frame.mae_255,
                    report.full_frame.rmse_255,
                    format_psnr(report.full_frame.psnr_db),
                    report.full_frame.max_channel_diff
                );
                if let Some(unmasked) = &report.unmasked {
                    println!(
                        "  unmasked  : diff={}/{} ({:.4}%) mae={:.3}/255 rmse={:.3} psnr={} max_delta={} (masked={})",
                        unmasked.diff_pixels,
                        unmasked.evaluated_pixels,
                        unmasked.diff_pct,
                        unmasked.mae_255,
                        unmasked.rmse_255,
                        format_psnr(unmasked.psnr_db),
                        unmasked.max_channel_diff,
                        report.masked_pixels
                    );
                }
                for r in &report.regions {
                    println!(
                        "  region {:22}: diff={:.4}% rmse={:.3} max_delta={}",
                        r.name, r.metrics.diff_pct, r.metrics.rmse_255, r.metrics.max_channel_diff
                    );
                }
                if let Some(path) = &report.diff_image {
                    println!("  diff_image: {path}");
                }
                if let Some(path) = &report.side_by_side_image {
                    println!("  side_by_side: {path}");
                }
                if let Some(passed) = report.pass {
                    println!("  gate      : {}", if passed { "PASS" } else { "FAIL" });
                }
            }

            Ok(exit)
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 3]) -> RgbImage {
        RgbImage::from_pixel(w, h, Rgb(px))
    }

    #[test]
    fn identical_images_report_zero_diff_and_infinite_psnr() {
        let a = solid(20, 10, [5, 10, 28]);
        let b = solid(20, 10, [5, 10, 28]);
        let (rep, _) = compare_images(&a, &b, 0, &[], None, false, false).unwrap();
        assert_eq!(rep.full_frame.evaluated_pixels, 200);
        assert_eq!(rep.full_frame.diff_pixels, 0);
        assert_eq!(rep.full_frame.diff_pct, 0.0);
        assert_eq!(rep.full_frame.max_channel_diff, 0);
        assert!(rep.full_frame.psnr_db.is_none());
    }

    #[test]
    fn masks_preserve_full_frame_metrics_separately() {
        let a = solid(10, 10, [0, 0, 0]);
        let mut b = solid(10, 10, [0, 0, 0]);
        b.put_pixel(1, 1, Rgb([255, 0, 0]));
        b.put_pixel(8, 8, Rgb([10, 0, 0]));

        let mask = Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 4,
        };
        let (rep, diff) = compare_images(&a, &b, 2, &[mask], None, false, true).unwrap();

        assert_eq!(rep.full_frame.diff_pixels, 2);
        assert_eq!(rep.full_frame.max_channel_diff, 255);
        assert_eq!(rep.masked_pixels, 16);

        let unmasked = rep.unmasked.expect("unmasked metrics present when masked");
        assert_eq!(unmasked.evaluated_pixels, 84);
        assert_eq!(unmasked.diff_pixels, 1);
        assert_eq!(unmasked.max_channel_diff, 10);
        assert!(diff.is_some());
    }

    #[test]
    fn rejects_mismatched_dimensions() {
        let a = solid(10, 10, [0, 0, 0]);
        let b = solid(12, 10, [0, 0, 0]);
        let err = compare_images(&a, &b, 0, &[], None, false, false).unwrap_err();
        assert!(err.contains("dimension mismatch"));
    }

    #[test]
    fn tolerance_filters_small_channel_deltas() {
        let a = solid(10, 10, [100, 100, 100]);
        let mut b = solid(10, 10, [102, 100, 99]);
        b.put_pixel(0, 0, Rgb([105, 100, 100]));

        let (rep, _) = compare_images(&a, &b, 2, &[], None, false, false).unwrap();
        assert_eq!(rep.full_frame.diff_pixels, 1);
        assert_eq!(rep.full_frame.max_channel_diff, 5);
    }

    #[test]
    fn side_by_side_composes_three_panels_with_banners_and_gaps() {
        let a = solid(10, 8, [10, 20, 30]);
        let mut b = solid(10, 8, [10, 20, 30]);
        b.put_pixel(3, 4, Rgb([250, 20, 30]));
        let (rep, diff) = compare_images(&a, &b, 2, &[], None, false, true).unwrap();
        let composite = compose_side_by_side(&a, &b, diff.as_ref().unwrap(), rep.crop);
        assert_eq!(composite.dimensions(), (10 * 3 + 8, 8 + 6));
        assert_eq!(*composite.get_pixel(0, 0), Rgb([76, 175, 80]));
        assert_eq!(*composite.get_pixel(14, 0), Rgb([66, 165, 245]));
        assert_eq!(*composite.get_pixel(28, 0), Rgb([239, 83, 80]));
        assert_eq!(*composite.get_pixel(3, 6 + 4), Rgb([10, 20, 30]));
        assert_eq!(*composite.get_pixel(14 + 3, 6 + 4), Rgb([250, 20, 30]));
        assert_ne!(*composite.get_pixel(28 + 3, 6 + 4), Rgb([3, 6, 10]));
    }
}
