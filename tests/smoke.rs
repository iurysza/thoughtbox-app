//! Native UI smoke check: `thoughtbox-app --smoke <png>` must open the real GPUI window, render
//! it, write a PNG of what it drew and exit 0. A missing, empty or single-colour image fails.

// GPUI renders offscreen only on macOS; `scripts/smoke-linux.sh` opens a window on Linux.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_thoughtbox-app");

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
        #[expect(
            clippy::disallowed_methods,
            reason = "smoke test polls thoughtbox --smoke child process exit with timeout"
        )]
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

#[test]
fn smoke_ghosted_heading_visibly_fades_tracked_glyphs() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("smoke-ghosted-heading-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("ghosted-heading.md");
    let png = dir.join("ghosted-heading.png");
    let _ = std::fs::remove_file(&png);

    let body = concat!(
        "# Bright Normal Heading\n\n",
        "# Fully Ghosted Heading\n\n",
        "## Keep Ghosted Word\n\n",
        "<!-- thoughtbox {\"version\":1,\"html\":\"<p># Bright Normal Heading</p><p><br></p>",
        "<p># <span data-ghost>Fully Ghosted Heading</span></p><p><br></p>",
        "<p>## Keep <span data-ghost>Ghosted</span> Word</p>\",\"groups\":{}} -->\n",
    );
    std::fs::write(&doc, body).unwrap();

    let status = Command::new(APP)
        .arg(&doc)
        .args(["--edit", "--no-caret", "--size", "960x640", "--smoke"])
        .arg(&png)
        .status()
        .expect("spawn thoughtbox ghosted heading smoke");
    assert!(
        status.success(),
        "ghosted heading smoke exited with {status}"
    );

    let image = image::open(&png)
        .expect("ghosted heading PNG decodes")
        .to_rgba8();
    let (w, h) = image.dimensions();
    let scale: u32 = if w >= 1800 { 2 } else { 1 };
    let bg = image.get_pixel(12 * scale, h / 2).0;
    let px_diff =
        |a: [u8; 4], b: [u8; 4]| -> u8 { (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0) };

    // Find contiguous vertical bands of non-background pixels inside the text column (skip chrome).
    let x0 = 80 * scale;
    let x1 = 500 * scale;
    let mut bands: Vec<(u32, u32, u8)> = Vec::new();
    let mut cur: Option<(u32, u32, u8)> = None;
    for y in (90 * scale)..(h - 90 * scale) {
        let mut row_max = 0u8;
        for x in x0..x1.min(w) {
            row_max = row_max.max(px_diff(image.get_pixel(x, y).0, bg));
        }
        if row_max >= 5 {
            match &mut cur {
                Some((_, end, peak)) => {
                    *end = y;
                    *peak = (*peak).max(row_max);
                }
                None => cur = Some((y, y, row_max)),
            }
        } else if let Some(b) = cur.take()
            && b.1 - b.0 >= 4 * scale
        {
            bands.push(b);
        }
    }
    if let Some(b) = cur
        && b.1 - b.0 >= 4 * scale
    {
        bands.push(b);
    }

    assert!(
        bands.len() >= 3,
        "expected 3 rendered heading bands (bright H1, ghosted H1, partial H2), got {bands:?}"
    );
    let bright_h1_peak = bands[0].2;
    let ghosted_h1_peak = bands[1].2;
    let partial_h2_peak = bands[2].2;

    assert!(
        bright_h1_peak >= 120,
        "expected bright normal heading peak >= 120, got {bright_h1_peak}"
    );
    assert!(
        ghosted_h1_peak >= 8 && ghosted_h1_peak * 3 < bright_h1_peak,
        "expected fully ghosted heading to be visibly faded (~11% opacity), got ghosted={ghosted_h1_peak} vs bright={bright_h1_peak}"
    );
    assert!(
        partial_h2_peak >= 120,
        "expected partially ghosted H2 to still keep bright unghosted words >= 120, got {partial_h2_peak}"
    );
}

#[test]
fn smoke_theme_iris_transition_renders_feathered_radial_bloom_and_settles() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("smoke-theme-iris-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mid_png = dir.join("dark-to-light-mid.png");
    let settled_png = dir.join("settled.png");
    let glass_png = dir.join("translucent-mid.png");
    for p in [&mid_png, &settled_png, &glass_png] {
        let _ = std::fs::remove_file(p);
    }

    let luma = |px: [u8; 4]| -> f32 {
        0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
    };

    // 1. Mid-transition: Thoughtbox Dark -> Thoughtbox Light at t = 0.42 from picker origin (0.5, 0.30).
    let status = Command::new(APP)
        .args([
            "--edit",
            "--no-caret",
            "--size",
            "960x640",
            "--theme",
            "thoughtbox-light",
            "--theme-transition-from",
            "thoughtbox",
            "--theme-transition-preview",
            "0.42",
            "--smoke",
        ])
        .arg(&mid_png)
        .status()
        .expect("spawn theme iris mid smoke");
    assert!(
        status.success(),
        "theme iris mid smoke exited with {status}"
    );

    let mid_img = image::open(&mid_png).expect("mid PNG decodes").to_rgba8();
    let (w, h) = mid_img.dimensions();
    // Sample clear background margins near origin (top-center above prose), mid-band (left margin),
    // and far bottom-left corner (clear of chrome).
    let near_origin = mid_img.get_pixel(w / 2, (h as f32 * 0.14) as u32).0;
    let mid_margin = mid_img
        .get_pixel((w as f32 * 0.08) as u32, (h as f32 * 0.58) as u32)
        .0;
    let far_corner = mid_img
        .get_pixel((w as f32 * 0.02) as u32, (h as f32 * 0.96) as u32)
        .0;

    let l_near = luma(near_origin);
    let l_mid = luma(mid_margin);
    let l_far = luma(far_corner);
    assert!(
        l_near > 200.0,
        "expected bright Thoughtbox Light near iris origin, got {near_origin:?} (luma={l_near:.1})"
    );
    assert!(
        l_far < 70.0,
        "expected dark Thoughtbox near far corner at t=0.42, got {far_corner:?} (luma={l_far:.1})"
    );
    assert!(
        l_mid > l_far + 20.0 && l_mid < l_near - 20.0,
        "expected soft feathered mid-wave between corner and origin: near={l_near:.1} mid={l_mid:.1} far={l_far:.1}"
    );

    // 2. Settled (t = 1.0): crisp Thoughtbox Light everywhere, zero leftover halo or dark tint.
    let status = Command::new(APP)
        .args([
            "--edit",
            "--no-caret",
            "--size",
            "960x640",
            "--theme",
            "thoughtbox-light",
            "--theme-transition-from",
            "thoughtbox",
            "--theme-transition-preview",
            "1.0",
            "--smoke",
        ])
        .arg(&settled_png)
        .status()
        .expect("spawn theme iris settled smoke");
    assert!(
        status.success(),
        "theme iris settled smoke exited with {status}"
    );
    let settled_img = image::open(&settled_png)
        .expect("settled PNG decodes")
        .to_rgba8();
    let s_near = settled_img.get_pixel(w / 2, (h as f32 * 0.14) as u32).0;
    let s_far = settled_img
        .get_pixel((w as f32 * 0.02) as u32, (h as f32 * 0.96) as u32)
        .0;
    let expected_bg = [0xf6u8, 0xf1, 0xea, 0xff];
    for (label, px) in [("origin", s_near), ("far_corner", s_far)] {
        let diff = (0..4)
            .map(|c| px[c].abs_diff(expected_bg[c]))
            .max()
            .unwrap_or(0);
        assert!(
            diff <= 2,
            "expected crisp settled Thoughtbox Light {expected_bg:?} at {label}, got {px:?}"
        );
    }

    // 3. Translucent frosted-glass mid-transition preserves valid premultiplied alpha.
    let status = Command::new(APP)
        .args([
            "--edit",
            "--no-caret",
            "--translucent",
            "--size",
            "960x640",
            "--theme",
            "thoughtbox-light",
            "--theme-transition-from",
            "thoughtbox",
            "--theme-transition-preview",
            "0.42",
            "--smoke",
        ])
        .arg(&glass_png)
        .status()
        .expect("spawn theme iris translucent smoke");
    assert!(
        status.success(),
        "theme iris translucent smoke exited with {status}"
    );
    let glass_img = image::open(&glass_png)
        .expect("translucent mid PNG decodes")
        .to_rgba8();
    let g_near = glass_img.get_pixel(w / 2, (h as f32 * 0.14) as u32).0;
    let g_far = glass_img
        .get_pixel((w as f32 * 0.02) as u32, (h as f32 * 0.96) as u32)
        .0;
    assert!(
        g_near[3] >= 120 && g_near[3] < 250 && g_far[3] >= 120 && g_far[3] < 250,
        "expected translucent alpha in 120..250 across iris wave, got near={g_near:?} far={g_far:?}"
    );
    assert!(
        luma(g_near) > luma(g_far) + 80.0,
        "expected bright translucent light iris near origin vs dark far corner: near={g_near:?} far={g_far:?}"
    );
}

#[test]
fn smoke_rich_markdown_and_html_paste_renders_formatted_prose() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("smoke-rich-paste-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc_path = dir.join("pasted-markdown-and-html.md");
    let png = match std::env::var_os("THOUGHTBOX_RICH_PASTE_PNG") {
        Some(path) => PathBuf::from(path),
        None => dir.join("pasted-markdown-and-html.png"),
    };
    if let Some(parent) = png.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let _ = std::fs::remove_file(&png);

    // Run real Markdown paste + real rich HTML paste through Editor::paste_rich.
    let mut ed = editor::Editor::new(String::new());
    let pasted_md = concat!(
        "# Seamless Rich & Markdown Paste\n\n",
        "Pasted Markdown renders with **bold emphasis**, *italic voice*, `inline code`, ",
        "and a clean [Thoughtbox link](https://example.com/thoughtbox) — zero raw syntax tags.\n\n",
        "- First bulleted idea with **key point**\n",
        "- Second bulleted idea with *gentle cadence*"
    );
    assert!(ed.paste_rich(&editor::ClipboardPayload::plain(pasted_md)));
    ed.enter();
    ed.enter();
    ed.enter();

    let pasted_html = concat!(
        "<html><head><style>body{color:red} span.u{text-decoration:underline}</style></head>",
        "<body><h2>Pasted Rich HTML</h2>",
        "<p>Copied from a browser with <strong>strong</strong>, ",
        "<span style=\"font-style:italic\">italic</span>, ",
        "<span class=\"u\">underlined</span>, and ",
        "<a href=\"https://example.com/rich\">rich HTML links</a>.</p>",
        "<blockquote><p>Blockquotes &amp; entities stay clean and readable.</p></blockquote>",
        "</body></html>"
    );
    assert!(ed.paste_rich(&editor::ClipboardPayload::html_only(pasted_html)));

    // Verify no raw Markdown or HTML tags leaked into the rendered document text.
    let visible = ed.text().to_string();
    assert!(!visible.contains('#'), "raw `#` leaked: {visible}");
    assert!(!visible.contains("**"), "raw `**` leaked: {visible}");
    assert!(!visible.contains("<strong>"), "raw HTML leaked: {visible}");
    assert!(!visible.contains("]("), "raw link syntax leaked: {visible}");

    std::fs::write(&doc_path, ed.encode()).unwrap();

    let status = Command::new(APP)
        .arg(&doc_path)
        .args(["--edit", "--no-caret", "--size", "960x760", "--smoke"])
        .arg(&png)
        .status()
        .expect("spawn thoughtbox rich paste smoke");
    assert!(status.success(), "rich paste smoke exited with {status}");
    assert!(png.exists(), "rich paste PNG missing at {}", png.display());

    let image = image::open(&png)
        .expect("rich paste PNG decodes")
        .to_rgba8();
    let (w, h) = image.dimensions();
    assert!(w >= 900 && h >= 700, "unexpected PNG size {w}x{h}");
}

#[cfg(target_os = "macos")]
#[test]
fn smoke_live_macos_autocomplete_runs_on_main_queue_without_sigtrap() {
    let mut child = Command::new(APP)
        .arg("--smoke-live-autocomplete")
        .spawn()
        .expect("spawn thoughtbox --smoke-live-autocomplete");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("thoughtbox --smoke-live-autocomplete timed out after 30 s");
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "smoke test polls --smoke-live-autocomplete child process exit with timeout"
        )]
        thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "thoughtbox --smoke-live-autocomplete failed with {status} (possible main-queue SIGTRAP)"
    );
}
