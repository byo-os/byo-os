// Keys go to the engine, wherever the focus of AppKit is.

import AppKit

@MainActor final class KeyWatch {
  private var monitor: Any?
  /// Those that an input method has used, by their numbers. Nobody hears that they are up again.
  private var taken: Set<UInt16> = []
  /// Shortcuts that the engine has got, by their codes, in case that nobody uses them
  private var sent: [String: NSEvent] = [:]
  /// Those that the engine thinks are down
  private var down: [UInt16: Key] = [:]
  /// A menu is open, and has the keyboard.
  private var isPaused = false

  func start() {
    let kinds: NSEvent.EventTypeMask = [.keyDown, .keyUp, .flagsChanged]
    monitor = NSEvent.addLocalMonitorForEvents(matching: kinds) {
      [weak self] (event: NSEvent) -> NSEvent? in
      let isTaken: Bool = MainActor.assumeIsolated { self?.take(event) ?? false }
      return isTaken ? nil : event
    }
  }

  /// The event for a key that nobody had a use for, only once
  func giveBack(_ key: KeyLeft) -> NSEvent? { sent.removeValue(forKey: key.code) }

  func pause() { isPaused = true }

  /// Nobody has told us which keys went up in the meantime.
  func goOn(_ stage: Stage?) {
    isPaused = false
    for (code, key) in down where !CGEventSource.keyState(.combinedSessionState, key: code) {
      down[code] = nil
      let up = Key(key: key.key, code: key.code, text: nil)
      stage?.sendKey(up, isDown: false, isRepeated: false)
    }
  }

  /// The engine lets go of all by itself if its window has no keyboard any more.
  func forget() { down = [:] }

  private func take(_ event: NSEvent) -> Bool {
    if isPaused { return false }
    guard let window = event.window as? HostWindow, let pane = window.delegate as? Pane else {
      return false
    }
    let stage: Stage = pane.stage
    if event.type == .flagsChanged {
      if event.keyCode == Keys.capsLock.number {
        // It is only told once each time.
        stage.sendKey(Keys.capsLock.key, isDown: true, isRepeated: false)
        stage.sendKey(Keys.capsLock.key, isDown: false, isRepeated: false)
      }
      tellModifiers(event, stage)
      return false
    }
    // Keys from other programs, such as AppleScript, can have some that nobody has pressed.
    if event.type == .keyDown { tellModifiers(event, stage) }
    if isOfSystem(event) { return false }
    var key: Key = Keys.named(event)
    guard event.type == .keyDown else {
      let isTaken: Bool = taken.remove(event.keyCode) != nil
      // A menu had it if we don't know that it is down.
      let wasDown: Bool = down.removeValue(forKey: event.keyCode) != nil
      if !isTaken && wasDown { stage.sendKey(key, isDown: false, isRepeated: false) }
      return true
    }
    switch stage.compose(event) {
    case .taken:
      taken.insert(event.keyCode)
      return true
    case .wrote(let text): key = key.writing(text)
    case .nothing: break
    }
    taken.remove(event.keyCode)
    if !event.modifierFlags.isDisjoint(with: [.command, .control]) { sent[key.code] = event }
    down[event.keyCode] = key
    stage.sendKey(key, isDown: true, isRepeated: event.isARepeat)
    return true
  }

  /// Tell the engine about those that are down now, or up again.
  private func tellModifiers(_ event: NSEvent, _ stage: Stage) {
    let all: UInt = event.modifierFlags.rawValue
    for pair in Keys.modifiers {
      let isOn: Bool = event.modifierFlags.contains(pair.flag)
      let isRight: Bool = isOn && all & pair.right.mask != 0
      var isLeft: Bool = isOn && all & pair.left.mask != 0
      // The left and right ones have bits of their own, but only those of real keyboards.
      if isOn && !isLeft && !isRight { isLeft = true }
      for (key, isDown) in [(pair.left, isLeft), (pair.right, isRight)] {
        if isDown == (down[key.number] != nil) { continue }
        down[key.number] = isDown ? key.key : nil
        stage.sendKey(key.key, isDown: isDown, isRepeated: false)
      }
    }
  }

  /// Those that are about the system and never about the app, so they also work if that doesn't answer
  private func isOfSystem(_ event: NSEvent) -> Bool {
    let all: NSEvent.ModifierFlags = [.command, .option, .control, .shift]
    let flags: NSEvent.ModifierFlags = event.modifierFlags.intersection(all)
    // `` ` `` is next to 1, but not on all keyboards.
    if event.keyCode == 0x32 { return flags == .command || flags == [.command, .shift] }
    let key: String = (event.charactersIgnoringModifiers ?? "").lowercased()
    switch key {
    case "q", "m": return flags == .command
    case "h": return flags == .command || flags == [.command, .option]
    default: return false
    }
  }
}

enum Keys {
  struct Modifier {
    let number: UInt16
    let key: Key
    /// Its bit in the flags of an event
    let mask: UInt

    init(number: UInt16, name: String, side: String, mask: UInt) {
      self.number = number
      self.key = Key(key: name, code: name + side, text: nil)
      self.mask = mask
    }
  }

  struct Pair {
    let flag: NSEvent.ModifierFlags
    let left: Modifier
    let right: Modifier
  }

  static let capsLock = Modifier(number: 0x39, name: "CapsLock", side: "", mask: 0)

  static let modifiers: [Pair] = [
    Pair(
      flag: .command, left: Modifier(number: 0x37, name: "Meta", side: "Left", mask: 0x08),
      right: Modifier(number: 0x36, name: "Meta", side: "Right", mask: 0x10)),
    Pair(
      flag: .shift, left: Modifier(number: 0x38, name: "Shift", side: "Left", mask: 0x02),
      right: Modifier(number: 0x3c, name: "Shift", side: "Right", mask: 0x04)),
    Pair(
      flag: .option, left: Modifier(number: 0x3a, name: "Alt", side: "Left", mask: 0x20),
      right: Modifier(number: 0x3d, name: "Alt", side: "Right", mask: 0x40)),
    Pair(
      flag: .control, left: Modifier(number: 0x3b, name: "Control", side: "Left", mask: 0x01),
      right: Modifier(number: 0x3e, name: "Control", side: "Right", mask: 0x2000)),
  ]

  /// Those whose name is not what they write
  private static let special: [UInt16: Key] = [
    0x24: Key(key: "Enter", code: "Enter", text: "\r"),
    0x4c: Key(key: "Enter", code: "NumpadEnter", text: "\r"),
    0x30: Key(key: "Tab", code: "Tab", text: "\t"),
    0x31: Key(key: " ", code: "Space", text: " "),
    0x33: Key(key: "Backspace", code: "Backspace", text: "\u{8}"),
    0x35: Key(key: "Escape", code: "Escape", text: "\u{1b}"),
    0x47: Key(key: "Clear", code: "NumLock", text: nil),
    0x72: Key(key: "Insert", code: "Insert", text: nil),
    0x75: Key(key: "Delete", code: "Delete", text: nil),
    0x73: Key(key: "Home", code: "Home", text: nil),
    0x77: Key(key: "End", code: "End", text: nil),
    0x74: Key(key: "PageUp", code: "PageUp", text: nil),
    0x79: Key(key: "PageDown", code: "PageDown", text: nil),
    0x7b: Key(key: "ArrowLeft", code: "ArrowLeft", text: nil),
    0x7c: Key(key: "ArrowRight", code: "ArrowRight", text: nil),
    0x7d: Key(key: "ArrowDown", code: "ArrowDown", text: nil),
    0x7e: Key(key: "ArrowUp", code: "ArrowUp", text: nil),
    0x49: Key(key: "AudioVolumeUp", code: "AudioVolumeUp", text: nil),
    0x4a: Key(key: "AudioVolumeDown", code: "AudioVolumeDown", text: nil),
    0x7a: function(1), 0x78: function(2), 0x63: function(3), 0x76: function(4),
    0x60: function(5), 0x61: function(6), 0x62: function(7), 0x64: function(8),
    0x65: function(9), 0x6d: function(10), 0x67: function(11), 0x6f: function(12),
    0x69: function(13), 0x6b: function(14), 0x71: function(15), 0x6a: function(16),
    0x40: function(17), 0x4f: function(18), 0x50: function(19), 0x5a: function(20),
  ]

  private static func function(_ number: Int) -> Key {
    Key(key: "F\(number)", code: "F\(number)", text: nil)
  }

  /// Where the others are on a keyboard, whatever is written on them
  private static let codes: [UInt16: String] = [
    0x00: "KeyA", 0x01: "KeyS", 0x02: "KeyD", 0x03: "KeyF", 0x04: "KeyH", 0x05: "KeyG",
    0x06: "KeyZ", 0x07: "KeyX", 0x08: "KeyC", 0x09: "KeyV", 0x0b: "KeyB", 0x0c: "KeyQ",
    0x0d: "KeyW", 0x0e: "KeyE", 0x0f: "KeyR", 0x10: "KeyY", 0x11: "KeyT", 0x12: "Digit1",
    0x13: "Digit2", 0x14: "Digit3", 0x15: "Digit4", 0x16: "Digit6", 0x17: "Digit5",
    0x18: "Equal", 0x19: "Digit9", 0x1a: "Digit7", 0x1b: "Minus", 0x1c: "Digit8",
    0x1d: "Digit0", 0x1e: "BracketRight", 0x1f: "KeyO", 0x20: "KeyU", 0x21: "BracketLeft",
    0x22: "KeyI", 0x23: "KeyP", 0x25: "KeyL", 0x26: "KeyJ", 0x27: "Quote", 0x28: "KeyK",
    0x29: "Semicolon", 0x2a: "Backslash", 0x2b: "Comma", 0x2c: "Slash", 0x2d: "KeyN",
    0x2e: "KeyM", 0x2f: "Period", 0x32: "Backquote", 0x0a: "IntlBackslash",
    0x41: "NumpadDecimal", 0x43: "NumpadMultiply", 0x45: "NumpadAdd", 0x4b: "NumpadDivide",
    0x4e: "NumpadSubtract", 0x51: "NumpadEqual", 0x52: "Numpad0", 0x53: "Numpad1",
    0x54: "Numpad2", 0x55: "Numpad3", 0x56: "Numpad4", 0x57: "Numpad5", 0x58: "Numpad6",
    0x59: "Numpad7", 0x5b: "Numpad8", 0x5c: "Numpad9", 0x5d: "IntlYen",
  ]

  static func named(_ event: NSEvent) -> Key {
    if let key = special[event.keyCode] { return key }
    let code: String = codes[event.keyCode] ?? ""
    let isShortcut: Bool =
      event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control)
    if isShortcut {
      return Key(key: event.charactersIgnoringModifiers ?? "", code: code, text: nil)
    }
    // An accent waits for its letter.
    guard let text = event.characters, !text.isEmpty else {
      return Key(key: "Dead", code: code, text: nil)
    }
    return Key(key: text, code: code, text: text)
  }
}
