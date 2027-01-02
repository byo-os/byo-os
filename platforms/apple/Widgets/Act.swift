// What a widget does if someone uses it. platforms/WIDGETS.md has the events.

import CoreGraphics
import SwiftUI

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

@MainActor struct Act {
  /// None while it is only measured
  let item: Item?

  /// `place` is where it is in its window, if the engine may not know that yet.
  func press(at place: CGRect? = nil) { send("press", [], at: place) }

  /// To the page before this one. `page` is that one, which one sees at once.
  func goBack(to page: String? = nil) {
    if let page = page { item?.chosen = page }
    send("back", [])
  }

  /// One of the rows of a list
  func select(_ index: String) { send("select", [["index", index]]) }

  /// Show it at once. The next props say whether that is so.
  func change(_ key: String, _ value: String) {
    guard let item = item else { return }
    item.isHeld = false
    item.chosen = value
    send("change", [[key, value]])
  }

  /// While someone drags it
  func move(_ value: String) {
    guard let item = item, item.chosen != value else { return }
    item.isHeld = true
    item.chosen = value
    send("input", [["value", value]])
  }

  private func send(_ event: String, _ props: [[String]], at own: CGRect? = nil) {
    guard let item = item else { return }
    let place: CGRect = own ?? item.place
    let numbers: [String] = [place.minX, place.minY, place.width, place.height].map {
      String(Double($0))
    }
    let from: [String] = ["from", numbers.joined(separator: " ")]
    item.session?.send(Input.widget(item.id, event, props + [from]))
  }
}

/// One of `options`
struct Choice: Identifiable {
  let id: Int
  let value: String
  let label: String
  /// An SF Symbol
  let symbol: String?
  let isSeparator: Bool
}

extension Widget {
  /// What it is called, whether one sees that or not
  var spoken: String { props["aria-label"] ?? text("label") }

  func choices(withSeparators: Bool) -> [Choice] {
    let lines: [String] = text("options").components(separatedBy: "\n").filter { !$0.isEmpty }
    let icons: [String] = text("icons").components(separatedBy: "\n")
    var found: [Choice] = []
    var count = 0
    for (index, line) in lines.enumerated() {
      if withSeparators && line == "-" {
        found.append(Choice(id: index, value: "", label: "", symbol: nil, isSeparator: true))
        continue
      }
      let parts: [Substring] = line.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
      let value = String(parts[0])
      let label: String = parts.count > 1 ? String(parts[1]) : value
      let icon: String? = icons.indices.contains(count) ? symbol(icons[count]) : nil
      found.append(Choice(id: index, value: value, label: label, symbol: icon, isSeparator: false))
      count += 1
    }
    return found
  }

  var controlSize: ControlSize {
    switch text("size") {
    case "sm": return .small
    case "lg": return .large
    case "xl": return .extraLarge
    default: return .regular
    }
  }
}

/// Arrows to the left are the way back here, and a sidebar at the left is where lines begin. The system turns them around in languages
/// from right to left, by other names.
private func turning(_ name: String) -> String {
  let isSidebar: Bool = name.hasPrefix("sidebar.")
  guard isSidebar || name.hasPrefix("arrow.") || name.hasPrefix("chevron.") else { return name }
  let parts: [Substring] = name.split(separator: ".")
  // Those with both are about directions.
  guard parts.contains("left") != parts.contains("right") else { return name }
  let (before, after): (Substring, Substring) =
    isSidebar ? ("leading", "trailing") : ("backward", "forward")
  let new: [Substring] = parts.map { $0 == "left" ? before : $0 == "right" ? after : $0 }
  let wanted: String = new.joined(separator: ".")
  #if os(macOS)
    let isThere: Bool = NSImage(systemSymbolName: wanted, accessibilityDescription: nil) != nil
  #else
    let isThere: Bool = UIImage(systemName: wanted) != nil
  #endif
  return isThere ? wanted : name
}

/// The first name for us that there is, such as `sf:xmark fd:window-close`
func symbol(_ names: String) -> String? {
  for name in names.split(separator: " ") where name.hasPrefix("sf:") {
    let own = turning(String(name.dropFirst(3)))
    #if os(macOS)
      let isThere: Bool = NSImage(systemSymbolName: own, accessibilityDescription: nil) != nil
    #else
      let isThere: Bool = UIImage(systemName: own) != nil
    #endif
    if isThere { return own }
  }
  return nil
}
