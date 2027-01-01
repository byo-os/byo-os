// How a menu of AppKit shows keys, which the engine says as the W3C calls them, such as `Shift+Meta+N`

import AppKit

@MainActor enum MenuKeys {
  private static let named: [String: String] = [
    "Enter": "\r", "Tab": "\t", "Space": " ", "Escape": "\u{1b}", "Backspace": "\u{8}",
    "ArrowUp": "\u{F700}", "ArrowDown": "\u{F701}", "ArrowLeft": "\u{F702}",
    "ArrowRight": "\u{F703}", "Insert": "\u{F727}", "Delete": "\u{F728}", "Home": "\u{F729}",
    "End": "\u{F72B}", "PageUp": "\u{F72C}", "PageDown": "\u{F72D}",
  ]
  private static let all: NSEvent.ModifierFlags = [.command, .option, .control, .shift]

  /// Show these keys at an item, or none.
  static func show(_ keys: String, at item: NSMenuItem) {
    var key = ""
    var held: NSEvent.ModifierFlags = []
    // The plus can be a key itself.
    let isPlus: Bool = keys == "+" || keys.hasSuffix("++")
    var parts: [String] = keys.components(separatedBy: "+").filter { !$0.isEmpty }
    let last: String = isPlus ? "+" : parts.popLast() ?? ""
    for name in parts {
      switch name {
      case "Meta": held.insert(.command)
      case "Alt": held.insert(.option)
      case "Control": held.insert(.control)
      case "Shift": held.insert(.shift)
      default: break
      }
    }
    if let own = named[last] {
      key = own
    } else if let own = function(last) {
      key = own
    } else if last.count == 1 {
      // A large letter would be shown with Shift.
      key = last.lowercased()
    }
    if item.keyEquivalent != key { item.keyEquivalent = key }
    if item.keyEquivalentModifierMask != held { item.keyEquivalentModifierMask = held }
  }

  /// `F1` and so on
  private static func function(_ name: String) -> String? {
    guard name.hasPrefix("F"), let number = UInt32(name.dropFirst()), (1...35).contains(number),
      let scalar = Unicode.Scalar(0xF703 + number)
    else { return nil }
    return String(Character(scalar))
  }

  static func held(_ event: NSEvent) -> NSEvent.ModifierFlags {
    event.modifierFlags.intersection(all)
  }

  /// The key as items have it
  static func key(_ event: NSEvent) -> String {
    let key: String = (event.characters(byApplyingModifiers: []) ?? "").lowercased()
    return key == "\u{7f}" ? "\u{8}" : key
  }

  static func fits(_ item: NSMenuItem, _ event: NSEvent) -> Bool {
    !item.keyEquivalent.isEmpty && item.keyEquivalent == key(event)
      && item.keyEquivalentModifierMask.intersection(all) == held(event)
  }
}
