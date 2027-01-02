// How large widgets want to be: SwiftUI is asked, with the same views as in windows.

import SwiftUI

#if os(macOS)
  import AppKit
  private typealias Hosting = NSHostingController<AnyView>
#else
  import UIKit
  private typealias Hosting = UIHostingController<AnyView>
#endif

@MainActor final class Measures {
  private struct Asked: Hashable {
    let name: String
    let props: [String: String]
  }

  private lazy var host = Hosting(rootView: AnyView(EmptyView()))
  private var known: [Asked: Measured] = [:]
  /// Those that can have any width have the one that is usual in forms.
  private static let width: CGFloat = 160
  private static let least: CGFloat = 60

  /// These change often, and never the size.
  private static let others: [String] = [
    "checked", "pressed", "focused", "disabled", "tooltip", "aria-label", "min", "max", "step",
    "mark", "from", "ticks", "default", "selected", "endless", "paused", "visited",
  ]

  /// As it was measured the last time, if it was
  func natural(_ widget: Widget) -> CGSize? { known[key(widget)]?.size }

  private static func isBar(_ widget: Widget) -> Bool {
    widget.name == "slider" || widget.name == "progress-bar"
  }

  private func key(_ widget: Widget) -> Asked {
    var props: [String: String] = widget.props
    for name in Measures.others { props[name] = nil }
    if Measures.isBar(widget) {
      // Only how high they are matters.
      for name in ["label", "text", "detail"] where props[name] != nil { props[name] = "0" }
      if props["value"] != nil { props["value"] = "0" }
    } else if widget.name != "select" {
      props["value"] = nil
    }
    return Asked(name: widget.name, props: props)
  }

  func measure(_ widget: Widget) -> Measured {
    // What is in them says how large they are, or the platform does. The frame of a field is as large as that.
    if widget.isContainer || ["text-frame", "video", "web"].contains(widget.name) { return Measured(size: .zero) }
    let asked: Asked = key(widget)
    if let measured = known[asked] { return measured }
    let measured: Measured = ask(
      Widget(name: asked.name, props: asked.props), isBar: Measures.isBar(widget))
    if known.count > 1000 { known.removeAll() }
    known[asked] = measured
    return measured
  }

  /// Sizes may be others now. A new controller also has the text size of now.
  func forget() {
    known.removeAll()
    host = Hosting(rootView: AnyView(EmptyView()))
  }

  private func ask(_ widget: Widget, isBar: Bool) -> Measured {
    let view = WidgetBody(widget: widget, chosen: nil, act: Act(item: nil))
    if isBar {
      host.rootView = AnyView(view.frame(width: Measures.width).fixedSize())
    } else {
      host.rootView = AnyView(view.fixedSize())
    }
    let size: CGSize = host.sizeThatFits(in: CGSize(width: 10_000, height: 10_000))
    // It must never be a bit too narrow for its text.
    let whole = CGSize(width: size.width.rounded(.up), height: size.height.rounded(.up))
    let canShrink: Bool = isBar || widget.name == "select"
    return Measured(size: whole, minWidth: canShrink ? min(Measures.least, whole.width) : nil)
  }
}
