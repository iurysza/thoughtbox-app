---
status: accepted
---

# Structural main-dispatch-queue proof for macOS AppKit FFI

All raw Objective-C, AppKit and HIToolbox FFI calls (`NSSpellChecker`, `NSWorkspace` and `NSPasteboard`) are restricted to vetted boundary modules and gated by `MainThreadProof`, a `!Send`, `!Sync` zero-sized token with no unchecked constructor. `MainThreadProof::current()` succeeds only when both `pthread_main_np() != 0` and the active libdispatch queue label matches `_dispatch_main_q`, and off-main callers must hop asynchronously via `dispatch_async_main`.

```mermaid
flowchart LR
    Caller["Off-main caller or GCD queue"] -->|dispatch_async_main| MainQ["libdispatch _dispatch_main_q"]
    MainQ -->|verify pthread + queue label| Proof["MainThreadProof (!Send, !Sync)"]
    Proof --> FFI["Vetted AppKit / HIToolbox FFI"]
```

## Considered options

- Checking `pthread_main_np() != 0` alone or using `MainThreadMarker::new_unchecked` with `dispatch_sync`.
- Requiring a checked `MainThreadProof` token covering both thread and dispatch queue identity, combined with static architecture bans on raw FFI outside vetted modules.

## Consequences

- Prevents macOS HIToolbox `SIGTRAP` crashes caused by `dispatch_assert_queue(dispatch_get_main_queue())`, including the subtle case where `dispatch_sync` onto a non-main serial queue still executes on the main pthread.
- Forbidding `dispatch_sync` in production code eliminates main-queue deadlock hazards.
- Static checks enforce that no unvetted module can link AppKit/HIToolbox or invoke `objc_msgSend`, making thread-safety regressions fail during `./pilot check`.
- Native autocomplete requests run their `NSSpellChecker` entry points asynchronously on the main queue while AppleSpell computes candidates off-process and wakes the Rust `Future` via a `Waker`.
