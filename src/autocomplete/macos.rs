//! Native macOS `NSSpellChecker` AppKit FFI bridge (strictly main-dispatch-queue).

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::{
    CompletionCandidate, CompletionContext, CompletionFuture, CompletionProvider,
    MAX_AUTO_CANDIDATES, MAX_EXPLICIT_CANDIDATES, OneshotFuture, OneshotState,
    normalize_candidates,
};
use crate::macos_main_thread::{MainThreadProof, dispatch_async_main};

static FFI_MAIN_QUEUE_CALLS: AtomicUsize = AtomicUsize::new(0);
static FFI_OFF_MAIN_VIOLATIONS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn ffi_main_queue_stats() -> (usize, usize) {
    (
        FFI_MAIN_QUEUE_CALLS.load(Ordering::Relaxed),
        FFI_OFF_MAIN_VIOLATIONS.load(Ordering::Relaxed),
    )
}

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

struct CandidateBlockContext {
    state: Arc<OneshotState<Vec<CompletionCandidate>>>,
    prefix: String,
    user_replacement: Option<String>,
    extra_partial: Vec<String>,
    max: usize,
}

impl CandidateBlockContext {
    fn finish(&self, mut raw: Vec<String>) {
        if !self.extra_partial.is_empty() {
            raw.extend(self.extra_partial.iter().cloned());
        }
        let cands = normalize_candidates(
            &self.prefix,
            &raw,
            self.user_replacement.as_deref(),
            self.max,
        );
        self.state.resolve(cands);
    }
}

impl Drop for CandidateBlockContext {
    fn drop(&mut self) {
        // If AppKit disposes the block without invoking it (e.g. superseded request), resolve
        // with any user replacement or explicit partial completions so the Future never hangs.
        if !self.state.is_resolved() {
            self.finish(Vec::new());
        }
    }
}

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
    ctx: *const CandidateBlockContext,
}

unsafe extern "C" fn copy_candidate_block(dst: *mut c_void, src: *const c_void) {
    // SAFETY: Called by ObjC runtime `_Block_copy` with valid `CandidateBlock` pointers.
    unsafe {
        let src_blk = &*(src as *const CandidateBlock);
        let dst_blk = &mut *(dst as *mut CandidateBlock);
        if !src_blk.ctx.is_null() {
            Arc::increment_strong_count(src_blk.ctx);
        }
        dst_blk.ctx = src_blk.ctx;
    }
}

unsafe extern "C" fn dispose_candidate_block(blk: *mut c_void) {
    // SAFETY: Called by ObjC runtime `_Block_release` once per copied block.
    unsafe {
        let blk = &*(blk as *const CandidateBlock);
        if !blk.ctx.is_null() {
            drop(Arc::from_raw(blk.ctx));
        }
    }
}

unsafe extern "C" fn invoke_candidate_block(
    blk: *mut CandidateBlock,
    _seq: isize,
    candidates_arr: *mut c_void,
) {
    // SAFETY: Invoked by AppKit's `requestCandidatesForSelectedRange:...completionHandler:`
    // with an `NSArray<NSTextCheckingResult *> *` (may run on an AppleSpell XPC thread).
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
        if !blk.is_null() && !(*blk).ctx.is_null() {
            let ctx = &*(*blk).ctx;
            ctx.finish(results);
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

pub(super) fn utf8_to_utf16(s: &str, byte_offset: usize) -> usize {
    let clamped = s.floor_char_boundary(byte_offset.min(s.len()));
    s[..clamped].encode_utf16().count()
}

pub(super) struct TagState {
    tag: Option<isize>,
    closed: bool,
}

impl TagState {
    pub(super) fn new() -> Self {
        Self {
            tag: None,
            closed: false,
        }
    }
}

/// Queries `NSSpellChecker.sharedSpellChecker` strictly on the macOS main thread/queue.
///
/// Every `NSSpellChecker` entry point (`uniqueSpellDocumentTag`, `userReplacementsDictionary`,
/// `requestCandidatesForSelectedRange:...completionHandler:`, explicit-only
/// `completionsForPartialWordRange:`, and `closeSpellDocumentWithTag:`) is structurally
/// prevented from running off the main thread.
pub(crate) struct MacOsCompletionProvider {
    tag: Arc<Mutex<TagState>>,
}

impl MacOsCompletionProvider {
    pub(crate) fn new() -> Self {
        Self {
            tag: Arc::new(Mutex::new(TagState::new())),
        }
    }
}

fn ensure_tag_on_main(proof: MainThreadProof, tag_arc: &Mutex<TagState>) -> Option<isize> {
    {
        let Ok(guard) = tag_arc.lock() else {
            return None;
        };
        if guard.closed {
            return None;
        }
        if let Some(t) = guard.tag {
            return Some(t);
        }
    }
    // SAFETY: `proof` guarantees main-dispatch-queue execution; `[NSSpellChecker uniqueSpellDocumentTag]` returns a fresh tag.
    let t = unsafe {
        let cls = objc_getClass(c"NSSpellChecker".as_ptr());
        if cls.is_null() {
            return None;
        }
        msg0_isize(cls, sel_registerName(c"uniqueSpellDocumentTag".as_ptr()))
    };
    let mut discard = false;
    let resolved = match tag_arc.lock() {
        Ok(mut guard) => {
            if guard.closed {
                discard = true;
                None
            } else if let Some(existing) = guard.tag {
                discard = true;
                Some(existing)
            } else {
                guard.tag = Some(t);
                Some(t)
            }
        }
        Err(_) => {
            discard = true;
            None
        }
    };
    if discard {
        close_spell_document_tag_on_main(proof, t);
    }
    resolved
}

fn close_spell_document_tag_on_main(_proof: MainThreadProof, tag: isize) {
    // SAFETY: `_proof` guarantees main-dispatch-queue execution to release the spell document tag.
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
                let checker = msg0(cls, sel_registerName(c"sharedSpellChecker".as_ptr()));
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

impl Drop for MacOsCompletionProvider {
    fn drop(&mut self) {
        let tag = match self.tag.lock() {
            Ok(mut guard) => {
                guard.closed = true;
                guard.tag.take()
            }
            Err(err) => {
                eprintln!("thoughtbox: autocomplete tag lock poisoned on drop: {err}");
                None
            }
        };
        if let Some(tag) = tag {
            if let Some(proof) = MainThreadProof::current() {
                close_spell_document_tag_on_main(proof, tag);
            } else {
                dispatch_async_main(move |proof| {
                    close_spell_document_tag_on_main(proof, tag);
                });
            }
        }
    }
}

impl CompletionProvider for MacOsCompletionProvider {
    fn complete(&self, ctx: CompletionContext) -> CompletionFuture {
        let state = Arc::new(OneshotState::new());
        let fut = Box::pin(OneshotFuture {
            state: Arc::clone(&state),
        });
        if let Some(proof) = MainThreadProof::current() {
            start_spell_checker_on_main(proof, &self.tag, ctx, state);
        } else {
            let tag = Arc::clone(&self.tag);
            dispatch_async_main(move |proof| {
                start_spell_checker_on_main(proof, &tag, ctx, state);
            });
        }
        fut
    }
}

#[cfg(test)]
pub(super) fn start_spell_checker_checked(
    tag_arc: &Mutex<TagState>,
    ctx: CompletionContext,
    state: Arc<OneshotState<Vec<CompletionCandidate>>>,
) {
    let Some(proof) = MainThreadProof::current() else {
        eprintln!("thoughtbox: refusing off-main-queue NSSpellChecker call");
        state.resolve(Vec::new());
        return;
    };
    start_spell_checker_on_main(proof, tag_arc, ctx, state);
}

fn start_spell_checker_on_main(
    proof: MainThreadProof,
    tag_arc: &Mutex<TagState>,
    ctx: CompletionContext,
    state: Arc<OneshotState<Vec<CompletionCandidate>>>,
) {
    if state.is_cancelled() {
        return;
    }
    if MainThreadProof::current().is_none() {
        FFI_OFF_MAIN_VIOLATIONS.fetch_add(1, Ordering::Relaxed);
        eprintln!("thoughtbox: refusing off-main-queue NSSpellChecker call");
        state.resolve(Vec::new());
        return;
    }
    FFI_MAIN_QUEUE_CALLS.fetch_add(1, Ordering::Relaxed);
    let Some(tag) = ensure_tag_on_main(proof, tag_arc) else {
        state.resolve(Vec::new());
        return;
    };
    let max = if ctx.explicit {
        MAX_EXPLICIT_CANDIDATES
    } else {
        MAX_AUTO_CANDIDATES
    };
    // SAFETY: Running on the macOS main dispatch queue (`proof`); all AppKit objects live inside a local autorelease pool.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let sc_cls = objc_getClass(c"NSSpellChecker".as_ptr());
        let checker = if sc_cls.is_null() {
            std::ptr::null_mut()
        } else {
            msg0(sc_cls, sel_registerName(c"sharedSpellChecker".as_ptr()))
        };
        if checker.is_null() {
            objc_autoreleasePoolPop(pool);
            state.resolve(Vec::new());
            return;
        }

        // 1. In-memory lookup in macOS System Text Replacements (< 0.01 ms on main thread).
        let user_rep = if !ctx.prefix.is_empty() {
            lookup_user_replacement(checker, &ctx.prefix)
        } else {
            None
        };

        let ns_para = alloc_nsstring(&ctx.paragraph);
        if ns_para.is_null() {
            objc_autoreleasePoolPop(pool);
            state.resolve(normalize_candidates(
                &ctx.prefix,
                &[],
                user_rep.as_deref(),
                max,
            ));
            return;
        }
        let ns_len = msg0_usize(ns_para, sel_registerName(c"length".as_ptr()));

        // 2. Only query synchronous dictionary completions on explicit `Option+Esc` / `F5`
        // (never during automatic typing, where async `requestCandidatesForSelectedRange:`
        // already covers mid-word + next-word predictions with < 0.03 ms main-thread cost).
        let extra_partial = if ctx.explicit && !ctx.word_range.is_empty() {
            let word_start_u16 = utf8_to_utf16(&ctx.paragraph, ctx.word_range.start).min(ns_len);
            let word_end_u16 = utf8_to_utf16(&ctx.paragraph, ctx.word_range.end).min(ns_len);
            let partial_range = NsRange {
                location: word_start_u16,
                length: word_end_u16.saturating_sub(word_start_u16),
            };
            query_partial_completions(checker, ns_para, partial_range, tag)
        } else {
            Vec::new()
        };

        // 3. Kick off non-blocking macOS 14+ inline prediction request on the main queue;
        // AppKit runs AppleSpell off-process and wakes `state` asynchronously.
        let caret_u16 = utf8_to_utf16(&ctx.paragraph, ctx.caret_in_paragraph).min(ns_len);
        let block_ctx = Arc::new(CandidateBlockContext {
            state,
            prefix: ctx.prefix,
            user_replacement: user_rep,
            extra_partial,
            max,
        });
        dispatch_inline_candidates(checker, ns_para, caret_u16, tag, block_ctx);

        msg0_void(ns_para, sel_registerName(c"release".as_ptr()));
        objc_autoreleasePoolPop(pool);
    }
}

unsafe fn lookup_user_replacement(checker: *mut c_void, prefix: &str) -> Option<String> {
    // SAFETY: Calls public `NSSpellChecker.userReplacementsDictionary` + `objectForKey:` on main thread.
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

unsafe fn dispatch_inline_candidates(
    checker: *mut c_void,
    ns_para: *mut c_void,
    caret_u16: usize,
    tag: isize,
    block_ctx: Arc<CandidateBlockContext>,
) {
    // SAFETY: Calls public `requestCandidatesForSelectedRange:inString:types:options:inSpellDocumentWithTag:completionHandler:`
    // on the main thread with a valid C-ABI stack block backed by an `Arc` with copy/dispose refcounting.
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

        let ctx_ptr = Arc::into_raw(block_ctx);
        let mut block = CandidateBlock {
            isa: std::ptr::addr_of!(_NSConcreteStackBlock),
            flags: BLOCK_HAS_COPY_DISPOSE,
            reserved: 0,
            invoke: invoke_candidate_block,
            descriptor: std::ptr::addr_of!(CANDIDATE_BLOCK_DESCRIPTOR),
            ctx: ctx_ptr,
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
        drop(Arc::from_raw(ctx_ptr));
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
            c"completionsForPartialWordRange:inString:language:inSpellDocumentWithTag:".as_ptr(),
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
