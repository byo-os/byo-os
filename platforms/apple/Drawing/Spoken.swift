// What VoiceOver says about what we draw. Texts and widgets say themselves what they are.

import SwiftUI

struct Spoken: ViewModifier {
  let item: Item

  func body(content: Content) -> some View {
    let aria = Aria(all: item.aria)
    if let group = item.look.widget, group.name == "button-group" {
      content
        .accessibilityElement(children: .contain)
        .modifier(Named(label: group.spoken, value: ""))
    } else if item.aria.isEmpty || item.look.widget != nil {
      content
    } else if aria.isHidden {
      content.accessibilityHidden(true)
    } else if aria.isOne || (aria.role.isEmpty && item.children.isEmpty) {
      // Without a name of its own, it is called like the texts in it.
      content
        .accessibilityElement(children: .combine)
        .modifier(Named(label: aria.label, value: aria.value))
        .accessibilityAddTraits(aria.traits)
        .modifier(Usable(item: item, aria: aria))
        .disabled(aria.has("aria-disabled"))
        .modifier(Hidden(isHidden: item.form.isInert))
    } else {
      content
        .accessibilityElement(children: .contain)
        .modifier(Named(label: aria.label, value: ""))
        .accessibilityAddTraits(aria.has("aria-modal") ? .isModal : [])
    }
  }
}

/// `accessibilityHidden(false)` could show what is hidden inside, so it isn't said.
struct Hidden: ViewModifier {
  let isHidden: Bool

  func body(content: Content) -> some View {
    if isHidden { content.accessibilityHidden(true) } else { content }
  }
}

private struct Named: ViewModifier {
  let label: String
  let value: String

  func body(content: Content) -> some View {
    if label.isEmpty && value.isEmpty {
      content
    } else if label.isEmpty {
      content.accessibilityValue(Text(verbatim: value))
    } else if value.isEmpty {
      content.accessibilityLabel(Text(verbatim: label))
    } else {
      content.accessibilityLabel(Text(verbatim: label)).accessibilityValue(Text(verbatim: value))
    }
  }
}

/// It does the same as for a pointer or a finger, and for keys.
private struct Usable: ViewModifier {
  let item: Item
  let aria: Aria

  func body(content: Content) -> some View {
    if aria.has("aria-disabled") {
      content
    } else if aria.isAdjustable {
      content.accessibilityAdjustableAction { (direction: AccessibilityAdjustmentDirection) in
        switch direction {
        case .increment: item.press("ArrowUp")
        case .decrement: item.press("ArrowDown")
        @unknown default: break
        }
      }
    } else if aria.isPressed {
      content.accessibilityAction { item.click() }
    } else {
      content
    }
  }
}

/// `role` and the others, in the words of the W3C
struct Aria {
  let all: [String: String]

  var role: String { all["role"] ?? "" }
  var label: String { all["aria-label"] ?? "" }
  var isHidden: Bool { has("aria-hidden") }
  func has(_ name: String) -> Bool { all[name] == "true" }

  private static let pressed: Set<String> = [
    "button", "checkbox", "combobox", "link", "menuitem", "menuitemcheckbox", "menuitemradio",
    "option", "radio", "switch", "tab",
  ]
  private static let adjustable: Set<String> = ["slider", "spinbutton"]
  private static let others: Set<String> = [
    "heading", "img", "meter", "progressbar", "scrollbar", "separator",
  ]

  var isPressed: Bool { Aria.pressed.contains(role) }
  var isAdjustable: Bool { Aria.adjustable.contains(role) }
  /// What is in it is only what it looks like. Others are groups.
  var isOne: Bool { isPressed || isAdjustable || Aria.others.contains(role) }

  var traits: AccessibilityTraits {
    var traits: AccessibilityTraits = []
    switch role {
    case "button", "combobox", "menuitem", "radio", "tab": _ = traits.insert(.isButton)
    case "checkbox", "switch", "menuitemcheckbox", "menuitemradio":
      _ = traits.insert(.isToggle)
    case "link": _ = traits.insert(.isLink)
    case "heading": _ = traits.insert(.isHeader)
    case "img": _ = traits.insert(.isImage)
    default: break
    }
    let isChosen: Bool = role == "radio" && has("aria-checked")
    if isChosen || has("aria-selected") { _ = traits.insert(.isSelected) }
    return traits
  }

  var value: String {
    var parts: [String] = []
    if let text = all["aria-valuetext"] {
      parts.append(text)
    } else if role == "progressbar", let done = done {
      parts.append("\(Int((done * 100).rounded()))%")
    } else if let now = all["aria-valuenow"] {
      parts.append(now)
    }
    if role != "radio", let checked = all["aria-checked"] {
      switch checked {
      case "true": parts.append(Words.on)
      case "mixed": parts.append(Words.mixed)
      default: parts.append(Words.off)
      }
    }
    if let expanded = all["aria-expanded"] {
      parts.append(expanded == "true" ? Words.expanded : Words.collapsed)
    }
    return parts.joined(separator: ", ")
  }

  /// How far something is, from 0 to 1
  private var done: Double? {
    guard let now = number("aria-valuenow") else { return nil }
    let least: Double = number("aria-valuemin") ?? 0
    let most: Double = number("aria-valuemax") ?? 100
    guard most > least, now.isFinite else { return nil }
    return min(max((now - least) / (most - least), 0), 1)
  }

  private func number(_ name: String) -> Double? { all[name].flatMap { Double($0) } }
}

extension Item {
  /// As if someone had pressed it in its middle
  func click() {
    guard let session = session else { return }
    let window: NodeID = root.id
    let own: CGRect = place
    let middle = CGPoint(x: own.midX, y: own.midY)
    #if os(macOS)
      session.send(Input.pointer(window, middle))
      session.send(Input.button(window, "left", down: true))
      session.send(Input.button(window, "left", down: false))
    #else
      // No real finger has this number.
      let finger: UInt64 = 1 << 40
      session.send(Input.touch(window, finger: finger, .start, middle))
      session.send(Input.touch(window, finger: finger, .end, middle))
    #endif
  }

  /// A key for it, wherever the focus was
  func press(_ name: String) {
    guard let session = session else { return }
    let window: NodeID = root.id
    let key = Key(key: name, code: name, text: nil)
    session.send(Input.takeFocus(id))
    // Keys go to what has the focus when they come.
    session.update()
    session.send(Input.key(window, key, down: true))
    session.send(Input.key(window, key, down: false))
  }
}
