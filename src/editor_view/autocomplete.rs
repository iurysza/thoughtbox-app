//! Inline predictive-text lifecycle and ghost-text rendering for [`EditorView`].
//!
//! Keeps completion scheduling, debounce, stale-response cancellation, prefix trimming, atomic
//! acceptance, and end-of-line / mid-line ghost painting out of `view.rs` and `render.rs`.
//! Completion requests are initiated on the foreground (main) executor so macOS AppKit
//! `NSSpellChecker` never violates `HIToolbox`'s main-queue assertion, while AppleSpell computes
//! predictions asynchronously off-process without blocking the UI thread.

use std::time::Duration;

use editor::{Editor, LineKind, VimMode};
use gpui::*;

use super::text::{RichTextElement, StyledRun, TextLayout, TextSpec};
use super::view::{
    CaretLead, ClipboardMode, EditorLabView, EditorView, EditorViewEvent, EditorViewOptions,
};
use crate::autocomplete::{
    CompletionCandidate, InlinePrediction, SharedCompletionProvider, extract_context, with_timeout,
};
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::input_router::PredictionKey;

/// Debounce before launching a macOS `NSSpellChecker` lookup while typing.
const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(75);
/// Safety timeout for an in-flight async completion lookup (generous enough for AppleSpell
/// cold-start / post-sleep XPC wake-up; user keystrokes still cancel immediately).
const REQUEST_TIMEOUT: Duration = Duration::from_millis(1500);
/// Ghost text ink opacity (derived from active theme `palette.text`).
const GHOST_TEXT_ALPHA: f32 = 0.38;

/// Whether the surrounding window shell permits inline predictions right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PredictionPolicy {
    #[default]
    Enabled,
    Suppressed,
}

/// Inline ghost-text segment anchored at a block-local caret byte offset.
#[derive(Clone, Debug)]
pub struct GhostText {
    /// Caret byte offset within the block's text.
    pub caret: usize,
    /// Ghost suffix or replacement hint rendered right after the caret.
    pub text: SharedString,
    /// Muted translucent ink color derived from active theme text color.
    pub color: Hsla,
}

/// Per-editor inline predictive-text state.
pub(super) struct AutocompleteState {
    provider: SharedCompletionProvider,
    active: Option<InlinePrediction>,
    request_gen: u64,
    pending_task: Option<Task<()>>,
    debounce: Duration,
    smoke_ghost: Option<String>,
}

impl AutocompleteState {
    pub(super) fn new(provider: SharedCompletionProvider) -> Self {
        Self {
            provider,
            active: None,
            request_gen: 0,
            pending_task: None,
            debounce: DEFAULT_DEBOUNCE,
            smoke_ghost: None,
        }
    }

    fn cancel(&mut self) {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.pending_task = None;
    }

    fn dismiss(&mut self) -> bool {
        self.cancel();
        self.active.take().is_some()
    }

    fn next_gen(&mut self) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.request_gen
    }
}

impl EditorView {
    /// Whether the editor is currently in a state where inline predictions may be requested/shown.
    pub(super) fn predictions_allowed(&self) -> bool {
        self.opts.prefs.predictive_text
            && self.opts.predictions == PredictionPolicy::Enabled
            && matches!(self.doc.vim_mode(), VimMode::Off | VimMode::Insert)
            && self.doc.selection().is_empty()
            && self.marked.is_none()
            && self.doc.composition_range().is_none()
            && matches!(self.opts.lab, EditorLabView::Closed)
            && self.opts.active_panel_vid.is_none()
    }

    /// `true` when an inline prediction is currently visible at the caret and eligible for accept.
    pub fn has_inline_prediction(&self) -> bool {
        self.active_ghost_text().is_some()
    }

    /// Ghost string currently shown at the caret, if any.
    pub fn active_ghost_text(&self) -> Option<String> {
        if !self.predictions_allowed() {
            return None;
        }
        if self.opts.render_mode.is_smoke_snapshot()
            && let Some(ghost) = &self.autocomplete.smoke_ghost
            && !ghost.is_empty()
        {
            return Some(ghost.clone());
        }
        let pred = self.autocomplete.active.as_ref()?;
        if pred.doc_rev != self.doc.doc_revision() || pred.caret != self.doc.caret() {
            return None;
        }
        pred.display_ghost()
    }

    /// Dismisses any active inline prediction and cancels in-flight lookups.
    pub(super) fn dismiss_prediction(&mut self) -> bool {
        self.autocomplete.dismiss()
    }

    /// Dismisses stale prediction on backspace and schedules a fresh lookup for the shortened word.
    pub(super) fn on_backspace_prediction(&mut self, cx: &mut Context<Self>) {
        self.autocomplete.dismiss();
        self.schedule_prediction(false, cx);
    }

    /// Called right after `set_options_silent` so toggling prefs or opening overlays/Lab
    /// immediately clears stale predictions.
    pub(super) fn sync_prediction_policy(&mut self) {
        if !self.predictions_allowed() {
            self.autocomplete.dismiss();
        }
    }

    /// Called immediately after `replace_selection` inserts `typed` into the document.
    pub(super) fn on_typed_text(
        &mut self,
        typed: &str,
        replaced_range: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.predictions_allowed() {
            self.autocomplete.dismiss();
            return;
        }
        let new_caret = self.doc.caret();
        let new_rev = self.doc.doc_revision();
        if !replaced_range
            && let Some(pred) = &mut self.autocomplete.active
            && pred.advance_typed(typed, new_caret, new_rev)
        {
            // Smooth prefix trim kept the ghost suffix alive with zero flicker.
            self.autocomplete.cancel();
            return;
        }
        self.autocomplete.dismiss();
        if !typed.contains(['\n', '\r']) {
            self.schedule_prediction(false, cx);
        }
    }

    /// Schedules an off-thread completion lookup (debounced while typing, immediate if `explicit`).
    pub(super) fn schedule_prediction(&mut self, explicit: bool, cx: &mut Context<Self>) {
        self.autocomplete.cancel();
        if !self.predictions_allowed() {
            return;
        }
        let caret = self.doc.caret();
        let rev = self.doc.doc_revision();
        let Some((block_idx, _)) = self.block_local(caret) else {
            return;
        };
        let cached = self.ensure_doc_cache();
        let Some(block) = cached.lines.get(block_idx) else {
            return;
        };
        let is_code = matches!(block.kind, LineKind::Code);
        let Some(req) = extract_context(
            self.doc.text(),
            block.range.clone(),
            caret,
            rev,
            is_code,
            explicit,
        ) else {
            return;
        };

        let request_gen = self.autocomplete.next_gen();
        let delay = if explicit {
            Duration::ZERO
        } else {
            self.autocomplete.debounce
        };
        let provider = self.autocomplete.provider.clone();
        self.autocomplete.pending_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            // Initiate completion on the foreground (main) executor: macOS AppKit `NSSpellChecker`
            // asserts the main dispatch queue (`HIToolbox::islGetInputSourceListWithAdditions`) and
            // runs its AppleSpell XPC lookup asynchronously via `completionHandler` without
            // blocking the UI thread.
            let candidates = with_timeout(
                provider.complete(req),
                cx.background_executor().timer(REQUEST_TIMEOUT),
            )
            .await
            .unwrap_or_default();
            if let Some(entity) = this.upgrade() {
                entity.update(cx, |ed, cx| {
                    ed.apply_prediction_result(request_gen, rev, caret, candidates, cx);
                });
            }
        }));
    }

    fn apply_prediction_result(
        &mut self,
        request_gen: u64,
        rev: u64,
        caret: usize,
        candidates: Vec<CompletionCandidate>,
        cx: &mut Context<Self>,
    ) {
        if self.autocomplete.request_gen != request_gen {
            return;
        }
        self.autocomplete.pending_task = None;
        if !self.predictions_allowed()
            || self.doc.doc_revision() != rev
            || self.doc.caret() != caret
        {
            return;
        }
        let next = InlinePrediction::new(rev, caret, candidates);
        if self.autocomplete.active != next {
            self.autocomplete.active = next;
            cx.notify();
        }
    }

    /// Handles `Accept`, `Dismiss`, or `Trigger` decisions routed by `InputRouter::editor`.
    pub(super) fn handle_prediction_key(
        &mut self,
        key: PredictionKey,
        cx: &mut Context<Self>,
    ) -> bool {
        match key {
            PredictionKey::Accept => self.accept_prediction(cx),
            PredictionKey::Dismiss => {
                if self.dismiss_prediction() {
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            PredictionKey::Trigger => {
                if !self.predictions_allowed() {
                    return false;
                }
                if let Some(pred) = &mut self.autocomplete.active
                    && pred.doc_rev == self.doc.doc_revision()
                    && pred.caret == self.doc.caret()
                    && pred.cycle(true)
                {
                    cx.notify();
                    return true;
                }
                self.schedule_prediction(true, cx);
                true
            }
        }
    }

    /// Atomically inserts the active prediction (`⌘Z` cleanly reverts just the completion).
    fn accept_prediction(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.predictions_allowed() {
            self.autocomplete.dismiss();
            return false;
        }
        let Some(pred) = self.autocomplete.active.take() else {
            return false;
        };
        self.autocomplete.cancel();
        if pred.doc_rev != self.doc.doc_revision() || pred.caret != self.doc.caret() {
            return false;
        }
        let Some(cand) = pred.current() else {
            return false;
        };
        if !self.doc.accept_completion(cand.replace_len, &cand.suffix) {
            return false;
        }
        self.caret_lead = CaretLead::PointerOrTyping;
        self.anchor = None;
        self.at_row_end = false;
        self.hover = None;
        self.hovered_link = None;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        cx.emit(EditorViewEvent::Edited);
        cx.notify();
        true
    }

    /// Builds [`GhostText`] for the active block when the caret sits inside `block_start..=block_end`.
    pub(super) fn block_ghost_text(
        &self,
        caret_local: Option<usize>,
        editor_focused: bool,
        palette: &ThemePalette,
    ) -> Option<GhostText> {
        let caret = caret_local?;
        if !editor_focused && !self.opts.render_mode.is_smoke_snapshot() {
            return None;
        }
        let ghost = self.active_ghost_text()?;
        Some(GhostText {
            caret,
            text: ghost.into(),
            color: hsla_hex_alpha(palette.text, GHOST_TEXT_ALPHA),
        })
    }

    /// Seeds a static ghost prediction for deterministic `--smoke` PNG captures.
    pub fn set_smoke_prediction(&mut self, text: String) {
        self.autocomplete.smoke_ghost = (!text.is_empty()).then_some(text);
    }

    /// Injects a deterministic mock [`CompletionProvider`] and debounce delay for headless tests.
    #[cfg(feature = "test-support")]
    pub fn set_completion_provider_for_test(
        &mut self,
        provider: SharedCompletionProvider,
        debounce: Duration,
    ) {
        self.autocomplete.dismiss();
        self.autocomplete.provider = provider;
        self.autocomplete.debounce = debounce;
    }
}

/// Maps a block-local document byte offset to display byte offset across a spliced ghost span.
pub(super) fn doc_to_display_offset(ghost_span: Option<(usize, usize)>, index: usize) -> usize {
    match ghost_span {
        Some((at, len)) if index > at => index + len,
        _ => index,
    }
}

/// Maps a display byte offset back to block-local document byte offset across a spliced ghost span.
pub(super) fn display_to_doc_offset(ghost_span: Option<(usize, usize)>, disp: usize) -> usize {
    match ghost_span {
        Some((at, len)) if disp > at + len => disp - len,
        Some((at, _)) if disp > at => at,
        _ => disp,
    }
}

/// Attaches inline ghost text to `el`:
/// - **End of hard line** (nothing after caret before `\n` or block end): keeps block text & runs
///   100% untouched and paints the ghost suffix as an overlay right after the caret (0 px layout jump).
/// - **Mid-line** (non-newline characters follow the caret): splices the ghost suffix as a muted
///   `StyledRun` and records `ghost_span` so subsequent text flows cleanly right with zero overlap
///   while hit-testing, selection, and underlines stay mapped to true document offsets.
pub(super) fn attach_block_ghost(el: &mut RichTextElement, ghost: GhostText) {
    let caret = ghost.caret.min(el.text.len());
    if !el.text.is_char_boundary(caret) || ghost.text.is_empty() {
        return;
    }
    let at_hard_eol = caret == el.text.len() || el.text.as_bytes()[caret] == b'\n';
    if at_hard_eol {
        el.ghost_overlay = Some(GhostText { caret, ..ghost });
        return;
    }
    let active_font = font_at_offset(&el.runs, &el.spec, caret);
    let mut spliced = String::with_capacity(el.text.len() + ghost.text.len());
    spliced.push_str(&el.text[..caret]);
    spliced.push_str(ghost.text.as_ref());
    spliced.push_str(&el.text[caret..]);

    let ghost_run = StyledRun {
        len: ghost.text.len(),
        font: active_font,
        color: ghost.color,
        underline: None,
        strikethrough: None,
    };
    let mut next_runs = Vec::with_capacity(el.runs.len() + 2);
    let mut pos = 0usize;
    let mut inserted = false;
    for run in &el.runs {
        let end = pos + run.len;
        if !inserted && caret >= pos && caret <= end {
            let before = caret - pos;
            let after = end - caret;
            if before > 0 {
                next_runs.push(StyledRun {
                    len: before,
                    ..run.clone()
                });
            }
            next_runs.push(ghost_run.clone());
            if after > 0 {
                next_runs.push(StyledRun {
                    len: after,
                    ..run.clone()
                });
            }
            inserted = true;
        } else {
            next_runs.push(run.clone());
        }
        pos = end;
    }
    if !inserted {
        next_runs.push(ghost_run);
    }

    el.text = spliced.into();
    el.runs = next_runs;
    el.ghost_span = Some((caret, ghost.text.len()));
}

/// Paints an end-of-line ghost-text overlay at the exact caret baseline and typography without
/// modifying the block's shaped layout (zero layout jump).
#[allow(clippy::too_many_arguments)] // Paint pass needs element geometry, style spec, and GPUI window/app contexts.
pub(super) fn paint_eol_ghost_overlay(
    ghost: &GhostText,
    runs: &[StyledRun],
    spec: &TextSpec,
    bounds: Bounds<Pixels>,
    lh: Pixels,
    layout: &TextLayout,
    caret_row_end: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if ghost.text.is_empty() {
        return;
    }
    let pos = if caret_row_end {
        layout.position_at_row_end(ghost.caret)
    } else {
        layout.position_for(ghost.caret)
    };
    if pos.x >= bounds.right() {
        return;
    }
    let font = font_at_offset(runs, spec, ghost.caret);
    let text_run = TextRun {
        len: ghost.text.len(),
        font,
        color: ghost.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped =
        window
            .text_system()
            .shape_line(ghost.text.clone(), px(spec.size), &[text_run], None);
    let clip = Bounds::from_corners(
        point(pos.x, bounds.top()),
        point(bounds.right(), bounds.bottom()),
    );
    window.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
        if spec.letter_spacing.abs() > 0.001 {
            paint_tracked_ghost(&shaped, pos, lh, spec.letter_spacing, ghost.color, w);
        } else if let Err(err) = shaped.paint(pos, lh, TextAlign::Left, None, w, cx) {
            eprintln!("thoughtbox: failed to paint inline ghost prediction: {err}");
        }
    });
}

fn paint_tracked_ghost(
    line: &ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    letter_spacing: f32,
    color: Hsla,
    window: &mut Window,
) {
    let baseline = origin.y + (line_height - (line.ascent + line.descent)) * 0.5 + line.ascent;
    let mut glyph_idx = 0usize;
    for run in &line.runs {
        for glyph in &run.glyphs {
            let x = origin.x + glyph.position.x + px(glyph_idx as f32 * letter_spacing);
            let y = baseline + glyph.position.y;
            if let Err(err) =
                window.paint_glyph(point(x, y), run.font_id, glyph.id, line.font_size, color)
            {
                eprintln!("thoughtbox: failed to paint tracked ghost glyph: {err}");
            }
            glyph_idx += 1;
        }
    }
}

pub(super) fn font_at_offset(runs: &[StyledRun], spec: &TextSpec, offset: usize) -> Font {
    let mut pos = 0usize;
    let mut matched = None;
    for run in runs {
        let end = pos + run.len;
        if offset >= pos && offset <= end {
            matched = Some(run.font.clone());
            if offset > pos || run.len > 0 {
                break;
            }
        }
        pos = end;
    }
    matched.unwrap_or_else(|| Font {
        family: spec.font_family.clone(),
        weight: spec.weight,
        style: if spec.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..Default::default()
    })
}

/// Runs a live macOS GPUI verification (`thoughtbox --smoke-live-autocomplete [--visible]`)
/// exercising the real `NSApplication` main queue, `EditorView`, `MacOsCompletionProvider`,
/// and `NSSpellChecker` end-to-end without mocks.
pub fn run_live_autocomplete_smoke(visible: bool) {
    gpui_platform::application().run(move |cx| {
        super::load_fonts(cx);
        super::keymap::bind_keys(cx);
        let bounds = Bounds::new(point(px(80.0), px(80.0)), size(px(640.0), px(420.0)));
        let handle = match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                show: visible,
                ..Default::default()
            },
            |_w, cx| {
                cx.new(|cx| {
                    EditorView::new(
                        Editor::new(String::new()),
                        EditorViewOptions {
                            mode: super::view::EditorMode::ReadMode,
                            clipboard: ClipboardMode::Live,
                            ..EditorViewOptions::default()
                        },
                        cx,
                    )
                })
            },
        ) {
            Ok(h) => h,
            Err(err) => {
                eprintln!("smoke-live-autocomplete: failed to open window: {err}");
                std::process::exit(1);
            }
        };
        if visible {
            cx.activate(true);
        }
        if let Err(err) = handle.update(cx, |ed, w, cx| {
            ed.focus(w, cx);
        }) {
            eprintln!("smoke-live-autocomplete: failed to focus editor: {err}");
            std::process::exit(1);
        }

        cx.spawn(async move |cx| {
            // 1. Live typing mid-word through EditorView -> foreground MacOsCompletionProvider -> NSSpellChecker.
            if let Err(err) = handle.update(cx, |ed, w, cx| {
                EntityInputHandler::replace_text_in_range(
                    ed,
                    None,
                    "We should schedule a meeti",
                    w,
                    cx,
                );
            }) {
                eprintln!("smoke-live-autocomplete: failed to type mid-word text: {err}");
                std::process::exit(1);
            }

            let mut mid_ghost = None;
            for _ in 0..80 {
                cx.background_executor().timer(Duration::from_millis(25)).await;
                match handle.update(cx, |ed, _w, _cx| ed.active_ghost_text()) {
                    Ok(Some(g)) => {
                        mid_ghost = Some(g);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        eprintln!("smoke-live-autocomplete: failed to read mid-word ghost: {err}");
                        std::process::exit(1);
                    }
                }
            }
            if mid_ghost.as_deref() != Some("ng") {
                eprintln!(
                    "smoke-live-autocomplete: expected mid-word ghost Some(\"ng\"), got {mid_ghost:?}"
                );
                std::process::exit(1);
            }

            // 2. Live typing next-word after space (Enter then text, matching real typing).
            if let Err(err) = handle.update(cx, |ed, w, cx| {
                EntityInputHandler::replace_text_in_range(ed, None, "\n", w, cx);
                EntityInputHandler::replace_text_in_range(ed, None, "Thank you so ", w, cx);
            }) {
                eprintln!("smoke-live-autocomplete: failed to type next-word text: {err}");
                std::process::exit(1);
            }

            let mut next_ghost = None;
            for _ in 0..80 {
                cx.background_executor().timer(Duration::from_millis(25)).await;
                match handle.update(cx, |ed, _w, _cx| ed.active_ghost_text()) {
                    Ok(Some(g)) => {
                        next_ghost = Some(g);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        eprintln!("smoke-live-autocomplete: failed to read next-word ghost: {err}");
                        std::process::exit(1);
                    }
                }
            }
            if next_ghost.as_deref().is_none_or(str::is_empty) {
                eprintln!(
                    "smoke-live-autocomplete: expected non-empty next-word ghost, got {next_ghost:?}"
                );
                std::process::exit(1);
            }

            // 3. Explicit trigger (`Option+Esc` / `F5`) exercises `completionsForPartialWordRange:`
            // + `requestCandidatesForSelectedRange:` on the main thread.
            if let Err(err) = handle.update(cx, |ed, w, cx| {
                EntityInputHandler::replace_text_in_range(ed, None, "\n", w, cx);
                EntityInputHandler::replace_text_in_range(ed, None, "This is an incredib", w, cx);
                ed.handle_prediction_key(PredictionKey::Trigger, cx);
            }) {
                eprintln!("smoke-live-autocomplete: failed to trigger explicit completion: {err}");
                std::process::exit(1);
            }

            let mut explicit_ghost = None;
            for _ in 0..80 {
                cx.background_executor().timer(Duration::from_millis(25)).await;
                match handle.update(cx, |ed, _w, _cx| ed.active_ghost_text()) {
                    Ok(Some(g)) => {
                        explicit_ghost = Some(g);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        eprintln!("smoke-live-autocomplete: failed to read explicit ghost: {err}");
                        std::process::exit(1);
                    }
                }
            }
            if explicit_ghost.as_deref() != Some("le") {
                eprintln!(
                    "smoke-live-autocomplete: expected explicit ghost Some(\"le\"), got {explicit_ghost:?}"
                );
                std::process::exit(1);
            }

            // 4. Defense-in-depth: invoking platform_provider() from GPUI's background_executor
            // (com.apple.root.default-qos) while the live NSApplication + NSWindow is active
            // must dispatch onto the main queue and return real candidates with ZERO SIGTRAP.
            let provider = crate::autocomplete::platform_provider();
            let doc = "We should schedule a meeti";
            let Some(req) = extract_context(doc, 0..doc.len(), doc.len(), 1, false, false) else {
                eprintln!("smoke-live-autocomplete: failed to extract context");
                std::process::exit(1);
            };
            let bg_provider = std::sync::Arc::clone(&provider);
            let bg_req = req.clone();
            let bg_cands = cx
                .background_executor()
                .spawn(async move { bg_provider.complete(bg_req).await })
                .await;
            if !bg_cands
                .iter()
                .any(|c| c.suffix == "ng" && c.replace_len == 0)
            {
                eprintln!(
                    "smoke-live-autocomplete: expected background-executor hop to return 'ng', got {bg_cands:?}"
                );
                std::process::exit(1);
            }

            // 5. Direct GCD `com.apple.root.default-qos` concurrent & cancellation stress:
            // initiate 6 completion futures directly from libdispatch's global default-QoS queue
            // (the exact queue implicated in the HIToolbox crash), cancel half immediately, and
            // verify the surviving futures resolve cleanly on the live runloop with zero SIGTRAP.
            let mut surviving_futs = Vec::new();
            for idx in 0..6usize {
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                let p = std::sync::Arc::clone(&provider);
                let r = req.clone();
                crate::macos_main_thread::dispatch_async_default_global_queue(move || {
                    let fut = p.complete(r);
                    if idx % 2 == 0 {
                        // Immediate cancellation on the background queue.
                        drop(fut);
                        if tx.send(None).is_err() {
                            eprintln!("smoke-live-autocomplete: cancelled channel closed");
                        }
                    } else if tx.send(Some(fut)).is_err() {
                        eprintln!("smoke-live-autocomplete: active channel closed");
                    }
                });
                let fut_opt = loop {
                    match rx.try_recv() {
                        Ok(val) => break val,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor().timer(Duration::from_millis(5)).await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            eprintln!(
                                "smoke-live-autocomplete: GCD default-qos worker disconnected"
                            );
                            std::process::exit(1);
                        }
                    }
                };
                if let Some(fut) = fut_opt {
                    surviving_futs.push(fut);
                }
            }
            for (idx, fut) in surviving_futs.into_iter().enumerate() {
                let cands = with_timeout(fut, cx.background_executor().timer(Duration::from_secs(2)))
                    .await
                    .unwrap_or_default();
                if !cands
                    .iter()
                    .any(|c| c.suffix == "ng" && c.replace_len == 0)
                {
                    eprintln!(
                        "smoke-live-autocomplete: GCD default-qos hop #{idx} expected 'ng', got {cands:?}"
                    );
                    std::process::exit(1);
                }
            }

            // 6. Rapid character-by-character typing, punctuation, spaces, and cancel/debounce churn.
            let burst = ["\n", "Hello, ", "world! ", "We ", "should ", "schedule ", "a ", "m", "e", "e", "t", "i"];
            for chunk in burst {
                if let Err(err) = handle.update(cx, |ed, w, cx| {
                    EntityInputHandler::replace_text_in_range(ed, None, chunk, w, cx);
                }) {
                    eprintln!("smoke-live-autocomplete: rapid typing failed on {chunk:?}: {err}");
                    std::process::exit(1);
                }
                cx.background_executor().timer(Duration::from_millis(8)).await;
            }
            let mut burst_ghost = None;
            for _ in 0..80 {
                cx.background_executor().timer(Duration::from_millis(25)).await;
                match handle.update(cx, |ed, _w, _cx| ed.active_ghost_text()) {
                    Ok(Some(g)) => {
                        burst_ghost = Some(g);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        eprintln!("smoke-live-autocomplete: failed to read burst ghost: {err}");
                        std::process::exit(1);
                    }
                }
            }
            if burst_ghost.as_deref() != Some("ng") {
                eprintln!(
                    "smoke-live-autocomplete: expected rapid-burst ghost Some(\"ng\"), got {burst_ghost:?}"
                );
                std::process::exit(1);
            }

            // 7. Live Read Mode repeated Backspace via real GPUI keystroke dispatch on NSWindow.
            // Verifies Read Mode keeps `"Editor"` keybindings active and Backspace deletes every
            // character while dismissing stale inline ghost text.
            let bs = Keystroke::parse("backspace").unwrap_or_else(|err| {
                eprintln!("smoke-live-autocomplete: invalid backspace keystroke: {err}");
                std::process::exit(1);
            });
            let win_any: AnyWindowHandle = handle.into();
            for press in 0..3usize {
                let before_len = match handle.read_with(cx, |ed, _| ed.doc().text().len()) {
                    Ok(len) => len,
                    Err(err) => {
                        eprintln!(
                            "smoke-live-autocomplete: backspace #{press} read before failed: {err}"
                        );
                        std::process::exit(1);
                    }
                };
                let handled = match cx.update_window(win_any, |_, w, cx| {
                    w.dispatch_keystroke(bs.clone(), cx)
                }) {
                    Ok(h) => h,
                    Err(err) => {
                        eprintln!(
                            "smoke-live-autocomplete: backspace #{press} dispatch failed: {err}"
                        );
                        std::process::exit(1);
                    }
                };
                match handle.read_with(cx, |ed, _| (ed.doc().text().len(), ed.active_ghost_text()))
                {
                    Ok((after_len, ghost_after)) => {
                        if !handled || after_len + 1 != before_len || ghost_after.is_some() {
                            eprintln!(
                                "smoke-live-autocomplete: backspace #{press} failed (handled={handled}, before={before_len}, after={after_len}, ghost={ghost_after:?})"
                            );
                            std::process::exit(1);
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "smoke-live-autocomplete: backspace #{press} read after failed: {err}"
                        );
                        std::process::exit(1);
                    }
                }
            }

            let (main_ffi_calls, off_main_violations) = crate::autocomplete::ffi_main_queue_stats();
            if main_ffi_calls == 0 || off_main_violations != 0 {
                eprintln!(
                    "smoke-live-autocomplete: invalid FFI stats main={main_ffi_calls} off_main={off_main_violations}"
                );
                std::process::exit(1);
            }

            eprintln!(
                "smoke-live-autocomplete: OK (mid={mid_ghost:?}, next={next_ghost:?}, explicit={explicit_ghost:?}, burst={burst_ghost:?}, bg_hop_count={}, main_ffi_calls={main_ffi_calls}, off_main_violations={off_main_violations})",
                bg_cands.len()
            );
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
