// What is around the text of a field. The text daemon draws all that is in it, also the sign of a field to search in.

import SwiftUI

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

struct TextFrameWidget: View {
  let widget: Widget
  let height: CGFloat

  private var isMultiline: Bool { widget.has("multiline") }
  private var isSearch: Bool { widget.has("search") }
  private var isDisabled: Bool { widget.has("disabled") }
  private var isBubble: Bool { widget.text("variant") == "bubble" }
  private var isInline: Bool { widget.text("variant") == "inline" }

  private var isInvalid: Bool { widget.has("invalid") && !isDisabled }

  /// More than half of its height has both ends round.
  private static let round: CGFloat = 1000

  #if os(macOS)
    var body: some View {
      back.overlay {
        if isInvalid { RedEdge(radius: radius) }
        if widget.has("focused") && !isDisabled { FocusRing(radius: radius) }
      }
    }

    private var radius: CGFloat {
      if isMultiline { return 1 }
      if isInline { return 3 }
      return hasGlass && (isSearch || isBubble) ? TextFrameWidget.round : 5
    }

    @ViewBuilder private var back: some View {
      if isMultiline {
        AreaBezel()
      } else if isInline {
        RoundedRectangle(cornerRadius: radius).fill(Color(nsColor: .textBackgroundColor))
      } else if isBubble && hasGlass {
        GlassField()
      } else {
        FieldBezel(isSearch: isSearch, isDisabled: isDisabled, isLarge: height >= 28).id(isSearch)
      }
    }
  #else
    // One only sees from the caret which one has the focus.
    var body: some View {
      back
        .overlay { if isInvalid { RedEdge(radius: radius) } }
        .opacity(isDisabled ? 0.5 : 1)
    }

    @ViewBuilder private var back: some View {
      if isInline {
        fill(6)
      } else if isBubble && hasGlass {
        GlassField()
      } else if isSearch || isBubble {
        fill(hasGlass ? TextFrameWidget.round : 10)
      } else {
        FieldBezel()
      }
    }

    /// As in `back`. That of the field of UIKit is about 5.
    private var radius: CGFloat {
      if isInline { return 6 }
      if isBubble && hasGlass { return TextFrameWidget.round }
      return isSearch || isBubble ? (hasGlass ? TextFrameWidget.round : 10) : 5
    }

    private func fill(_ radius: CGFloat) -> some View {
      RoundedRectangle(cornerRadius: radius).fill(Color(uiColor: .tertiarySystemFill))
    }
  #endif
}

/// What is in the field isn't right.
private struct RedEdge: View {
  let radius: CGFloat

  var body: some View {
    RoundedRectangle(cornerRadius: radius).strokeBorder(Color.red, lineWidth: 1)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}

/// In a toolbar, on systems that have glass
private struct GlassField: View {
  var body: some View {
    #if compiler(>=6.2)
      if #available(macOS 26, iOS 26, *) {
        Color.clear.glassEffect(Glass.regular, in: Capsule())
      }
    #else
      EmptyView()
    #endif
  }
}

#if os(macOS)
  /// A field of AppKit without anything in it
  private struct FieldBezel: NSViewRepresentable {
    let isSearch: Bool
    let isDisabled: Bool
    let isLarge: Bool

    func makeNSView(context: Context) -> NSTextField {
      let field: NSTextField = isSearch ? NSSearchField() : NSTextField()
      if let cell = field.cell as? NSSearchFieldCell {
        cell.searchButtonCell = nil
        cell.cancelButtonCell = nil
      } else {
        field.isBezeled = true
        field.bezelStyle = .roundedBezel
        field.drawsBackground = true
        field.backgroundColor = .textBackgroundColor
      }
      field.placeholderString = ""
      field.isEditable = false
      field.isSelectable = false
      field.refusesFirstResponder = true
      field.focusRingType = .none
      field.setAccessibilityElement(false)
      return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {
      field.isEnabled = !isDisabled
      field.controlSize = isLarge ? .large : .regular
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSTextField, context: Context)
      -> CGSize?
    {
      proposal.replacingUnspecifiedDimensions()
    }
  }

  /// What is around a text with several lines
  private struct AreaBezel: NSViewRepresentable {
    func makeNSView(context: Context) -> NSScrollView {
      let area = NSScrollView()
      area.borderType = .bezelBorder
      area.drawsBackground = true
      area.backgroundColor = .textBackgroundColor
      area.setAccessibilityElement(false)
      return area
    }

    func updateNSView(_ area: NSScrollView, context: Context) {}

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context)
      -> CGSize?
    {
      proposal.replacingUnspecifiedDimensions()
    }
  }
#else
  /// A field of UIKit without anything in it
  private struct FieldBezel: UIViewRepresentable {
    func makeUIView(context: Context) -> UITextField {
      let field = UITextField()
      field.borderStyle = .roundedRect
      field.isUserInteractionEnabled = false
      field.isAccessibilityElement = false
      return field
    }

    func updateUIView(_ field: UITextField, context: Context) {}

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextField, context: Context)
      -> CGSize?
    {
      proposal.replacingUnspecifiedDimensions()
    }
  }
#endif
