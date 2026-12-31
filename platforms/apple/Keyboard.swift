import SwiftUI

// The portable spelling distinguishes Ctrl (the platform command key)
// from Control (the physical Control modifier). See byo_kit::keys.
extension Node {
  var shortcut: KeyboardShortcut? {
    let raw = self["shortcut"].lowercased().trimmingCharacters(in: .whitespaces)
    var names = raw.split(separator: "+", omittingEmptySubsequences: false).map {
      $0.trimmingCharacters(in: .whitespaces)
    }
    guard var key = names.popLast(), !raw.isEmpty else { return nil }
    if key.isEmpty && names.last == "" {
      names.removeLast()
      key = "+"
    }
    var mods: EventModifiers = []
    for name in names {
      switch name {
      case "ctrl", "cmd", "meta", "super": mods.insert(.command)
      case "control": mods.insert(.control)
      case "shift": mods.insert(.shift)
      case "alt", "option": mods.insert(.option)
      default: return nil
      }
    }
    if mods == .option {
      switch key {
      case "f4": return KeyboardShortcut("q", modifiers: .command)
      case "left", "arrowleft": return KeyboardShortcut("[", modifiers: .command)
      case "right", "arrowright": return KeyboardShortcut("]", modifiers: .command)
      case "up", "arrowup": return KeyboardShortcut(.upArrow, modifiers: .command)
      default: break
      }
    }
    if let named = AppleKey.named[key] { return KeyboardShortcut(named, modifiers: mods) }
    if key.first == "f", let number = Int(key.dropFirst()), (1...24).contains(number),
      let scalar = Unicode.Scalar(0xf703 + number)
    {
      return KeyboardShortcut(KeyEquivalent(Character(scalar)), modifiers: mods)
    }
    // Unmodified text belongs to the first responder.
    guard key.count == 1, let first = key.first, !mods.isEmpty else { return nil }
    return KeyboardShortcut(KeyEquivalent(first), modifiers: mods)
  }
}

struct AppleKey {
  static let specials: [(String, KeyEquivalent)] = [
    ("Enter", .return), ("Delete", .deleteForward), ("Backspace", .delete), ("Tab", .tab),
    ("Escape", .escape), ("ArrowLeft", .leftArrow), ("ArrowRight", .rightArrow),
    ("ArrowUp", .upArrow), ("ArrowDown", .downArrow), ("Home", .home), ("End", .end),
    ("PageUp", .pageUp), ("PageDown", .pageDown),
  ]
  static let named: [String: KeyEquivalent] = {
    var keys = Dictionary(uniqueKeysWithValues: specials.map { ($0.0.lowercased(), $0.1) })
    for (alias, name) in [
      "return": "enter", "del": "delete", "esc": "escape", "left": "arrowleft",
      "right": "arrowright", "up": "arrowup", "down": "arrowdown", "pgup": "pageup",
      "pgdown": "pagedown",
    ] { keys[alias] = keys[name] }
    keys["space"] = .space
    return keys
  }()

  let key: String
  let code: String
  let modifiers: EventModifiers
  let text: String
  init(
    _ equivalent: KeyEquivalent, characters: String, modifiers: EventModifiers,
    physical: String? = nil
  ) {
    self.modifiers = modifiers
    let base = equivalent.character
    if let special = Self.specials.first(where: { $0.1 == equivalent }) {
      key = special.0
      code = physical ?? special.0
      text = ""
    } else if let scalar = base.unicodeScalars.first, (0xf704...0xf71b).contains(scalar.value) {
      key = "F" + String(scalar.value - 0xf703)
      code = key
      text = ""
    } else {
      let command = !modifiers.intersection([.command, .control]).isEmpty
      key = command || characters.isEmpty ? String(base) : characters
      text = command ? "" : characters
      code = physical ?? Self.code(for: base)
    }
  }
  static func code(for base: Character) -> String {
    if base.isASCII && base.isLetter { return "Key" + String(base).uppercased() }
    if base.isASCII && base.isNumber { return "Digit" + String(base) }
    let names: [Character: String] = [
      " ": "Space", "=": "Equal", "+": "Equal", "-": "Minus", "/": "Slash", ".": "Period",
      ",": "Comma", ";": "Semicolon", "'": "Quote", "[": "BracketLeft", "]": "BracketRight",
      "\\": "Backslash", "`": "Backquote",
    ]
    return names[base] ?? "Unidentified"
  }
  #if os(macOS)
    // NSEvent.keyCode is independent of the active input layout.
    static func physical(_ event: NSEvent?) -> String? {
      guard let event, event.type == .keyDown || event.type == .keyUp else { return nil }
      let index = Int(event.keyCode)
      let layout = Array("asdfhgzxcv\u{0}bqweryt123465=97-80]ou[ip\u{0}lj'k;\\,/nm.\u{0} \u{60}")
      if layout.indices.contains(index), layout[index] != "\u{0}" {
        return code(for: layout[index])
      }
      let pad: [Int: String] = [
        65: "Decimal", 67: "Multiply", 69: "Add", 75: "Divide", 76: "Enter", 78: "Subtract",
        81: "Equal",
        82: "0", 83: "1", 84: "2", 85: "3", 86: "4", 87: "5", 88: "6", 89: "7", 91: "8", 92: "9",
      ]
      return pad[index].map { "Numpad" + $0 }
    }
  #endif
  func properties(target: String, up: Bool, repeated: Bool) -> Object {
    var fields: Object = ["key": key, "code": code, "target": target, "keyboard": "host:keyboard"]
    if !text.isEmpty && !up { fields["text"] = text }
    if repeated { fields["repeat"] = true }
    if modifiers.contains(.command) { fields["mod-meta"] = true }
    if modifiers.contains(.control) { fields["mod-ctrl"] = true }
    if modifiers.contains(.shift) { fields["mod-shift"] = true }
    if modifiers.contains(.option) { fields["mod-alt"] = true }
    return fields
  }
}

extension Host {
  var launcherModifiers: EventModifiers {
    func matches(_ item: Node) -> Bool {
      if let shortcut = item.shortcut, shortcut.key == "n",
        shortcut.modifiers == [.command, .shift]
      {
        return true
      }
      return children(item).contains(where: matches)
    }
    return menu.map(matches) == true ? [.command, .shift, .option] : [.command, .shift]
  }

  // Search in protocol order. Detached windows and inactive tabs can keep
  // their autofocus flags while another document is in front.
  func keyTarget(_ event: String) -> Node? {
    guard popup == nil, let window = modal ?? window, window.kind == "app-window" else {
      return nil
    }
    var first: Node?
    var preferred: Node?
    var focusedReceiver: Node?
    var editing = false
    func walk(_ node: Node, _ inherited: Node?) {
      guard visible(node), !node.has("disabled") else { return }
      let listens = node["events"].split { $0 == "," || $0 == " " }.contains(Substring(event))
      let receiver = listens ? node : inherited
      if first == nil && listens { first = node }
      if node.id == focused {
        editing = ["text-field", "tty", "web-view"].contains(node.kind)
        focusedReceiver = receiver
      }
      if preferred == nil && node.has("autofocus") { preferred = receiver }
      let tab = node.kind == "tab-view" ? activeTab(node)?.id : nil
      let nav = node.record["navigation"] as? Object
      let panes = activePanes(node)
      for id in node.children {
        guard let child = nodes[id] else { continue }
        if child.kind == "tab", let tab, id != tab { continue }
        if let panes, let side = nav?["sidebar"] as? String,
          panes[id == side ? "sidebar" : "content"] != true
        {
          continue
        }
        walk(child, receiver)
      }
    }
    walk(window, nil)
    guard !editing, let receiver = focusedReceiver ?? preferred ?? first,
      !["tty", "text-field", "web-view"].contains(receiver.kind)
    else { return nil }
    return receiver
  }
  @discardableResult func routeKey(_ key: AppleKey, up: Bool = false, repeated: Bool = false)
    -> Bool
  {
    let name = up ? "keyup" : "keydown"
    guard let receiver = keyTarget(name) else { return false }
    event(receiver, name, key.properties(target: receiver.id, up: up, repeated: repeated))
    return true
  }
}

struct Keyboard: ViewModifier {
  @EnvironmentObject var host: Host
  @FocusState var active: Bool
  func body(content: Content) -> some View {
    content.focusable().focused($active).onAppear {
      if (host.focused == nil || host.modal?.kind == "app-window")
        && host.keyTarget("keydown") != nil
      {
        active = true
      }
    }
    .onKeyPress(phases: [.down, .repeat, .up]) { press in
      if press.key == .tab && press.modifiers.intersection([.control, .command, .option]).isEmpty {
        return .ignored
      }
      #if os(macOS)
        let code = AppleKey.physical(NSApp.currentEvent)
      #else
        let code: String? = nil
      #endif
      let value = AppleKey(
        press.key, characters: press.characters, modifiers: press.modifiers, physical: code)
      return host.routeKey(value, up: press.phase == .up, repeated: press.phase == .repeat)
        ? .handled : .ignored
    }
  }
}
