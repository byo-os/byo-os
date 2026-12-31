// Keys of a real keyboard

import UIKit

enum Keys {
  /// By their numbers in the standard for USB keyboards
  private static let special: [Int: Key] = [
    40: Key(key: "Enter", code: "Enter", text: "\r"),
    41: Key(key: "Escape", code: "Escape", text: "\u{1b}"),
    42: Key(key: "Backspace", code: "Backspace", text: "\u{8}"),
    43: Key(key: "Tab", code: "Tab", text: "\t"),
    44: Key(key: " ", code: "Space", text: " "),
    57: Key(key: "CapsLock", code: "CapsLock", text: nil),
    73: Key(key: "Insert", code: "Insert", text: nil),
    74: Key(key: "Home", code: "Home", text: nil),
    75: Key(key: "PageUp", code: "PageUp", text: nil),
    76: Key(key: "Delete", code: "Delete", text: nil),
    77: Key(key: "End", code: "End", text: nil),
    78: Key(key: "PageDown", code: "PageDown", text: nil),
    79: Key(key: "ArrowRight", code: "ArrowRight", text: nil),
    80: Key(key: "ArrowLeft", code: "ArrowLeft", text: nil),
    81: Key(key: "ArrowDown", code: "ArrowDown", text: nil),
    82: Key(key: "ArrowUp", code: "ArrowUp", text: nil),
    88: Key(key: "Enter", code: "NumpadEnter", text: "\r"),
    224: Key(key: "Control", code: "ControlLeft", text: nil),
    225: Key(key: "Shift", code: "ShiftLeft", text: nil),
    226: Key(key: "Alt", code: "AltLeft", text: nil),
    227: Key(key: "Meta", code: "MetaLeft", text: nil),
    228: Key(key: "Control", code: "ControlRight", text: nil),
    229: Key(key: "Shift", code: "ShiftRight", text: nil),
    230: Key(key: "Alt", code: "AltRight", text: nil),
    231: Key(key: "Meta", code: "MetaRight", text: nil),
  ]

  /// What has the same meaning in any text, such as an arrow or Shift
  static func isSpecial(_ key: UIKey) -> Bool {
    let number: Int = key.keyCode.rawValue
    return special[number] != nil || (58...69).contains(number)
  }

  private static let codes: [Int: String] = [
    39: "Digit0", 45: "Minus", 46: "Equal", 47: "BracketLeft", 48: "BracketRight",
    49: "Backslash", 51: "Semicolon", 52: "Quote", 53: "Backquote", 54: "Comma", 55: "Period",
    56: "Slash", 84: "NumpadDivide", 85: "NumpadMultiply", 86: "NumpadSubtract", 87: "NumpadAdd",
    98: "Numpad0", 99: "NumpadDecimal", 100: "IntlBackslash",
  ]

  private static func code(_ number: Int) -> String {
    let letters: [Character] = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    switch number {
    case 4...29: return "Key\(letters[number - 4])"
    case 30...38: return "Digit\(number - 29)"
    case 89...97: return "Numpad\(number - 88)"
    default: return codes[number] ?? ""
    }
  }

  static func named(_ key: UIKey) -> Key {
    let number: Int = key.keyCode.rawValue
    if let known = special[number] { return known }
    if (58...69).contains(number) {
      let name = "F\(number - 57)"
      return Key(key: name, code: name, text: nil)
    }
    let flags: UIKeyModifierFlags = key.modifierFlags
    if flags.contains(.command) || flags.contains(.control) {
      return Key(key: key.charactersIgnoringModifiers, code: code(number), text: nil)
    }
    let text: String = key.characters
    if text.isEmpty { return Key(key: "Dead", code: code(number), text: nil) }
    return Key(key: text, code: code(number), text: text)
  }
}
