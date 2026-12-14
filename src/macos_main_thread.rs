//! Structural macOS main-dispatch-queue proof and vetted AppKit FFI boundary.
//!
//! On macOS (especially macOS 26 HIToolbox / `islGetInputSourceListWithAdditions`), AppKit and
//! HIToolbox APIs strictly assert `dispatch_assert_queue(dispatch_get_main_queue())` (`SIGTRAP`
//! when violated). Checking `pthread_main_np() != 0` alone is insufficient: a `dispatch_sync`
//! onto a non-main queue invoked from the main thread still runs on the main pthread while its
//! active dispatch queue is NOT `_dispatch_main_q`.
//!
//! [`MainThreadProof`] is a `!Send`, `!Sync` zero-sized token that can ONLY be constructed after
//! proving BOTH `pthread_main_np() != 0` AND that the current libdispatch queue label matches
//! `_dispatch_main_q` (`"com.apple.main-thread"`). It intentionally provides no `new_unchecked()`.

use std::marker::PhantomData;

/// Zero-sized runtime proof that the caller is executing on the macOS main thread AND main
/// dispatch queue (`_dispatch_main_q`).
///
/// `!Send` and `!Sync` so a proof cannot be moved or shared across threads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MainThreadProof {
    _not_send_or_sync: PhantomData<*const ()>,
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CStr, c_char, c_int, c_void};

    use super::MainThreadProof;

    #[link(name = "System")]
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: unsafe extern "C" fn(*mut c_void),
        );
        fn dispatch_queue_get_label(queue: *const c_void) -> *const c_char;
        fn pthread_main_np() -> c_int;
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    /// Returns `true` iff the caller is on BOTH the main pthread and libdispatch's main queue.
    pub(super) fn is_on_main_queue() -> bool {
        // SAFETY: `pthread_main_np` and `dispatch_queue_get_label` are thread-safe libSystem calls;
        // `NULL` (`DISPATCH_CURRENT_QUEUE_LABEL`) queries the active queue's static C-string label.
        unsafe {
            if pthread_main_np() == 0 {
                return false;
            }
            let cur_ptr = dispatch_queue_get_label(std::ptr::null());
            let main_ptr = dispatch_queue_get_label(std::ptr::addr_of!(_dispatch_main_q));
            if cur_ptr.is_null() || main_ptr.is_null() {
                return false;
            }
            if cur_ptr == main_ptr {
                return true;
            }
            CStr::from_ptr(cur_ptr) == CStr::from_ptr(main_ptr)
        }
    }

    struct MainQueueBox<F>(F);

    unsafe extern "C" fn run_on_main_queue<F>(raw: *mut c_void)
    where
        F: FnOnce(MainThreadProof) + Send + 'static,
    {
        // SAFETY: `raw` was produced by `Box::into_raw(Box::new(MainQueueBox(work)))`.
        let boxed = unsafe { Box::from_raw(raw as *mut MainQueueBox<F>) };
        let Some(proof) = MainThreadProof::current() else {
            eprintln!("thoughtbox: dispatch_async_main trampoline did not observe main queue");
            return;
        };
        (boxed.0)(proof);
    }

    /// Asynchronously schedules `work` on libdispatch's main queue (`_dispatch_main_q`).
    ///
    /// Never blocks the caller and never deadlocks even if invoked from the main thread or from
    /// inside a synchronous dispatch on a secondary queue.
    pub(super) fn dispatch_async_main<F>(work: F)
    where
        F: FnOnce(MainThreadProof) + Send + 'static,
    {
        let raw = Box::into_raw(Box::new(MainQueueBox(work))) as *mut c_void;
        // SAFETY: `_dispatch_main_q` is libdispatch's static main queue; `run_on_main_queue`
        // reclaims `raw` exactly once on the main queue.
        unsafe {
            dispatch_async_f(
                std::ptr::addr_of!(_dispatch_main_q),
                raw,
                run_on_main_queue::<F>,
            );
        }
    }

    /// Reads AppKit's `NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion`
    /// strictly on the main dispatch queue with a local autorelease pool and sound `i8` ABI.
    pub(super) fn accessibility_reduce_motion() -> bool {
        let Some(_proof) = MainThreadProof::current() else {
            eprintln!("thoughtbox: refusing off-main-queue NSWorkspace reduce-motion query");
            return false;
        };
        // SAFETY: Running on the main dispatch queue inside a local autorelease pool.
        // `BOOL` on macOS is `signed char` (`i8`); reading `i8 != 0` avoids Rust `bool` ABI UB.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let result = (|| {
                let class = objc_getClass(c"NSWorkspace".as_ptr());
                if class.is_null() {
                    return false;
                }
                let send_object: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                    std::mem::transmute(objc_msgSend as *const ());
                let workspace = send_object(class, sel_registerName(c"sharedWorkspace".as_ptr()));
                if workspace.is_null() {
                    return false;
                }
                let send_bool: unsafe extern "C" fn(*mut c_void, *const c_void) -> i8 =
                    std::mem::transmute(objc_msgSend as *const ());
                send_bool(
                    workspace,
                    sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr()),
                ) != 0
            })();
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    /// Schedules `work` on GCD's global concurrent default-QoS queue (`com.apple.root.default-qos`).
    ///
    /// Used by regression tests and `--smoke-live-autocomplete` to prove that off-main callers on
    /// the exact queue implicated in the HIToolbox crash hop safely to `_dispatch_main_q`.
    pub(super) fn dispatch_async_default_global_queue<F>(work: F)
    where
        F: FnOnce() + Send + 'static,
    {
        const QOS_CLASS_DEFAULT: isize = 0x15;

        #[link(name = "System")]
        unsafe extern "C" {
            fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *const c_void;
        }

        struct GlobalBox<F>(F);

        unsafe extern "C" fn run_on_global<F>(raw: *mut c_void)
        where
            F: FnOnce() + Send + 'static,
        {
            // SAFETY: `raw` was created by `Box::into_raw(Box::new(GlobalBox(work)))`.
            let boxed = unsafe { Box::from_raw(raw as *mut GlobalBox<F>) };
            (boxed.0)();
        }

        let raw = Box::into_raw(Box::new(GlobalBox(work))) as *mut c_void;
        // SAFETY: `dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0)` returns libdispatch's static
        // `com.apple.root.default-qos` queue; `run_on_global` frees `raw` once.
        unsafe {
            let queue = dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0);
            dispatch_async_f(queue, raw, run_on_global::<F>);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::MainThreadProof;

    pub(super) fn is_on_main_queue() -> bool {
        true
    }

    pub(super) fn dispatch_async_main<F>(work: F)
    where
        F: FnOnce(MainThreadProof) + Send + 'static,
    {
        if let Some(proof) = MainThreadProof::current() {
            work(proof);
        }
    }

    pub(super) fn accessibility_reduce_motion() -> bool {
        false
    }

    pub(super) fn dispatch_async_default_global_queue<F>(work: F)
    where
        F: FnOnce() + Send + 'static,
    {
        std::thread::spawn(work);
    }
}

impl MainThreadProof {
    /// Returns `Some(MainThreadProof)` iff currently executing on the macOS main thread AND main
    /// dispatch queue (`_dispatch_main_q`).
    pub(crate) fn current() -> Option<Self> {
        imp::is_on_main_queue().then_some(Self {
            _not_send_or_sync: PhantomData,
        })
    }
}

/// Asynchronously runs `work` on libdispatch's main queue (`_dispatch_main_q`), providing a
/// verified [`MainThreadProof`] on entry.
#[cfg(target_os = "macos")]
pub(crate) fn dispatch_async_main<F>(work: F)
where
    F: FnOnce(MainThreadProof) + Send + 'static,
{
    imp::dispatch_async_main(work);
}

/// Reads macOS `NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion` strictly on
/// the main dispatch queue (returns `false` off-main or on non-macOS).
pub(crate) fn accessibility_reduce_motion() -> bool {
    imp::accessibility_reduce_motion()
}

/// Schedules `work` on macOS GCD's `com.apple.root.default-qos` queue for regression & smoke tests.
pub(crate) fn dispatch_async_default_global_queue<F>(work: F)
where
    F: FnOnce() + Send + 'static,
{
    imp::dispatch_async_default_global_queue(work);
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use std::ffi::{c_char, c_void};
    #[cfg(target_os = "macos")]
    use std::sync::mpsc;
    #[cfg(target_os = "macos")]
    use std::time::Duration;

    #[cfg(target_os = "macos")]
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn proof_is_none_on_std_worker_thread_and_reduce_motion_refuses_cleanly() {
        let (is_main, reduced) = std::thread::spawn(|| {
            (
                MainThreadProof::current().is_some(),
                accessibility_reduce_motion(),
            )
        })
        .join()
        .expect("worker thread must not trap");
        assert!(
            !is_main,
            "std::thread::spawn must not satisfy MainThreadProof"
        );
        assert!(
            !reduced,
            "accessibility_reduce_motion must refuse off-main calls cleanly"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn proof_is_none_on_gcd_default_root_queue() {
        let (tx, rx) = mpsc::channel();
        dispatch_async_default_global_queue(move || {
            let is_main = MainThreadProof::current().is_some();
            let reduced = accessibility_reduce_motion();
            let _ = tx.send((is_main, reduced));
        });
        let (is_main, reduced) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("GCD default global queue work must complete");
        assert!(
            !is_main,
            "com.apple.root.default-qos must NEVER satisfy MainThreadProof"
        );
        assert!(
            !reduced,
            "accessibility_reduce_motion must refuse com.apple.root.default-qos calls"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn proof_is_none_inside_dispatch_sync_on_non_main_serial_queue() {
        #[link(name = "System")]
        unsafe extern "C" {
            fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
            fn dispatch_sync_f(
                queue: *const c_void,
                context: *mut c_void,
                work: unsafe extern "C" fn(*mut c_void),
            );
            fn dispatch_release(object: *mut c_void);
        }

        unsafe extern "C" fn probe(ctx: *mut c_void) {
            // SAFETY: `ctx` points to a stack-allocated `bool` valid for `dispatch_sync_f`.
            unsafe {
                *(ctx as *mut bool) = MainThreadProof::current().is_some();
            }
        }

        let mut observed_main = true;
        // SAFETY: Creates a private serial queue, runs `probe` synchronously, then releases it.
        unsafe {
            let queue = dispatch_queue_create(
                c"dev.iurysouza.thoughtbox.test-serial".as_ptr(),
                std::ptr::null(),
            );
            assert!(!queue.is_null());
            dispatch_sync_f(
                queue,
                (&mut observed_main as *mut bool).cast::<c_void>(),
                probe,
            );
            dispatch_release(queue);
        }
        assert!(
            !observed_main,
            "dispatch_sync on a non-main serial queue must NEVER satisfy MainThreadProof"
        );
    }
}
