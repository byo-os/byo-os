// `spinner` and `hyperlink`

import SwiftUI

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

/// Something goes on, and may have a label next to it.
struct SpinnerWidget: View {
  let widget: Widget

  /// How large the platform draws it. SwiftUI doesn't hear about it if a view has another size from now on.
  private var side: CGFloat {
    let size: String = widget.text("size")
    let isLarge: Bool = size == "lg" || size == "xl"
    #if os(macOS)
      return isLarge ? 32 : size == "sm" ? 10 : 16
    #else
      return isLarge ? 37 : 20
    #endif
  }

  var body: some View {
    let label: String = widget.text("label")
    HStack(spacing: 8) {
      Wheel(size: widget.text("size"), isPaused: widget.has("paused"))
        .frame(width: side, height: side)
        .accessibilityLabel(Text(verbatim: widget.spoken))
      if !label.isEmpty {
        Text(verbatim: label).lineLimit(1).accessibilityHidden(true)
      }
    }
  }
}

// That of SwiftUI can't stand still.
#if os(macOS)
  private struct Wheel: NSViewRepresentable {
    let size: String
    let isPaused: Bool

    func makeNSView(context: Context) -> NSProgressIndicator {
      let wheel = NSProgressIndicator()
      wheel.style = .spinning
      wheel.isIndeterminate = true
      wheel.isDisplayedWhenStopped = true
      return wheel
    }

    func updateNSView(_ wheel: NSProgressIndicator, context: Context) {
      // The usual one of AppKit is for whole windows.
      switch size {
      case "sm": wheel.controlSize = .mini
      case "lg", "xl": wheel.controlSize = .regular
      default: wheel.controlSize = .small
      }
      if isPaused { wheel.stopAnimation(nil) } else { wheel.startAnimation(nil) }
    }
  }
#else
  private struct Wheel: UIViewRepresentable {
    let size: String
    let isPaused: Bool

    func makeUIView(context: Context) -> UIActivityIndicatorView {
      let wheel = UIActivityIndicatorView(style: .medium)
      wheel.hidesWhenStopped = false
      wheel.isAccessibilityElement = true
      return wheel
    }

    func updateUIView(_ wheel: UIActivityIndicatorView, context: Context) {
      wheel.style = size == "lg" || size == "xl" ? .large : .medium
      if isPaused { wheel.stopAnimating() } else { wheel.startAnimating() }
    }
  }
#endif

/// Words that lead somewhere, which only the app opens, or that are explained
struct LinkWidget: View {
  let widget: Widget
  let act: Act

  var body: some View {
    Button(action: { act.press() }) {
      words
        .foregroundStyle(color)
        .lineLimit(1)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel(Text(verbatim: widget.props["aria-label"] ?? label))
    .accessibilityRemoveTraits(.isButton)
    .accessibilityAddTraits(.isLink)
    .modifier(Hand())
  }

  private var label: String { widget.props["label"] ?? widget.text("url") }
  private var isTerm: Bool { widget.text("variant") == "term" }

  private var words: Text {
    let text = Text(verbatim: label)
    return isTerm ? text.underline(true, pattern: .dot) : text
  }

  private var color: Color {
    if isTerm { return Color.primary }
    #if os(macOS)
      return widget.has("visited") ? Color(nsColor: .systemPurple) : Color(nsColor: .linkColor)
    #else
      return widget.has("visited") ? Color(uiColor: .systemPurple) : Color(uiColor: .link)
    #endif
  }
}

/// The pointer is a hand above a link on a Mac.
private struct Hand: ViewModifier {
  func body(content: Content) -> some View {
    #if os(macOS)
      if #available(macOS 15, *) {
        content.pointerStyle(.link)
      } else {
        content
      }
    #else
      content
    #endif
  }
}
