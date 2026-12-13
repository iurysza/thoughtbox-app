// Native macOS AX-free window & CGEvent input helper for scripts/side_by_side.sh.
// Zero Accessibility (AXUIElement) and zero ScreenCaptureKit dependencies:
//   - Window bounds: CGWindowListCopyWindowInfo
//   - Focus by PID:  NSRunningApplication(processIdentifier:).activate
//   - Input events:  CoreGraphics CGEvent (click/double/triple/right/shift/drag/scroll/key/type)
//   - Lock guard:    CGSessionCopyCurrentDictionary (CGSSessionScreenIsLocked)
//
// Usage:
//   win_ctl screen-unlocked
//   win_ctl list <pid>
//   win_ctl focus <pid>
//   win_ctl move <x> <y>
//   win_ctl click <x> <y> <count> <left|right> [shift]
//   win_ctl drag <fx> <fy> <tx> <ty> <duration_ms> <steps>
//   win_ctl scroll <x> <y> <up|down> <amount>
//   win_ctl hotkey <comma-separated-keys>   (e.g. cmd,p  ctrl,shift,r  cmd,comma)
//   win_ctl press <key>                     (e.g. escape return up down)
//   win_ctl type <text>

import AppKit
import CoreGraphics
import Foundation

func checkScreenUnlocked() -> Int32 {
    if let d = CGSessionCopyCurrentDictionary() as? [String: Any],
       let locked = d["CGSSessionScreenIsLocked"] as? Int, locked != 0 {
        fputs("error: macOS screen is locked (CGSSessionScreenIsLocked=1); unlock display before live UI capture\n", stderr)
        return 1
    }
    return 0
}

func windowsForPid(_ pid: pid_t) -> [[String: Double]] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    guard let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
        return []
    }
    var out: [[String: Double]] = []
    for info in list {
        guard let ownerPid = info[kCGWindowOwnerPID as String] as? Int, pid_t(ownerPid) == pid else {
            continue
        }
        let layer = (info[kCGWindowLayer as String] as? Int) ?? 0
        if layer != 0 { continue }
        guard let b = info[kCGWindowBounds as String] as? [String: Any],
              let x = b["X"] as? Double,
              let y = b["Y"] as? Double,
              let w = b["Width"] as? Double,
              let h = b["Height"] as? Double else {
            continue
        }
        out.append(["x": x, "y": y, "width": w, "height": h])
    }
    return out
}

func makeEventSource() -> CGEventSource? {
    CGEventSource(stateID: .privateState)
}

func focusPid(_ pid: pid_t) -> Int32 {
    guard let app = NSRunningApplication(processIdentifier: pid) else {
        fputs("error: no NSRunningApplication for pid \(pid)\n", stderr)
        return 1
    }
    _ = app.activate(options: [.activateAllWindows])
    return 0
}

func postMouse(_ type: CGEventType, _ pt: CGPoint, _ button: CGMouseButton, clickState: Int64 = 1, flags: CGEventFlags = []) {
    guard let ev = CGEvent(mouseEventSource: makeEventSource(), mouseType: type, mouseCursorPosition: pt, mouseButton: button) else {
        return
    }
    ev.setIntegerValueField(.mouseEventClickState, value: clickState)
    ev.flags = flags
    ev.post(tap: .cghidEventTap)
}

func moveMouse(x: Double, y: Double) {
    let pt = CGPoint(x: x, y: y)
    postMouse(.mouseMoved, pt, .left, clickState: 0)
}

func clickMouse(x: Double, y: Double, count: Int, right: Bool, shift: Bool) {
    let pt = CGPoint(x: x, y: y)
    let downType: CGEventType = right ? .rightMouseDown : .leftMouseDown
    let upType: CGEventType = right ? .rightMouseUp : .leftMouseUp
    let button: CGMouseButton = right ? .right : .left
    let flags: CGEventFlags = shift ? [.maskShift] : []
    moveMouse(x: x, y: y)
    usleep(12_000)
    for i in 1...max(1, count) {
        postMouse(downType, pt, button, clickState: Int64(i), flags: flags)
        usleep(15_000)
        postMouse(upType, pt, button, clickState: Int64(i), flags: flags)
        usleep(35_000)
    }
}

func dragMouse(fx: Double, fy: Double, tx: Double, ty: Double, durationMs: Int, steps: Int) {
    let n = max(2, steps)
    let start = CGPoint(x: fx, y: fy)
    moveMouse(x: fx, y: fy)
    usleep(15_000)
    postMouse(.leftMouseDown, start, .left, clickState: 1)
    let stepUs = UInt32(max(8, durationMs / n) * 1000)
    for i in 1...n {
        let t = Double(i) / Double(n)
        let pt = CGPoint(x: fx + (tx - fx) * t, y: fy + (ty - fy) * t)
        usleep(stepUs)
        postMouse(.leftMouseDragged, pt, .left, clickState: 1)
    }
    usleep(20_000)
    postMouse(.leftMouseUp, CGPoint(x: tx, y: ty), .left, clickState: 1)
}

func scrollMouse(x: Double, y: Double, down: Bool, amount: Int) {
    moveMouse(x: x, y: y)
    usleep(20_000)
    // Smooth pixel scroll steps (negative y scrolls down on macOS natural/pixel wheel events).
    let sign: Int32 = down ? -1 : 1
    let ticks = max(1, amount * 4)
    let src = makeEventSource()
    for _ in 0..<ticks {
        if let ev = CGEvent(scrollWheelEvent2Source: src, units: .pixel, wheelCount: 1, wheel1: sign * 18, wheel2: 0, wheel3: 0) {
            ev.flags = []
            ev.post(tap: .cghidEventTap)
        }
        usleep(18_000)
    }
}

let keyCodes: [String: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9,
    "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17,
    "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26,
    "-": 27, "8": 28, "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35,
    "return": 36, "enter": 36, "l": 37, "j": 38, "k": 40, ";": 41, "\\": 42,
    "comma": 43, ",": 43, "/": 44, "n": 45, "m": 46, ".": 47,
    "tab": 48, "space": 49, " ": 49, "`": 50, "delete": 51, "backspace": 51, "escape": 53,
    "left": 123, "right": 124, "down": 125, "up": 126,
]

let shiftedKeyCodes: [Character: CGKeyCode] = [
    "!": 18, "@": 19, "#": 20, "$": 21, "%": 23, "^": 22, "&": 26, "*": 28, "(": 25, ")": 29,
    "_": 27, "+": 24, "{": 33, "}": 30, "|": 42, ":": 41, "\"": 39, "<": 43, ">": 47, "?": 44, "~": 50,
]

func postKey(code: CGKeyCode, flags: CGEventFlags) {
    let src = makeEventSource()
    if let down = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true) {
        down.flags = flags
        down.post(tap: .cghidEventTap)
    }
    usleep(18_000)
    if let up = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false) {
        up.flags = flags
        up.post(tap: .cghidEventTap)
    }
    usleep(20_000)
}

func runHotkey(_ spec: String) -> Int32 {
    var flags: CGEventFlags = []
    var keyName: String? = nil
    for raw in spec.split(separator: ",") {
        let tok = raw.trimmingCharacters(in: .whitespaces).lowercased()
        switch tok {
        case "cmd", "command", "meta": flags.insert(.maskCommand)
        case "ctrl", "control": flags.insert(.maskControl)
        case "shift": flags.insert(.maskShift)
        case "alt", "opt", "option": flags.insert(.maskAlternate)
        default: keyName = tok
        }
    }
    guard let k = keyName, let code = keyCodes[k] else {
        fputs("error: unknown key in hotkey '\(spec)'\n", stderr)
        return 2
    }
    postKey(code: code, flags: flags)
    return 0
}

func typeText(_ text: String) {
    let src = makeEventSource()
    for ch in text {
        let s = String(ch)
        var code: CGKeyCode = 0
        var flags: CGEventFlags = []
        if let direct = keyCodes[s] {
            code = direct
        } else if let shifted = shiftedKeyCodes[ch] {
            code = shifted
            flags = [.maskShift]
        } else if let lower = keyCodes[s.lowercased()], s != s.lowercased() {
            code = lower
            flags = [.maskShift]
        }
        var u16 = Array(s.utf16)
        if let down = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true) {
            down.flags = flags
            down.keyboardSetUnicodeString(stringLength: u16.count, unicodeString: &u16)
            down.post(tap: .cghidEventTap)
        }
        usleep(14_000)
        if let up = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false) {
            up.flags = flags
            up.keyboardSetUnicodeString(stringLength: u16.count, unicodeString: &u16)
            up.post(tap: .cghidEventTap)
        }
        usleep(18_000)
    }
}

let args = CommandLine.arguments
guard args.count >= 2 else {
    fputs("usage: win_ctl <screen-unlocked|list|focus|move|click|drag|scroll|hotkey|press|type> ...\n", stderr)
    exit(2)
}

switch args[1] {
case "screen-unlocked":
    exit(checkScreenUnlocked())
case "list":
    guard args.count == 3, let pid = pid_t(args[2]) else { exit(2) }
    let wins = windowsForPid(pid)
    if let data = try? JSONSerialization.data(withJSONObject: wins, options: []),
       let str = String(data: data, encoding: .utf8) {
        print(str)
        exit(0)
    }
    exit(1)
case "focus":
    guard args.count == 3, let pid = pid_t(args[2]) else { exit(2) }
    exit(focusPid(pid))
case "move":
    guard args.count == 4, let x = Double(args[2]), let y = Double(args[3]) else { exit(2) }
    moveMouse(x: x, y: y)
    exit(0)
case "click":
    guard args.count >= 6,
          let x = Double(args[2]), let y = Double(args[3]),
          let count = Int(args[4]) else { exit(2) }
    let right = args[5] == "right"
    let shift = args.count >= 7 && args[6] == "shift"
    clickMouse(x: x, y: y, count: count, right: right, shift: shift)
    exit(0)
case "drag":
    guard args.count == 8,
          let fx = Double(args[2]), let fy = Double(args[3]),
          let tx = Double(args[4]), let ty = Double(args[5]),
          let dur = Int(args[6]), let steps = Int(args[7]) else { exit(2) }
    dragMouse(fx: fx, fy: fy, tx: tx, ty: ty, durationMs: dur, steps: steps)
    exit(0)
case "scroll":
    guard args.count == 6,
          let x = Double(args[2]), let y = Double(args[3]),
          let amt = Int(args[5]) else { exit(2) }
    scrollMouse(x: x, y: y, down: args[4] == "down", amount: amt)
    exit(0)
case "hotkey":
    guard args.count == 3 else { exit(2) }
    exit(runHotkey(args[2]))
case "press":
    guard args.count == 3 else { exit(2) }
    exit(runHotkey(args[2]))
case "type":
    guard args.count == 3 else { exit(2) }
    typeText(args[2])
    exit(0)
default:
    fputs("unknown command: \(args[1])\n", stderr)
    exit(2)
}
