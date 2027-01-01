// Icons that the system has no symbol for. The daemon puts one of ours into the widget then, see “For all of them” in
// platforms/WIDGETS.md.

import SwiftUI

extension Widget {
  /// One of ours is in it, so it only has to leave space for that.
  var hasDrawnIcon: Bool { has("drawn-icon") }

  /// How large an icon of ours is there
  var iconSize: CGFloat {
    #if os(macOS)
      return has("toolbar") ? 18 : 16
    #else
      return 22
    #endif
  }

  /// The icon, if there is no symbol for it and one misses it
  var missingIcon: String? {
    let icon: String = text("icon")
    guard !icon.isEmpty, !hasDrawnIcon else { return nil }
    let isNeeded: Bool =
      name == "source-item" || name == "button" && (has("toolbar") || text("label").isEmpty)
    return isNeeded && symbol(icon) == nil ? icon : nil
  }
}

/// As large as the icon that is drawn on top of it
struct IconSpace: View {
  let widget: Widget

  var body: some View {
    Color.clear.frame(width: widget.iconSize, height: widget.iconSize)
  }
}

/// The icon for a button of AppKit or UIKit, which has exactly the size that the engine knows
struct PictureView: View {
  let item: Item

  var body: some View {
    ZStack(alignment: .topLeading) { ChildrenView(item: item) }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      .ignoresSafeArea()
      .environment(\.layoutDirection, .leftToRight)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}
