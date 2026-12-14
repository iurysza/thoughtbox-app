//! Native macOS autocomplete & inline predictive text engine.
//!
//! Pure core types (`CompletionContext`, `CompletionCandidate`, `InlinePrediction`) and a
//! deterministic `CompletionProvider` seam sit cleanly above the macOS AppKit `NSSpellChecker`
//! bridge (`requestCandidatesForSelectedRange:` with `NSTextCheckingGenerateInlinePredictionsKey`,
//! `completionsForPartialWordRange:`, and `userReplacementsDictionary`).
//!
//! All AppKit calls execute exclusively on a background thread (never the UI thread) so keystroke
//! latency stays sub-millisecond.

use std::ops::Range;
use std::sync::Arc;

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

/// Pluggable prediction backend (macOS `NSSpellChecker` in live app, mock/null in tests).
pub trait CompletionProvider: Send + Sync {
    fn complete(&self, ctx: &CompletionContext) -> Vec<CompletionCandidate>;
}

/// No-op provider used in hermetic headless tests and `--smoke` captures.
#[derive(Default)]
pub struct NullCompletionProvider;

impl CompletionProvider for NullCompletionProvider {
    fn complete(&self, _ctx: &CompletionContext) -> Vec<CompletionCandidate> {
        Vec::new()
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
mod macos {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use super::{
        CompletionCandidate, CompletionContext, CompletionProvider, MAX_AUTO_CANDIDATES,
        MAX_EXPLICIT_CANDIDATES, normalize_candidates,
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NsRange {
        location: usize,
        length: usize,
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        static NSTextCheckingGenerateInlinePredictionsKey: *mut c_void;
    }

    #[link(name = "System")]
    unsafe extern "C" {
        static _NSConcreteStackBlock: c_void;
    }

    const NS_UTF8_STRING_ENCODING: usize = 4;
    /// `NSTextCheckingAllTypes` (`0xFFFFFFFFFFFFFFFF` / all checking types).
    const NS_TEXT_CHECKING_ALL_TYPES: u64 = u64::MAX;
    /// `NSTextCheckingType` bit 13 (`1 << 13 = 8192`): Apple candidate / inline prediction result.
    const NS_TEXT_CHECKING_TYPE_CANDIDATE: u64 = 1 << 13;
    /// `NSTextCheckingTypeReplacement` (`1 << 8 = 256`) and `Correction` (`1 << 9 = 512`).
    const NS_TEXT_CHECKING_TYPE_REPLACEMENT: u64 = 1 << 8;
    const NS_TEXT_CHECKING_TYPE_CORRECTION: u64 = 1 << 9;
    const BLOCK_HAS_COPY_DISPOSE: i32 = 1 << 25;
    const REQUEST_TIMEOUT: Duration = Duration::from_millis(250);

    type WaiterState = (Mutex<Option<Vec<String>>>, Condvar);

    #[repr(C)]
    struct BlockDescriptor {
        reserved: usize,
        size: usize,
        copy_helper: unsafe extern "C" fn(*mut c_void, *const c_void),
        dispose_helper: unsafe extern "C" fn(*mut c_void),
    }

    #[repr(C)]
    struct CandidateBlock {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: unsafe extern "C" fn(*mut CandidateBlock, isize, *mut c_void),
        descriptor: *const BlockDescriptor,
        state: *const WaiterState,
    }

    unsafe extern "C" fn copy_candidate_block(dst: *mut c_void, src: *const c_void) {
        // SAFETY: Called by ObjC runtime `_Block_copy` with valid `CandidateBlock` pointers.
        unsafe {
            let src_blk = &*(src as *const CandidateBlock);
            let dst_blk = &mut *(dst as *mut CandidateBlock);
            if !src_blk.state.is_null() {
                Arc::increment_strong_count(src_blk.state);
            }
            dst_blk.state = src_blk.state;
        }
    }

    unsafe extern "C" fn dispose_candidate_block(blk: *mut c_void) {
        // SAFETY: Called by ObjC runtime `_Block_release` once per copied block.
        unsafe {
            let blk = &*(blk as *const CandidateBlock);
            if !blk.state.is_null() {
                drop(Arc::from_raw(blk.state));
            }
        }
    }

    unsafe extern "C" fn invoke_candidate_block(
        blk: *mut CandidateBlock,
        _seq: isize,
        candidates_arr: *mut c_void,
    ) {
        // SAFETY: Invoked by AppKit's `requestCandidatesForSelectedRange:...completionHandler:`
        // with an `NSArray<NSTextCheckingResult *> *`.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let mut results = Vec::new();
            if !candidates_arr.is_null() {
                let count = msg0_usize(candidates_arr, sel_registerName(c"count".as_ptr()));
                let obj_at = sel_registerName(c"objectAtIndex:".as_ptr());
                let type_sel = sel_registerName(c"resultType".as_ptr());
                let rep_sel = sel_registerName(c"replacementString".as_ptr());
                let limit = count.min(16);
                for i in 0..limit {
                    let item = msg1_usize(candidates_arr, obj_at, i);
                    if item.is_null() {
                        continue;
                    }
                    let rtype = msg0_u64(item, type_sel);
                    let allowed = rtype
                        & (NS_TEXT_CHECKING_TYPE_CANDIDATE
                            | NS_TEXT_CHECKING_TYPE_REPLACEMENT
                            | NS_TEXT_CHECKING_TYPE_CORRECTION);
                    if allowed == 0 {
                        continue;
                    }
                    let ns_str = msg0(item, rep_sel);
                    if let Some(s) = nsstring_to_rust(ns_str) {
                        results.push(s);
                    }
                }
            }
            if !blk.is_null() && !(*blk).state.is_null() {
                let waiter = &*(*blk).state;
                match waiter.0.lock() {
                    Ok(mut guard) => {
                        *guard = Some(results);
                        waiter.1.notify_all();
                    }
                    Err(err) => eprintln!("thoughtbox: autocomplete waiter lock poisoned: {err}"),
                }
            }
            objc_autoreleasePoolPop(pool);
        }
    }

    static CANDIDATE_BLOCK_DESCRIPTOR: BlockDescriptor = BlockDescriptor {
        reserved: 0,
        size: std::mem::size_of::<CandidateBlock>(),
        copy_helper: copy_candidate_block,
        dispose_helper: dispose_candidate_block,
    };

    unsafe fn msg0(obj: *mut c_void, sel: *const c_void) -> *mut c_void {
        // SAFETY: Caller ensures `obj` is a valid ObjC object/class and `sel` returns `id`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_usize(obj: *mut c_void, sel: *const c_void) -> usize {
        // SAFETY: Caller ensures `obj` responds to `sel` returning `NSUInteger`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_isize(obj: *mut c_void, sel: *const c_void) -> isize {
        // SAFETY: Caller ensures `obj` responds to `sel` returning `NSInteger`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> isize =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_u64(obj: *mut c_void, sel: *const c_void) -> u64 {
        // SAFETY: Caller ensures `obj` responds to `sel` returning `uint64_t`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> u64 =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_cstr(obj: *mut c_void, sel: *const c_void) -> *const c_char {
        // SAFETY: Caller ensures `obj` responds to `sel` returning `const char *`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> *const c_char =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_void(obj: *mut c_void, sel: *const c_void) {
        // SAFETY: Caller ensures `obj` responds to `sel` returning void.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel);
        }
    }

    unsafe fn msg1(obj: *mut c_void, sel: *const c_void, a: *mut c_void) -> *mut c_void {
        // SAFETY: Caller ensures `obj` responds to `sel` taking 1 `id` arg returning `id`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel, a)
        }
    }

    unsafe fn msg1_usize(obj: *mut c_void, sel: *const c_void, a: usize) -> *mut c_void {
        // SAFETY: Caller ensures `obj` responds to `sel` taking `NSUInteger` returning `id`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel, a)
        }
    }

    unsafe fn msg1_isize_void(obj: *mut c_void, sel: *const c_void, a: isize) {
        // SAFETY: Caller ensures `obj` responds to `sel` taking `NSInteger` returning void.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void, isize) =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel, a);
        }
    }

    unsafe fn msg1_bool(obj: *mut c_void, sel: *const c_void, a: i8) -> *mut c_void {
        // SAFETY: Caller ensures `obj` responds to `sel` taking `BOOL` returning `id`.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void, i8) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel, a)
        }
    }

    unsafe fn msg2(
        obj: *mut c_void,
        sel: *const c_void,
        a: *mut c_void,
        b: *mut c_void,
    ) -> *mut c_void {
        // SAFETY: Caller ensures `obj` responds to `sel` taking 2 `id` args returning `id`.
        unsafe {
            let f: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel, a, b)
        }
    }

    unsafe fn alloc_nsstring(s: &str) -> *mut c_void {
        // SAFETY: Standard Foundation `[[NSString alloc] initWithBytes:length:encoding:]`.
        unsafe {
            let cls = objc_getClass(c"NSString".as_ptr());
            if cls.is_null() {
                return std::ptr::null_mut();
            }
            let alloc = msg0(cls, sel_registerName(c"alloc".as_ptr()));
            if alloc.is_null() {
                return std::ptr::null_mut();
            }
            let f: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                *const u8,
                usize,
                usize,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                alloc,
                sel_registerName(c"initWithBytes:length:encoding:".as_ptr()),
                s.as_ptr(),
                s.len(),
                NS_UTF8_STRING_ENCODING,
            )
        }
    }

    unsafe fn nsstring_to_rust(ns: *mut c_void) -> Option<String> {
        if ns.is_null() {
            return None;
        }
        // SAFETY: `ns` is a non-null `NSString`; `UTF8String` returns a NUL-terminated UTF-8 ptr.
        unsafe {
            let ptr = msg0_cstr(ns, sel_registerName(c"UTF8String".as_ptr()));
            if ptr.is_null() {
                return None;
            }
            Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }
    }

    fn utf8_to_utf16(s: &str, byte_offset: usize) -> usize {
        let clamped = byte_offset.min(s.len());
        s[..clamped].encode_utf16().count()
    }

    /// Queries `NSSpellChecker.sharedSpellChecker` for macOS inline predictions, partial-word
    /// completions, and system text replacements. Serializes tag access behind a mutex.
    pub(crate) struct MacOsCompletionProvider {
        /// Lazily initialized `uniqueSpellDocumentTag` (avoids touching AppKit until first use).
        tag: Mutex<Option<isize>>,
    }

    impl MacOsCompletionProvider {
        pub(crate) fn new() -> Self {
            Self {
                tag: Mutex::new(None),
            }
        }

        fn ensure_tag(&self, guard: &mut Option<isize>) -> Option<isize> {
            if let Some(t) = *guard {
                return Some(t);
            }
            // SAFETY: `[NSSpellChecker uniqueSpellDocumentTag]` returns a fresh NSInteger tag.
            let t = unsafe {
                let cls = objc_getClass(c"NSSpellChecker".as_ptr());
                if cls.is_null() {
                    return None;
                }
                msg0_isize(cls, sel_registerName(c"uniqueSpellDocumentTag".as_ptr()))
            };
            *guard = Some(t);
            Some(t)
        }
    }

    impl Drop for MacOsCompletionProvider {
        fn drop(&mut self) {
            let tag = match self.tag.lock() {
                Ok(mut guard) => guard.take(),
                Err(err) => {
                    eprintln!("thoughtbox: autocomplete tag lock poisoned on drop: {err}");
                    None
                }
            };
            if let Some(tag) = tag {
                // SAFETY: Releases the spell document tag allocated by `uniqueSpellDocumentTag`.
                unsafe {
                    let pool = objc_autoreleasePoolPush();
                    let cls = objc_getClass(c"NSSpellChecker".as_ptr());
                    if !cls.is_null() {
                        let exists: i8 = {
                            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> i8 =
                                std::mem::transmute(objc_msgSend as *const ());
                            f(cls, sel_registerName(c"sharedSpellCheckerExists".as_ptr()))
                        };
                        if exists != 0 {
                            let checker =
                                msg0(cls, sel_registerName(c"sharedSpellChecker".as_ptr()));
                            if !checker.is_null() {
                                msg1_isize_void(
                                    checker,
                                    sel_registerName(c"closeSpellDocumentWithTag:".as_ptr()),
                                    tag,
                                );
                            }
                        }
                    }
                    objc_autoreleasePoolPop(pool);
                }
            }
        }
    }

    impl CompletionProvider for MacOsCompletionProvider {
        fn complete(&self, ctx: &CompletionContext) -> Vec<CompletionCandidate> {
            let Ok(mut tag_guard) = self.tag.lock() else {
                return Vec::new();
            };
            let Some(tag) = self.ensure_tag(&mut tag_guard) else {
                return Vec::new();
            };
            query_spell_checker(ctx, tag)
        }
    }

    fn query_spell_checker(ctx: &CompletionContext, tag: isize) -> Vec<CompletionCandidate> {
        let max = if ctx.explicit {
            MAX_EXPLICIT_CANDIDATES
        } else {
            MAX_AUTO_CANDIDATES
        };
        // SAFETY: All AppKit objects are created and released inside a local autorelease pool.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let result = (|| {
                let sc_cls = objc_getClass(c"NSSpellChecker".as_ptr());
                if sc_cls.is_null() {
                    return Vec::new();
                }
                let checker = msg0(sc_cls, sel_registerName(c"sharedSpellChecker".as_ptr()));
                if checker.is_null() {
                    return Vec::new();
                }

                // 1. Check macOS System Text Replacements (`userReplacementsDictionary`).
                let user_rep = if !ctx.prefix.is_empty() {
                    lookup_user_replacement(checker, &ctx.prefix)
                } else {
                    None
                };

                let ns_para = alloc_nsstring(&ctx.paragraph);
                if ns_para.is_null() {
                    return normalize_candidates(&ctx.prefix, &[], user_rep.as_deref(), max);
                }

                // 2. Request macOS 14+ inline prediction candidates via public API.
                let caret_u16 = utf8_to_utf16(&ctx.paragraph, ctx.caret_in_paragraph);
                let mut raw = request_inline_candidates(checker, ns_para, caret_u16, tag);

                // 3. Fallback / enrich with `completionsForPartialWordRange:` when mid-word.
                if !ctx.word_range.is_empty() && (raw.is_empty() || ctx.explicit) {
                    let word_start_u16 = utf8_to_utf16(&ctx.paragraph, ctx.word_range.start);
                    let word_end_u16 = utf8_to_utf16(&ctx.paragraph, ctx.word_range.end);
                    let partial_range = NsRange {
                        location: word_start_u16,
                        length: word_end_u16.saturating_sub(word_start_u16),
                    };
                    let extra = query_partial_completions(checker, ns_para, partial_range, tag);
                    raw.extend(extra);
                }

                msg0_void(ns_para, sel_registerName(c"release".as_ptr()));
                normalize_candidates(&ctx.prefix, &raw, user_rep.as_deref(), max)
            })();
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    unsafe fn lookup_user_replacement(checker: *mut c_void, prefix: &str) -> Option<String> {
        // SAFETY: Calls public `NSSpellChecker.userReplacementsDictionary` + `objectForKey:`.
        unsafe {
            let dict = msg0(
                checker,
                sel_registerName(c"userReplacementsDictionary".as_ptr()),
            );
            if dict.is_null() {
                return None;
            }
            let key = alloc_nsstring(prefix);
            if key.is_null() {
                return None;
            }
            let val = msg1(dict, sel_registerName(c"objectForKey:".as_ptr()), key);
            msg0_void(key, sel_registerName(c"release".as_ptr()));
            nsstring_to_rust(val)
        }
    }

    unsafe fn request_inline_candidates(
        checker: *mut c_void,
        ns_para: *mut c_void,
        caret_u16: usize,
        tag: isize,
    ) -> Vec<String> {
        // SAFETY: Calls public `requestCandidatesForSelectedRange:inString:types:options:inSpellDocumentWithTag:completionHandler:`
        // with a valid C-ABI stack block backed by an `Arc` with copy/dispose refcounting.
        unsafe {
            let dict_cls = objc_getClass(c"NSDictionary".as_ptr());
            let num_cls = objc_getClass(c"NSNumber".as_ptr());
            let opts = if !dict_cls.is_null()
                && !num_cls.is_null()
                && !NSTextCheckingGenerateInlinePredictionsKey.is_null()
            {
                let yes = msg1_bool(num_cls, sel_registerName(c"numberWithBool:".as_ptr()), 1);
                if !yes.is_null() {
                    msg2(
                        dict_cls,
                        sel_registerName(c"dictionaryWithObject:forKey:".as_ptr()),
                        yes,
                        NSTextCheckingGenerateInlinePredictionsKey,
                    )
                } else {
                    std::ptr::null_mut()
                }
            } else {
                std::ptr::null_mut()
            };

            let waiter: Arc<WaiterState> = Arc::new((Mutex::new(None), Condvar::new()));
            let state_ptr = Arc::into_raw(Arc::clone(&waiter));
            let mut block = CandidateBlock {
                isa: std::ptr::addr_of!(_NSConcreteStackBlock),
                flags: BLOCK_HAS_COPY_DISPOSE,
                reserved: 0,
                invoke: invoke_candidate_block,
                descriptor: std::ptr::addr_of!(CANDIDATE_BLOCK_DESCRIPTOR),
                state: state_ptr,
            };

            let sel = sel_registerName(
                c"requestCandidatesForSelectedRange:inString:types:options:inSpellDocumentWithTag:completionHandler:"
                    .as_ptr(),
            );
            let f: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                NsRange,
                *mut c_void,
                u64,
                *mut c_void,
                isize,
                *mut CandidateBlock,
            ) -> isize = std::mem::transmute(objc_msgSend as *const ());

            let _seq = f(
                checker,
                sel,
                NsRange {
                    location: caret_u16,
                    length: 0,
                },
                ns_para,
                NS_TEXT_CHECKING_ALL_TYPES,
                opts,
                tag,
                &mut block,
            );

            // Release the stack block's own `Arc` reference now that AppKit has copied it if async.
            drop(Arc::from_raw(state_ptr));

            let Ok(guard) = waiter.0.lock() else {
                return Vec::new();
            };
            let wait_res = waiter
                .1
                .wait_timeout_while(guard, REQUEST_TIMEOUT, |slot| slot.is_none());
            match wait_res {
                Ok((mut g, _)) => g.take().unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        }
    }

    unsafe fn query_partial_completions(
        checker: *mut c_void,
        ns_para: *mut c_void,
        range: NsRange,
        tag: isize,
    ) -> Vec<String> {
        // SAFETY: Calls public `completionsForPartialWordRange:inString:language:inSpellDocumentWithTag:`.
        unsafe {
            let sel = sel_registerName(
                c"completionsForPartialWordRange:inString:language:inSpellDocumentWithTag:"
                    .as_ptr(),
            );
            let f: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                NsRange,
                *mut c_void,
                *mut c_void,
                isize,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            let arr = f(checker, sel, range, ns_para, std::ptr::null_mut(), tag);
            if arr.is_null() {
                return Vec::new();
            }
            let count = msg0_usize(arr, sel_registerName(c"count".as_ptr()));
            let obj_at = sel_registerName(c"objectAtIndex:".as_ptr());
            let mut out = Vec::with_capacity(count.min(12));
            for i in 0..count.min(12) {
                if let Some(s) = nsstring_to_rust(msg1_usize(arr, obj_at, i)) {
                    out.push(s);
                }
            }
            out
        }
    }
}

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

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_spell_checker_returns_real_inline_predictions() {
        let provider = macos::MacOsCompletionProvider::new();

        // 1. Mid-word completion
        let doc = "We should schedule a meeti";
        let ctx = extract_context(doc, 0..doc.len(), doc.len(), 1, false, false).unwrap();
        let cands = provider.complete(&ctx);
        assert!(
            cands.iter().any(|c| c.suffix == "ng" && c.replace_len == 0),
            "expected 'meeti' -> suffix 'ng', got {cands:?}"
        );

        // 2. Next-word inline prediction after space
        let doc2 = "Thank you so ";
        let ctx2 = extract_context(doc2, 0..doc2.len(), doc2.len(), 2, false, false).unwrap();
        let cands2 = provider.complete(&ctx2);
        assert!(
            !cands2.is_empty(),
            "expected macOS next-word prediction after 'Thank you so ', got empty"
        );
    }
}
