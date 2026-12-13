//! Opt-in startup phase timing enabled via `THOUGHTBOX_TRACE_STARTUP=1`.
//!
//! Disabled by default with a single `OnceLock` check so normal launches pay no
//! formatting or I/O overhead.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

struct TraceState {
    start: Instant,
    last_ns: AtomicU64,
}

static TRACE: OnceLock<Option<TraceState>> = OnceLock::new();

fn state() -> Option<&'static TraceState> {
    TRACE.get().and_then(Option::as_ref)
}

/// Initializes startup tracing from `THOUGHTBOX_TRACE_STARTUP` at process entry.
pub(crate) fn init() {
    let enabled =
        std::env::var_os("THOUGHTBOX_TRACE_STARTUP").is_some_and(|v| !v.is_empty() && v != "0");
    TRACE.get_or_init(|| {
        enabled.then(|| TraceState {
            start: Instant::now(),
            last_ns: AtomicU64::new(0),
        })
    });
    mark("main_enter");
}

/// Returns true when startup tracing is active.
pub(crate) fn enabled() -> bool {
    state().is_some()
}

/// Logs elapsed time since process entry and delta since the previous phase mark.
pub(crate) fn mark(phase: &str) {
    let Some(st) = state() else {
        return;
    };
    let total_ns = st.start.elapsed().as_nanos() as u64;
    let prev_ns = st.last_ns.swap(total_ns, Ordering::AcqRel);
    let delta_ns = total_ns.saturating_sub(prev_ns);
    eprintln!(
        "[startup] {phase:<28} {:>7.2}ms  (+{:>6.2}ms)",
        total_ns as f64 / 1_000_000.0,
        delta_ns as f64 / 1_000_000.0,
    );
}

/// Logs `phase` only on the first invocation for `flag`, returning whether it fired.
pub(crate) fn mark_once(flag: &AtomicBool, phase: &str) -> bool {
    if state().is_none() {
        return false;
    }
    if flag.swap(true, Ordering::AcqRel) {
        return false;
    }
    mark(phase);
    true
}
