//! Native macOS autocomplete & inline predictive text engine.
//!
//! Pure core types (`CompletionContext`, `CompletionCandidate`, `InlinePrediction`) and an
//! asynchronous `CompletionProvider` seam sit cleanly above the macOS AppKit `NSSpellChecker`
//! bridge (`requestCandidatesForSelectedRange:` with `NSTextCheckingGenerateInlinePredictionsKey`,
//! `userReplacementsDictionary`, and explicit-only `completionsForPartialWordRange:`).
//!
//! On macOS, `NSSpellChecker` calls into `HIToolbox` (`islGetInputSourceListWithAdditions`),
//! which strictly asserts `dispatch_assert_queue(main_queue)` (`SIGTRAP` if called off-main).
//! Every `NSSpellChecker` entry point therefore runs on the main thread — and stays non-blocking
//! because `requestCandidatesForSelectedRange:...completionHandler:` returns immediately (< 0.1 ms)
//! while AppleSpell computes candidates off-process and wakes our `Future` via `Waker`.

use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, Waker};

/// Snapshot of the paragraph and word immediately before the caret, ready for off-thread lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionContext {
    /// Text window around the caret on the current hard line (UTF-8, capped for speed).
    pub paragraph: String,
    /// UTF-8 byte offset of the caret within `paragraph`.
    pub caret_in_paragraph: usize,
    /// UTF-8 byte range of the partial word immediately before the caret (empty after space).
    pub word_range: Range<usize>,
    /// The partial word text immediately before the caret (empty after space).
    pub prefix: String,
    /// Caret UTF-8 byte offset in the full document when this request was created.
    pub doc_caret: usize,
    /// Document revision when this request was created (for stale-response rejection).
    pub doc_rev: u64,
    /// `true` when explicitly requested (`Option+Esc` / `F5`), `false` while typing.
    pub explicit: bool,
}

/// One ranked completion candidate returned by a [`CompletionProvider`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionCandidate {
    /// Text to insert at the caret (suffix if `replace_len == 0`, full replacement otherwise).
    pub suffix: String,
    /// Preceding UTF-8 byte length to replace before inserting `suffix` (`0` for pure suffix).
    pub replace_len: usize,
}

impl CompletionCandidate {
    pub fn suffix(text: impl Into<String>) -> Self {
        Self {
            suffix: text.into(),
            replace_len: 0,
        }
    }

    pub fn replacement(replace_len: usize, text: impl Into<String>) -> Self {
        Self {
            suffix: text.into(),
            replace_len,
        }
    }

    /// Ghost string rendered inline right after the caret.
    pub fn display_ghost(&self) -> String {
        if self.replace_len == 0 {
            self.suffix.clone()
        } else {
            format!(" → {}", self.suffix)
        }
    }
}

/// Active inline prediction anchored at a specific document revision and caret byte offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlinePrediction {
    pub doc_rev: u64,
    pub caret: usize,
    pub candidates: Vec<CompletionCandidate>,
    pub selected: usize,
}

impl InlinePrediction {
    pub fn new(doc_rev: u64, caret: usize, candidates: Vec<CompletionCandidate>) -> Option<Self> {
        if candidates.is_empty() {
            return None;
        }
        Some(Self {
            doc_rev,
            caret,
            candidates,
            selected: 0,
        })
    }

    pub fn current(&self) -> Option<&CompletionCandidate> {
        self.candidates.get(self.selected)
    }

    pub fn display_ghost(&self) -> Option<String> {
        self.current().map(CompletionCandidate::display_ghost)
    }

    /// Cycles through available candidates. Returns `true` when selection changed.
    pub fn cycle(&mut self, forward: bool) -> bool {
        let len = self.candidates.len();
        if len <= 1 {
            return false;
        }
        self.selected = if forward {
            (self.selected + 1) % len
        } else {
            (self.selected + len - 1) % len
        };
        true
    }

    /// Smoothly trims the ghost prefix when the user types characters that match the prediction.
    ///
    /// Returns `true` if a non-empty prediction remains; `false` if the prediction was fully
    /// typed or diverged and should be dismissed.
    pub fn advance_typed(&mut self, typed: &str, new_caret: usize, new_rev: u64) -> bool {
        if typed.is_empty() || typed.contains(['\n', '\r']) {
            return false;
        }
        let current_match = self
            .current()
            .filter(|c| c.replace_len == 0)
            .and_then(|c| c.suffix.strip_prefix(typed))
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned);

        let mut next_candidates = Vec::new();
        let mut next_selected = 0usize;
        for cand in &self.candidates {
            if cand.replace_len != 0 {
                continue;
            }
            if let Some(rest) = cand.suffix.strip_prefix(typed)
                && !rest.is_empty()
            {
                if current_match.as_deref() == Some(rest) {
                    next_selected = next_candidates.len();
                }
                next_candidates.push(CompletionCandidate::suffix(rest));
            }
        }
        if next_candidates.is_empty() {
            return false;
        }
        self.candidates = next_candidates;
        self.selected = next_selected;
        self.caret = new_caret;
        self.doc_rev = new_rev;
        true
    }
}

/// Non-blocking future resolving to ranked completion candidates.
pub type CompletionFuture = Pin<Box<dyn Future<Output = Vec<CompletionCandidate>> + Send>>;

/// Pluggable prediction backend (macOS `NSSpellChecker` in live app, mock/null in tests).
pub trait CompletionProvider: Send + Sync {
    /// Initiates a completion lookup without blocking the caller and resolves asynchronously.
    fn complete(&self, ctx: CompletionContext) -> CompletionFuture;
}

/// No-op provider used in hermetic headless tests and `--smoke` captures.
#[derive(Default)]
pub struct NullCompletionProvider;

impl CompletionProvider for NullCompletionProvider {
    fn complete(&self, _ctx: CompletionContext) -> CompletionFuture {
        Box::pin(std::future::ready(Vec::new()))
    }
}

/// Races `fut` against `timer`, polling `fut` first so already-ready futures resolve immediately.
pub async fn with_timeout<F, T, Tm>(fut: F, timer: Tm) -> Option<T>
where
    F: Future<Output = T>,
    Tm: Future<Output = ()>,
{
    let mut fut = std::pin::pin!(fut);
    let mut timer = std::pin::pin!(timer);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(val) = fut.as_mut().poll(cx) {
            return Poll::Ready(Some(val));
        }
        if timer.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

pub use crate::editor_view::autocomplete::run_live_autocomplete_smoke;

/// Returns `(main_queue_ffi_entries, off_main_violations)` observed by the macOS
/// `NSSpellChecker` bridge in this process (always `(0, 0)` on non-macOS).
pub fn ffi_main_queue_stats() -> (usize, usize) {
    #[cfg(target_os = "macos")]
    {
        macos::ffi_main_queue_stats()
    }
    #[cfg(not(target_os = "macos"))]
    {
        (0, 0)
    }
}

struct OneshotSlot<T> {
    value: Option<T>,
    waker: Option<Waker>,
    resolved: bool,
    cancelled: bool,
}

/// Zero-dependency non-blocking oneshot channel used to bridge AppKit completion blocks to `Future`.
struct OneshotState<T> {
    inner: Mutex<OneshotSlot<T>>,
}

impl<T> OneshotState<T> {
    fn new() -> Self {
        Self {
            inner: Mutex::new(OneshotSlot {
                value: None,
                waker: None,
                resolved: false,
                cancelled: false,
            }),
        }
    }

    fn is_resolved(&self) -> bool {
        match self.inner.lock() {
            Ok(slot) => slot.resolved || slot.cancelled,
            Err(_) => true,
        }
    }

    #[cfg(target_os = "macos")]
    fn is_cancelled(&self) -> bool {
        match self.inner.lock() {
            Ok(slot) => slot.cancelled,
            Err(_) => true,
        }
    }

    fn cancel(&self) {
        match self.inner.lock() {
            Ok(mut slot) => {
                slot.cancelled = true;
                slot.waker = None;
            }
            Err(err) => {
                eprintln!("thoughtbox: autocomplete oneshot cancel lock poisoned: {err}");
            }
        }
    }

    fn resolve(&self, val: T) {
        let waker = match self.inner.lock() {
            Ok(mut slot) => {
                if slot.resolved || slot.cancelled {
                    return;
                }
                slot.resolved = true;
                slot.value = Some(val);
                slot.waker.take()
            }
            Err(err) => {
                eprintln!("thoughtbox: autocomplete oneshot lock poisoned: {err}");
                None
            }
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

struct OneshotFuture<T> {
    state: Arc<OneshotState<T>>,
}

impl<T> Drop for OneshotFuture<T> {
    fn drop(&mut self) {
        self.state.cancel();
    }
}

impl<T: Default> Future for OneshotFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        match self.state.inner.lock() {
            Ok(mut slot) => {
                if let Some(val) = slot.value.take() {
                    Poll::Ready(val)
                } else {
                    slot.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
            Err(err) => {
                eprintln!("thoughtbox: autocomplete poll lock poisoned: {err}");
                Poll::Ready(T::default())
            }
        }
    }
}

/// Shared handle to a completion provider.
pub type SharedCompletionProvider = Arc<dyn CompletionProvider>;

/// Returns the default live platform provider (native macOS `NSSpellChecker` on macOS).
pub fn platform_provider() -> SharedCompletionProvider {
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MacOsCompletionProvider::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Arc::new(NullCompletionProvider)
    }
}

pub fn null_provider() -> SharedCompletionProvider {
    Arc::new(NullCompletionProvider)
}

/// Maximum bytes of preceding context sent to `NSSpellChecker` (keeps lookup ~2–5 ms).
const MAX_CONTEXT_BYTES: usize = 512;
const MAX_AUTO_CANDIDATES: usize = 6;
const MAX_EXPLICIT_CANDIDATES: usize = 8;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’')
}

fn is_token_url_or_code(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("www.")
        || token.contains('/')
        || token.contains('@')
        || token.contains('`')
}

/// Extracts a [`CompletionContext`] at `caret` within `block_range`, or `None` when the caret
/// position is ineligible (mid-word, code block, URL, empty line, or too short).
pub fn extract_context(
    doc_text: &str,
    block_range: Range<usize>,
    caret: usize,
    doc_rev: u64,
    is_code_block: bool,
    explicit: bool,
) -> Option<CompletionContext> {
    if is_code_block || caret < block_range.start || caret > block_range.end {
        return None;
    }
    let block = doc_text.get(block_range.clone())?;
    let local = caret - block_range.start;
    if !block.is_char_boundary(local) {
        return None;
    }

    // Never predict in the middle of an existing word (`hel|lo`).
    if let Some(next_ch) = block[local..].chars().next()
        && (next_ch.is_alphanumeric() || next_ch == '_')
    {
        return None;
    }

    // Restrict to the current hard line and cap preceding window to `MAX_CONTEXT_BYTES`.
    let before_all = &block[..local];
    let hard_start = before_all.rfind('\n').map_or(0, |i| i + 1);
    let line_before = &before_all[hard_start..];
    if line_before.is_empty() {
        return None;
    }
    let window_start = if line_before.len() > MAX_CONTEXT_BYTES {
        let raw = line_before.len() - MAX_CONTEXT_BYTES;
        let mut s = line_before.ceil_char_boundary(raw);
        if let Some(sp) = line_before[s..].find(' ') {
            s += sp + 1;
        }
        s
    } else {
        0
    };
    let paragraph = &line_before[window_start..];
    let caret_in_paragraph = paragraph.len();

    // Reject URLs / paths / inline code tokens immediately preceding the caret.
    let last_ws = paragraph.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let raw_token = &paragraph[last_ws..];
    if is_token_url_or_code(raw_token) {
        return None;
    }

    // Find trailing word chars immediately before the caret.
    let mut word_start = caret_in_paragraph;
    for (idx, ch) in paragraph.char_indices().rev() {
        if is_word_char(ch) {
            word_start = idx;
        } else {
            break;
        }
    }
    let prefix = &paragraph[word_start..];
    let prefix_chars = prefix.chars().count();

    if !prefix.is_empty() {
        // Require at least 2 characters while typing automatically; 1 char for explicit trigger.
        let min_chars = if explicit { 1 } else { 2 };
        if prefix_chars < min_chars {
            return None;
        }
        // Skip pure numeric sequences.
        if !prefix.chars().any(char::is_alphabetic) {
            return None;
        }
    } else {
        // After space: allow next-word inline prediction when following a real word mid-sentence.
        if !paragraph.ends_with(' ') {
            return None;
        }
        let before_space = &paragraph[..paragraph.len() - 1];
        let prev_ch = before_space.chars().next_back()?;
        if !prev_ch.is_alphabetic() && prev_ch != ',' {
            return None;
        }
        let words = before_space.split_whitespace().count();
        if !explicit && words < 2 {
            return None;
        }
    }

    Some(CompletionContext {
        paragraph: paragraph.to_owned(),
        caret_in_paragraph,
        word_range: word_start..caret_in_paragraph,
        prefix: prefix.to_owned(),
        doc_caret: caret,
        doc_rev,
        explicit,
    })
}

/// Strips a case-insensitive matching `prefix` from `candidate` and returns the remaining suffix.
fn strip_prefix_case_insensitive<'a>(candidate: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return (!candidate.is_empty()).then_some(candidate);
    }
    let mut cand_chars = candidate.char_indices();
    for p_ch in prefix.chars() {
        let (_, c_ch) = cand_chars.next()?;
        if !p_ch.to_lowercase().eq(c_ch.to_lowercase()) {
            return None;
        }
    }
    let rest_start = cand_chars.next().map_or(candidate.len(), |(idx, _)| idx);
    let rest = &candidate[rest_start..];
    (!rest.is_empty()).then_some(rest)
}

fn is_usable_word_candidate(s: &str) -> bool {
    !s.is_empty() && !s.contains(['\n', '\r', '\t']) && s.chars().any(char::is_alphabetic)
}

/// Normalizes, filters, and deduplicates raw macOS candidates + optional system text replacement.
pub fn normalize_candidates(
    prefix: &str,
    raw_candidates: &[String],
    user_replacement: Option<&str>,
    max: usize,
) -> Vec<CompletionCandidate> {
    let mut out: Vec<CompletionCandidate> = Vec::new();
    let mut seen_lower: Vec<String> = Vec::new();

    let mut push_unique = |cand: CompletionCandidate| {
        if out.len() >= max {
            return;
        }
        let key = cand.suffix.to_lowercase();
        if !seen_lower.contains(&key) {
            seen_lower.push(key);
            out.push(cand);
        }
    };

    // 1. System text replacement takes top priority when an exact shortcut word was typed.
    if let Some(rep) = user_replacement
        && !prefix.is_empty()
    {
        let rep = rep.trim_end_matches(['\r', '\n']);
        if !rep.is_empty() && !rep.eq_ignore_ascii_case(prefix) {
            if let Some(suffix) = strip_prefix_case_insensitive(rep, prefix) {
                push_unique(CompletionCandidate::suffix(suffix));
            } else {
                push_unique(CompletionCandidate::replacement(prefix.len(), rep));
            }
        }
    }

    // 2. macOS inline predictions / completions.
    for raw in raw_candidates {
        let trimmed = raw.trim_end_matches(' ');
        if !is_usable_word_candidate(trimmed) {
            continue;
        }
        if prefix.is_empty() {
            push_unique(CompletionCandidate::suffix(trimmed));
        } else if let Some(suffix) = strip_prefix_case_insensitive(trimmed, prefix) {
            push_unique(CompletionCandidate::suffix(suffix));
        }
    }

    out
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_context_handles_partial_word_and_after_space() {
        let doc = "I want to writ";
        let ctx = extract_context(doc, 0..doc.len(), doc.len(), 1, false, false).unwrap();
        assert_eq!(ctx.prefix, "writ");
        assert_eq!(ctx.word_range, 10..14);

        // Single-char partial word requires explicit trigger.
        let short = "I want to w";
        assert!(extract_context(short, 0..short.len(), short.len(), 1, false, false).is_none());
        let exp = extract_context(short, 0..short.len(), short.len(), 1, false, true).unwrap();
        assert_eq!(exp.prefix, "w");

        // After space mid-sentence enables next-word prediction.
        let after_sp = "Thank you so ";
        let ctx =
            extract_context(after_sp, 0..after_sp.len(), after_sp.len(), 2, false, false).unwrap();
        assert_eq!(ctx.prefix, "");
        assert!(ctx.word_range.is_empty());

        // After sentence-ending punctuation + space stays quiet.
        let sentence_end = "Done. ";
        assert!(
            extract_context(
                sentence_end,
                0..sentence_end.len(),
                sentence_end.len(),
                2,
                false,
                false
            )
            .is_none()
        );
    }

    #[test]
    fn extract_context_rejects_mid_word_code_blocks_and_urls() {
        // Mid-word caret (`hel|lo`) must not predict.
        let doc = "hello";
        assert!(extract_context(doc, 0..5, 3, 1, false, true).is_none());

        // Mid-line caret before space (`meeti| soon`) IS eligible!
        let mid = "schedule a meeti soon";
        let ctx = extract_context(mid, 0..mid.len(), 16, 3, false, false).unwrap();
        assert_eq!(ctx.prefix, "meeti");

        // Code block and URLs are skipped.
        assert!(extract_context("let writ", 0..8, 8, 1, true, true).is_none());
        assert!(extract_context("visit https://exampl", 0..20, 20, 1, false, true).is_none());
    }

    #[test]
    fn normalize_candidates_preserves_case_and_ranks_system_replacements() {
        let raw = vec![
            "meeti ".to_string(),
            "meeting ".to_string(),
            "meetings ".to_string(),
            "Meeting ".to_string(),
        ];
        let cands = normalize_candidates("Meeti", &raw, None, 6);
        assert_eq!(
            cands,
            vec![
                CompletionCandidate::suffix("ng"),
                CompletionCandidate::suffix("ngs"),
            ]
        );

        let rep = normalize_candidates("omw", &[], Some("On my way!"), 6);
        assert_eq!(rep, vec![CompletionCandidate::replacement(3, "On my way!")]);
        assert_eq!(rep[0].display_ghost(), " → On my way!");
    }

    #[test]
    fn inline_prediction_smooth_prefix_trimming_and_cycling() {
        let mut pred = InlinePrediction::new(
            1,
            10,
            vec![
                CompletionCandidate::suffix("ng"),
                CompletionCandidate::suffix("ngs"),
                CompletionCandidate::suffix("nghouse"),
            ],
        )
        .unwrap();
        assert_eq!(pred.display_ghost().as_deref(), Some("ng"));
        assert!(pred.cycle(true));
        assert_eq!(pred.display_ghost().as_deref(), Some("ngs"));

        // Typing 'n' trims prefix smoothly while preserving the selected candidate ("ngs" -> "gs").
        assert!(pred.advance_typed("n", 11, 2));
        assert_eq!(pred.caret, 11);
        assert_eq!(pred.doc_rev, 2);
        assert_eq!(pred.display_ghost().as_deref(), Some("gs"));
        assert_eq!(pred.candidates.len(), 3);

        // Typing 'g' trims again; "ng" became empty and dropped, "gs" -> "s".
        assert!(pred.advance_typed("g", 12, 3));
        assert_eq!(pred.display_ghost().as_deref(), Some("s"));
        assert_eq!(pred.candidates.len(), 2);

        // Typing a non-matching char dismisses cleanly.
        assert!(!pred.advance_typed("x", 13, 4));
    }

    fn poll_once<F: Future>(mut fut: Pin<&mut F>) -> Poll<F::Output> {
        let waker = Waker::noop();
        let mut cx = TaskContext::from_waker(waker);
        fut.as_mut().poll(&mut cx)
    }

    #[test]
    fn oneshot_future_and_with_timeout_resolve_cleanly() {
        // 1. Pre-resolved oneshot returns Ready on first poll.
        let state = Arc::new(OneshotState::<Vec<CompletionCandidate>>::new());
        state.resolve(vec![CompletionCandidate::suffix("ng")]);
        let mut fut = std::pin::pin!(OneshotFuture {
            state: Arc::clone(&state),
        });
        assert_eq!(
            poll_once(fut.as_mut()),
            Poll::Ready(vec![CompletionCandidate::suffix("ng")])
        );

        // 2. Pending oneshot returns Pending, then wakes and resolves when completed.
        let state2 = Arc::new(OneshotState::<Vec<CompletionCandidate>>::new());
        let mut fut2 = std::pin::pin!(OneshotFuture {
            state: Arc::clone(&state2),
        });
        assert_eq!(poll_once(fut2.as_mut()), Poll::Pending);
        state2.resolve(vec![CompletionCandidate::suffix("much")]);
        assert_eq!(
            poll_once(fut2.as_mut()),
            Poll::Ready(vec![CompletionCandidate::suffix("much")])
        );

        // 3. `with_timeout` returns `Some(val)` when ready before timer, and `None` on expiry.
        let mut fast = std::pin::pin!(with_timeout(
            std::future::ready(42usize),
            std::future::pending::<()>()
        ));
        assert_eq!(poll_once(fast.as_mut()), Poll::Ready(Some(42)));

        let mut timed_out = std::pin::pin!(with_timeout(
            std::future::pending::<usize>(),
            std::future::ready(())
        ));
        assert_eq!(poll_once(timed_out.as_mut()), Poll::Ready(None));
    }

    #[test]
    fn dropping_oneshot_future_marks_request_cancelled() {
        let state = Arc::new(OneshotState::<Vec<CompletionCandidate>>::new());
        let fut = OneshotFuture {
            state: Arc::clone(&state),
        };
        assert!(!state.is_resolved());
        drop(fut);
        assert!(state.is_resolved());
        state.resolve(vec![CompletionCandidate::suffix("ignored")]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_spell_checker_refuses_direct_off_main_thread_invocation() {
        use std::sync::mpsc;
        use std::time::Duration;

        use crate::macos_main_thread::{MainThreadProof, dispatch_async_default_global_queue};

        // 1. Running on a spawned worker thread guarantees `MainThreadProof::current().is_none()`.
        let cands = std::thread::spawn(|| {
            assert!(MainThreadProof::current().is_none());
            let doc = "We should schedule a meeti";
            let ctx = extract_context(doc, 0..doc.len(), doc.len(), 1, false, false).unwrap();
            let tag = Mutex::new(macos::TagState::new());
            let state = Arc::new(OneshotState::new());
            macos::start_spell_checker_checked(&tag, ctx, Arc::clone(&state));
            let mut fut = std::pin::pin!(OneshotFuture { state });
            poll_once(fut.as_mut())
        })
        .join()
        .expect("worker thread must not trap");
        assert_eq!(cands, Poll::Ready(Vec::new()));

        // 2. Running on GCD `com.apple.root.default-qos` (exact queue from crash report) must
        // NEVER invoke NSSpellChecker on the background thread, and dropping the returned future
        // cancels cleanly without trapping.
        let (tx, rx) = mpsc::channel();
        dispatch_async_default_global_queue(move || {
            let on_main = MainThreadProof::current().is_some();
            let provider = macos::MacOsCompletionProvider::new();
            let doc = "We should schedule a meeti";
            let ctx = extract_context(doc, 0..doc.len(), doc.len(), 1, false, false).unwrap();
            let fut = provider.complete(ctx);
            drop(fut);
            let _ = tx.send(on_main);
        });
        let on_main = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("GCD default queue work completes without SIGTRAP");
        assert!(!on_main);
        let (_main_calls, violations) = ffi_main_queue_stats();
        assert_eq!(violations, 0, "NSSpellChecker must never execute off-main");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn utf8_to_utf16_handles_emoji_surrogates_and_mid_char_boundaries() {
        // "😀" is 4 UTF-8 bytes and 2 UTF-16 code units (surrogate pair).
        let s = "a😀b";
        assert_eq!(macos::utf8_to_utf16(s, 0), 0);
        assert_eq!(macos::utf8_to_utf16(s, 1), 1);
        // Mid-char byte offsets inside "😀" (2, 3, 4) clamp cleanly to char boundary 1.
        assert_eq!(macos::utf8_to_utf16(s, 2), 1);
        assert_eq!(macos::utf8_to_utf16(s, 3), 1);
        assert_eq!(macos::utf8_to_utf16(s, 4), 1);
        assert_eq!(macos::utf8_to_utf16(s, 5), 3);
        assert_eq!(macos::utf8_to_utf16(s, 6), 4);
        assert_eq!(macos::utf8_to_utf16(s, 999), 4);
    }
}
