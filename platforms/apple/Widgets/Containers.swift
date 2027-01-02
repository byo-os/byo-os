// Widgets with other elements in them. What AppKit and UIKit have for them is in the folders of the platforms.

import SwiftUI

/// Where a toolbar is
enum BarPlace {
  /// Where our layout has it, and drawn by us except for its buttons
  case here
  /// In the bar of the platform at the top, or at the bottom
  case top, bottom
}

extension Widget {
  private static let containers: Set<String> = [
    "toolbar", "button-group", "navigation-view", "source-list", "source-item", "tab-bar",
  ]

  /// Pointers over these are for the engine, unless the platform has something of its own there.
  var isContainer: Bool { Widget.containers.contains(name) }

  /// A control, which gets what is for it from the system
  var isControl: Bool { !isContainer && name != "video" }
}

extension Item {
  /// Those in it that are drawn where the engine has them. All others are somewhere in what the platform has made.
  var loose: [Item] {
    guard let widget = look.widget else { return children }
    switch widget.name {
    case "toolbar": return bar == .here ? children : []
    case "navigation-view": return children.filter { $0.slot == nil }
    case "source-list", "source-item", "tab-bar": return []
    default: return children
    }
  }

  /// Whether something of the system is at this point of the window, which gets what happens there
  func hasControl(at point: CGPoint) -> Bool {
    if look.widget?.isControl == true { return true }
    guard let own = ownButton else { return false }
    let origin: CGPoint = place.origin
    return own.contains(CGPoint(x: point.x - origin.x, y: point.y - origin.y))
  }

  /// Whether it is in a widget with this name, or is one
  func isIn(_ name: String) -> Bool {
    var next: Item? = self
    while let item = next {
      if item.look.widget?.name == name { return true }
      next = item.parent
    }
    return false
  }

  /// There is something of it to see.
  var hasContent: Bool {
    if !children.isEmpty { return true }
    if case .nothing = look { return false }
    return true
  }
}

struct ContainerView: View {
  let item: Item
  let widget: Widget

  var body: some View {
    // What the system has is turned around by it. What is behind a group is where our layout has its buttons.
    let isTurned: Bool = widget.has("rtl") && widget.name != "button-group"
    container
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .environment(\.layoutDirection, isTurned ? .rightToLeft : .leftToRight)
  }

  @ViewBuilder private var container: some View {
    switch widget.name {
    case "navigation-view": SplitWidget(item: item, widget: widget)
    case "source-list": SourceList(item: item, widget: widget, rows: SourceRow.all(in: item))
    case "button-group": GroupBack(item: item, widget: widget)
    case "toolbar": bar
    default: tabs
    }
  }

  @ViewBuilder private var bar: some View {
    if item.bar == .here {
      BarHead(item: item, widget: widget)
    } else {
      #if os(iOS)
        EdgeBar(item: item, widget: widget, isTop: item.bar == .top).id(item.bar)
      #else
        // The window has it.
        Color.clear.accessibilityHidden(true)
      #endif
    }
  }

  @ViewBuilder private var tabs: some View {
    #if os(iOS)
      if widget.name == "tab-bar" { TabBarWidget(item: item, widget: widget) }
    #else
      EmptyView()
    #endif
  }
}
