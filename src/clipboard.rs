//! Rich clipboard bridge: GPUI clipboard + macOS `NSPasteboard` (`public.html` / `public.rtf`).
//!
//! - On **write** (`Copy` / `Cut`), populates GPUI's `ClipboardString` with both clean plain /
//!   Markdown text and semantic HTML (`with_html`), which GPUI's macOS pasteboard writes to both
//!   `public.utf8-plain-text` and `public.html`.
//! - On **read** (`Paste`), reads GPUI's clipboard item first (keeping headless/hermetic tests
//!   100% isolated from the host OS pasteboard). In live macOS windows only, falls back to reading
//!   `public.html`, `Apple HTML pasteboard type`, or `public.rtf` (converted to HTML via AppKit's
//!   `NSAttributedString`) from `NSPasteboard.generalPasteboard`.

use editor::{ClipboardPayload, CopiedSelection};
use gpui::{App, ClipboardEntry, ClipboardItem, ClipboardString};

/// Writes both plain/Markdown text and semantic HTML onto GPUI's clipboard.
pub(crate) fn write_rich_clipboard(copied: &CopiedSelection, cx: &mut App) {
    let entry = ClipboardEntry::String(
        ClipboardString::new(copied.plain.clone()).with_html(copied.html.clone()),
    );
    cx.write_to_clipboard(ClipboardItem::from(entry));
}

/// Reads plain text and (when available) HTML from the clipboard.
///
/// When `live` is `false` (hermetic tests), NEVER touches the host OS pasteboard; reads only
/// GPUI's in-memory test clipboard.
pub(crate) fn read_rich_clipboard(live: bool, cx: &App) -> ClipboardPayload {
    let item = cx.read_from_clipboard();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // only macOS falls back
    let mut plain = item.as_ref().and_then(ClipboardItem::text);
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // only macOS falls back
    let mut html = item.as_ref().and_then(extract_gpui_html);

    #[cfg(target_os = "macos")]
    if live && html.is_none() {
        html = macos::read_pasteboard_html_or_rtf();
        if plain.is_none() {
            plain = macos::read_pasteboard_plain();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _unused = live;

    ClipboardPayload { plain, html }
}

/// Reads only the plain-text flavor of the clipboard (for "Paste as Plain Text").
pub(crate) fn read_plain_clipboard(live: bool, cx: &App) -> Option<String> {
    let plain = cx.read_from_clipboard().and_then(|c| c.text());
    #[cfg(target_os = "macos")]
    if live && plain.is_none() {
        return macos::read_pasteboard_plain();
    }
    #[cfg(not(target_os = "macos"))]
    let _unused = live;
    plain
}

fn extract_gpui_html(item: &ClipboardItem) -> Option<String> {
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::String(s) => s
            .html
            .as_deref()
            .filter(|h| !h.trim().is_empty())
            .map(str::to_owned),
        ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_) => None,
    })
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, c_char, c_void};

    use crate::macos_main_thread::MainThreadProof;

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
        static NSDocumentTypeDocumentAttribute: *mut c_void;
        static NSHTMLTextDocumentType: *mut c_void;
    }

    const NS_UTF8_STRING_ENCODING: usize = 4;

    unsafe fn msg0(obj: *mut c_void, sel: *const c_void) -> *mut c_void {
        // SAFETY: Caller ensures `obj` is a valid ObjC object/class and `sel` takes 0 args returning id.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, sel)
        }
    }

    unsafe fn msg0_usize(obj: *mut c_void, sel: *const c_void) -> usize {
        // SAFETY: Caller ensures `obj` responds to `sel` returning NSUInteger.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void) -> usize =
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
        // SAFETY: Caller ensures `obj` responds to `sel` taking 1 id arg and returning id.
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> *mut c_void =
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
        // SAFETY: Caller ensures `obj` responds to `sel` taking 2 pointer args returning id.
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

    /// Creates an owned `NSString` (caller must `release` it).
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
            let init_sel = sel_registerName(c"initWithBytes:length:encoding:".as_ptr());
            let f: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                *const u8,
                usize,
                usize,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                alloc,
                init_sel,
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
        // SAFETY: `ns` is a non-null `NSString`; `UTF8String` returns a NUL-terminated UTF-8 buffer.
        unsafe {
            let ptr = msg0_cstr(ns, sel_registerName(c"UTF8String".as_ptr()));
            if ptr.is_null() {
                return None;
            }
            Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }
    }

    unsafe fn nsdata_to_vec(data: *mut c_void) -> Option<Vec<u8>> {
        if data.is_null() {
            return None;
        }
        // SAFETY: `data` is a non-null `NSData`.
        unsafe {
            let len = msg0_usize(data, sel_registerName(c"length".as_ptr()));
            if len == 0 {
                return None;
            }
            let ptr = msg0(data, sel_registerName(c"bytes".as_ptr())) as *const u8;
            if ptr.is_null() {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr, len).to_vec())
        }
    }

    fn read_pasteboard_string(_proof: MainThreadProof, utis: &[&str]) -> Option<String> {
        // SAFETY: Caller proved main-dispatch-queue execution via `MainThreadProof`;
        // uses standard AppKit `NSPasteboard.generalPasteboard` inside an autorelease pool.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let result = (|| {
                let pb_cls = objc_getClass(c"NSPasteboard".as_ptr());
                if pb_cls.is_null() {
                    return None;
                }
                let pb = msg0(pb_cls, sel_registerName(c"generalPasteboard".as_ptr()));
                if pb.is_null() {
                    return None;
                }
                let str_sel = sel_registerName(c"stringForType:".as_ptr());
                let release_sel = sel_registerName(c"release".as_ptr());
                for &uti in utis {
                    let ty = alloc_nsstring(uti);
                    if ty.is_null() {
                        continue;
                    }
                    let ns = msg1(pb, str_sel, ty);
                    msg0_void(ty, release_sel);
                    if let Some(s) = nsstring_to_rust(ns).filter(|v| !v.is_empty()) {
                        return Some(s);
                    }
                }
                None
            })();
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    fn read_pasteboard_data(_proof: MainThreadProof, utis: &[&str]) -> Option<Vec<u8>> {
        // SAFETY: Caller proved main-dispatch-queue execution via `MainThreadProof`;
        // uses standard AppKit `NSPasteboard.generalPasteboard` inside an autorelease pool.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let result = (|| {
                let pb_cls = objc_getClass(c"NSPasteboard".as_ptr());
                if pb_cls.is_null() {
                    return None;
                }
                let pb = msg0(pb_cls, sel_registerName(c"generalPasteboard".as_ptr()));
                if pb.is_null() {
                    return None;
                }
                let data_sel = sel_registerName(c"dataForType:".as_ptr());
                let release_sel = sel_registerName(c"release".as_ptr());
                for &uti in utis {
                    let ty = alloc_nsstring(uti);
                    if ty.is_null() {
                        continue;
                    }
                    let data = msg1(pb, data_sel, ty);
                    msg0_void(ty, release_sel);
                    if let Some(bytes) = nsdata_to_vec(data) {
                        return Some(bytes);
                    }
                }
                None
            })();
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    /// Converts raw RTF bytes to an HTML string using AppKit's `NSAttributedString`.
    pub(crate) fn rtf_bytes_to_html(rtf: &[u8]) -> Option<String> {
        if rtf.is_empty() {
            return None;
        }
        // SAFETY: Pure in-memory Foundation/AppKit conversion inside an autorelease pool.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let result = (|| {
                let data_cls = objc_getClass(c"NSData".as_ptr());
                let attr_cls = objc_getClass(c"NSAttributedString".as_ptr());
                let dict_cls = objc_getClass(c"NSDictionary".as_ptr());
                if data_cls.is_null() || attr_cls.is_null() || dict_cls.is_null() {
                    return None;
                }
                let data_with_bytes: unsafe extern "C" fn(
                    *mut c_void,
                    *const c_void,
                    *const u8,
                    usize,
                ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
                let ns_data = data_with_bytes(
                    data_cls,
                    sel_registerName(c"dataWithBytes:length:".as_ptr()),
                    rtf.as_ptr(),
                    rtf.len(),
                );
                if ns_data.is_null() {
                    return None;
                }
                let alloc = msg0(attr_cls, sel_registerName(c"alloc".as_ptr()));
                if alloc.is_null() {
                    return None;
                }
                let attr = msg2(
                    alloc,
                    sel_registerName(c"initWithRTF:documentAttributes:".as_ptr()),
                    ns_data,
                    std::ptr::null_mut(),
                );
                if attr.is_null() {
                    return None;
                }
                let len = msg0_usize(attr, sel_registerName(c"length".as_ptr()));
                let html = if len == 0 {
                    None
                } else {
                    let doc_key = NSDocumentTypeDocumentAttribute;
                    let html_type = NSHTMLTextDocumentType;
                    let opts = if !doc_key.is_null() && !html_type.is_null() {
                        msg2(
                            dict_cls,
                            sel_registerName(c"dictionaryWithObject:forKey:".as_ptr()),
                            html_type,
                            doc_key,
                        )
                    } else {
                        std::ptr::null_mut()
                    };
                    if opts.is_null() {
                        None
                    } else {
                        let data_from_range: unsafe extern "C" fn(
                            *mut c_void,
                            *const c_void,
                            NsRange,
                            *mut c_void,
                            *mut *mut c_void,
                        )
                            -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
                        let mut err: *mut c_void = std::ptr::null_mut();
                        let html_data = data_from_range(
                            attr,
                            sel_registerName(c"dataFromRange:documentAttributes:error:".as_ptr()),
                            NsRange {
                                location: 0,
                                length: len,
                            },
                            opts,
                            &mut err,
                        );
                        nsdata_to_vec(html_data)
                            .and_then(|bytes| String::from_utf8(bytes).ok())
                            .filter(|s| !s.trim().is_empty())
                    }
                };
                msg0_void(attr, sel_registerName(c"release".as_ptr()));
                html
            })();
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    pub(crate) fn read_pasteboard_html_or_rtf() -> Option<String> {
        let Some(proof) = MainThreadProof::current() else {
            eprintln!("thoughtbox: refusing off-main-queue NSPasteboard HTML/RTF read");
            return None;
        };
        if let Some(html) =
            read_pasteboard_string(proof, &["public.html", "Apple HTML pasteboard type"])
                .filter(|h| !h.trim().is_empty())
        {
            return Some(html);
        }
        let rtf = read_pasteboard_data(
            proof,
            &["public.rtf", "NeXT Rich Text Format v1.0 pasteboard type"],
        )?;
        rtf_bytes_to_html(&rtf)
    }

    pub(crate) fn read_pasteboard_plain() -> Option<String> {
        let Some(proof) = MainThreadProof::current() else {
            eprintln!("thoughtbox: refusing off-main-queue NSPasteboard plain-text read");
            return None;
        };
        read_pasteboard_string(proof, &["public.utf8-plain-text", "NSStringPboardType"])
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn converts_rtf_bytes_to_formatted_blocks_without_touching_pasteboard() {
        use super::macos::rtf_bytes_to_html;
        use editor::paste::{ClipboardPayload, parse_clipboard_payload};

        let rtf = br"{\rtf1\ansi {\b Bold} and {\i Italic} and {\ul Under}}";
        let html = rtf_bytes_to_html(rtf).expect("RTF converts to HTML via AppKit");
        let parsed =
            parse_clipboard_payload(&ClipboardPayload::html_only(html)).expect("HTML parses");
        assert!(parsed.rich);
        assert_eq!(parsed.blocks.len(), 1);
        let runs = &parsed.blocks[0].runs;
        assert!(runs.iter().any(|r| r.text == "Bold" && r.bold));
        assert!(runs.iter().any(|r| r.text == "Italic" && r.italic));
        assert!(runs.iter().any(|r| r.text == "Under" && r.underline));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pasteboard_reads_refuse_off_main_and_gcd_default_queue() {
        use std::sync::mpsc;
        use std::time::Duration;

        use super::macos::{read_pasteboard_html_or_rtf, read_pasteboard_plain};
        use crate::macos_main_thread::dispatch_async_default_global_queue;

        let (html, plain) =
            std::thread::spawn(|| (read_pasteboard_html_or_rtf(), read_pasteboard_plain()))
                .join()
                .expect("worker thread must not trap");
        assert!(html.is_none());
        assert!(plain.is_none());

        let (tx, rx) = mpsc::channel();
        dispatch_async_default_global_queue(move || {
            let _ = tx.send((read_pasteboard_html_or_rtf(), read_pasteboard_plain()));
        });
        let (gcd_html, gcd_plain) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("GCD work completes");
        assert!(gcd_html.is_none());
        assert!(gcd_plain.is_none());
    }
}
