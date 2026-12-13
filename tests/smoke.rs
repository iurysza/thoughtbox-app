//! Native UI smoke check: `thoughtbox --smoke <png>` must open the real GPUI window, render
//! it, write a PNG of what it drew and exit 0. A missing, empty or single-colour image fails.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_thoughtbox");

#[test]
fn smoke_renders_a_real_window_to_png() {
    // `./pilot verify` points this at its evidence directory.
    let png = match std::env::var_os("THOUGHTBOX_SMOKE_PNG") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smoke-{}/smoke.png", std::process::id())),
    };
    std::fs::create_dir_all(png.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&png);

    let mut child = Command::new(APP)
        .arg("--smoke")
        .arg(&png)
        .spawn()
        .expect("spawn thoughtbox");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("thoughtbox --smoke did not exit within 120 s");
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "thoughtbox --smoke exited with {status}");
    assert!(
        png.exists(),
        "thoughtbox --smoke exited 0 but wrote no PNG at {}",
        png.display()
    );

    let image = image::open(&png).expect("smoke PNG decodes").to_rgba8();
    let (width, height) = image.dimensions();
    assert!(
        width >= 200 && height >= 200,
        "smoke PNG is only {width}x{height}"
    );

    let first = *image.get_pixel(0, 0);
    let differing = image.pixels().filter(|p| **p != first).count();
    let share = differing as f64 / f64::from(width * height);
    assert!(
        differing > 0,
        "smoke PNG is a single colour {first:?}: nothing was drawn"
    );
    assert!(
        share > 0.001,
        "smoke PNG is almost blank: {differing} of {} pixels differ",
        width * height
    );

    let mut colours: Vec<[u8; 4]> = image.pixels().map(|p| p.0).collect();
    colours.sort_unstable();
    colours.dedup();
    assert!(
        colours.len() >= 8,
        "smoke PNG has only {} colours; text would add anti-aliased shades",
        colours.len()
    );
}

#[test]
fn smoke_translucent_scroll_fade_preserves_ground_alpha_and_dissolves_edges() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("smoke-translucent-fade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("long.md");
    let png = dir.join("translucent-scrolled.png");
    let _ = std::fs::remove_file(&png);

    let paragraph = "Berlin is freezing and grey, a reminder that the year is almost over. \
        It's wild how much day-to-day engineering has shifted since January. Looking back at \
        the piece I wrote about my agentic coding workflow, I'm floored by how fast everything \
        has moved.\n\n";
    let body = format!("# Heading\n\n{}", paragraph.repeat(12));
    std::fs::write(&doc, body).unwrap();

    let status = Command::new(APP)
        .arg(&doc)
        .args([
            "--edit",
            "--translucent",
            "--scroll",
            "260",
            "--size",
            "960x760",
            "--smoke",
        ])
        .arg(&png)
        .status()
        .expect("spawn thoughtbox translucent smoke");
    assert!(status.success(), "translucent smoke exited with {status}");

    let image = image::open(&png)
        .expect("translucent smoke PNG decodes")
        .to_rgba8();
    let (w, h) = image.dimensions();
    let scale: u32 = if w >= 1800 { 2 } else { 1 };
    let px_diff =
        |a: [u8; 4], b: [u8; 4]| -> u8 { (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0) };

    // Sample empty margin outside text column & chrome.
    let bg_mid = image.get_pixel(12 * scale, h / 2).0;
    let bg_top = image.get_pixel(12 * scale, 20 * scale).0;
    let bg_bot = image.get_pixel(12 * scale, h - 20 * scale).0;
    assert!(
        bg_mid[3] < 250 && bg_mid[3] >= 120,
        "expected translucent background alpha in 120..250, got {bg_mid:?}"
    );
    assert!(
        px_diff(bg_top, bg_mid) <= 1 && px_diff(bg_bot, bg_mid) <= 1,
        "background seam or opaque bar detected: top={bg_top:?} mid={bg_mid:?} bot={bg_bot:?}"
    );

    // Sample text column (offset left of bottom-center LAB/dots buttons).
    let x0 = w / 2 - 200 * scale;
    let x1 = w / 2 - 60 * scale;
    let band_max_diff = |y0: u32, y1: u32| -> u8 {
        let mut best = 0u8;
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                best = best.max(px_diff(image.get_pixel(x, y).0, bg_mid));
            }
        }
        best
    };

    let top_solid = band_max_diff(2 * scale, 50 * scale);
    let top_ramp = band_max_diff(56 * scale, 94 * scale);
    let mid = band_max_diff(150 * scale, h - 150 * scale);
    let bot_ramp = band_max_diff(h - 94 * scale, h - 56 * scale);
    let bot_solid = band_max_diff(h - 50 * scale, h - 2 * scale);

    assert!(
        top_solid <= 2,
        "text leaked into top solid fade band: max_diff={top_solid}"
    );
    assert!(
        bot_solid <= 2,
        "text leaked into bottom solid fade band: max_diff={bot_solid}"
    );
    assert!(mid >= 40, "expected visible middle text: max_diff={mid}");
    assert!(
        top_ramp >= 10 && bot_ramp >= 10,
        "expected visible top & bottom gradient fade: top_ramp={top_ramp} bot_ramp={bot_ramp}"
    );
}
