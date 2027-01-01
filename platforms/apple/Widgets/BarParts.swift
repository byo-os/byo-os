// What is in a toolbar, for the bars of AppKit and UIKit

import CoreGraphics

@MainActor enum BarPart {
  case button(Item)
  case group(Item)
  /// Something of the app, such as a title or a field to search in
  case view(Item, isFlexible: Bool)
  case space(Item)
  case flexibleSpace(Item)

  var item: Item {
    switch self {
    case .button(let item), .group(let item), .view(let item, _), .space(let item),
      .flexibleSpace(let item):
      return item
    }
  }

  /// In their order, or nothing as long as it isn't known which of them take the space that is left. The row is in the
  /// toolbar, and next to it can be the button for more, in a view of its own.
  static func all(in bar: Item) -> [BarPart]? {
    var parts: [BarPart] = []
    var isKnown = true
    for item in bar.children.flatMap({ $0.children }) {
      if let part = BarPart.make(item) { parts.append(part) } else { isKnown = false }
    }
    return isKnown ? parts : nil
  }

  private static func make(_ item: Item) -> BarPart? {
    switch item.look.widget?.name {
    case "button": return .button(item)
    case "button-group": return .group(item)
    default: break
    }
    guard let isFlexible = item.learnStretch() else { return nil }
    guard item.children.isEmpty else { return .view(item, isFlexible: isFlexible) }
    switch item.look {
    case .nothing: return isFlexible ? .flexibleSpace(item) : .space(item)
    // Bars of the system have no lines, but space between what belongs together.
    case .box where item.rect.width < 2: return .space(item)
    default: return .view(item, isFlexible: isFlexible)
    }
  }
}

extension Item {
  /// The buttons of a group
  var buttons: [Item] { children.filter { $0.look.widget?.name == "button" } }
}

extension Item {
  /// The pop-up button that this is, or that is the only thing in it
  var onlySelect: Item? {
    guard let widget = look.widget else { return children.count == 1 ? children[0].onlySelect : nil }
    return widget.name == "select" ? self : nil
  }
}

extension Widget {
  /// What a button in a bar is called in a hint: what it does, or more about that
  var hint: String { props["tooltip"] ?? spoken }
}
