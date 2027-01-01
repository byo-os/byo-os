// Buttons that are above what is behind them, and those in toolbars that aren't at the edge of a window. They are of glass if the
// system has any, and of the closest material otherwise.

import SwiftUI

struct BubbleButton: View {
  let widget: Widget
  /// How high it is, if our layout has made it clearly larger than those of the system, such as the keys of a calculator
  var height: CGFloat? = nil
  let press: () -> Void

  #if os(macOS)
    private static let side: CGFloat = 28
  #else
    private static let side: CGFloat = 44
  #endif

  private var isInGroup: Bool { widget.props["spot"] != nil }
  private var isSolid: Bool { widget.has("solid") }
  private var isAccent: Bool { widget.text("tone") == "accent" }
  /// In a toolbar, one only sees the icon.
  private var hidesLabel: Bool { widget.has("toolbar") || widget.text("label").isEmpty }
  private var icon: String? { symbol(widget.text("icon")) }
  private var isRound: Bool {
    (icon != nil || widget.hasDrawnIcon) && hidesLabel && !widget.has("caption") && !fills
  }
  private var fills: Bool { height != nil }

  var body: some View {
    if isInGroup {
      // The group has the glass.
      button(isPadded: true).buttonStyle(.borderless)
    } else {
      #if compiler(>=6.2)
        if #available(macOS 26, iOS 26, *) { glass } else { material }
      #else
        material
      #endif
    }
  }

  private func button(isPadded: Bool) -> some View {
    let side: CGFloat? = isPadded ? BubbleButton.side : nil
    let role: ButtonRole? = widget.text("tone") == "danger" ? .destructive : nil
    return Button(role: role, action: press) {
      content
        .foregroundStyle(color)
        .modifier(TallLabel(height: height))
        .padding(.horizontal, isPadded && !isRound && !fills ? 10 : 0)
        .frame(minWidth: side, minHeight: side)
        // Buttons are as large as what is in them, so that has to fill the place.
        .frame(maxWidth: fills ? CGFloat.infinity : nil, maxHeight: fills ? CGFloat.infinity : nil)
        .contentShape(Rectangle())
    }
    .help(Text(verbatim: widget.hint))
    .accessibilityAddTraits(widget.has("selected") ? .isSelected : [])
  }

  private var color: AnyShapeStyle {
    if isAccent && !isInGroup { return AnyShapeStyle(Color.white) }
    if widget.text("tone") == "danger" { return AnyShapeStyle(Color.red) }
    if widget.has("selected") || isAccent { return AnyShapeStyle(Color.accentColor) }
    return AnyShapeStyle(widget.text("tone") == "quiet" ? Color.secondary : Color.primary)
  }

  @ViewBuilder private var content: some View {
    let label: String = widget.text("label")
    if widget.hasDrawnIcon {
      if widget.has("caption") {
        VStack(spacing: 2) {
          IconSpace(widget: widget)
          Text(verbatim: label).font(.caption2).lineLimit(1)
        }
      } else {
        IconSpace(widget: widget)
      }
    } else if let name = icon {
      if widget.has("caption") {
        VStack(spacing: 2) {
          Image(systemName: name)
          Text(verbatim: label).font(.caption2).lineLimit(1)
        }
      } else if hidesLabel {
        Image(systemName: name)
      } else {
        Label(title: { Text(verbatim: label) }, icon: { Image(systemName: name) })
          .labelStyle(.titleAndIcon)
          .lineLimit(1)
      }
    } else {
      Text(verbatim: label.isEmpty ? widget.spoken : label).lineLimit(1)
    }
  }

  @ViewBuilder private var material: some View {
    #if os(macOS)
      // Without glass, those of AppKit have a few heights, and get no higher.
      if fills {
        button(isPadded: false).buttonStyle(LargeBubbleStyle(isAccent: isAccent))
      } else {
        usual
      }
    #else
      usual
    #endif
  }

  @ViewBuilder private var usual: some View {
    if isAccent {
      button(isPadded: false)
        .buttonStyle(.borderedProminent)
        .buttonBorderShape(isRound ? .circle : .capsule)
    } else if widget.has("toolbar") && !isSolid {
      button(isPadded: false)
        .buttonStyle(.bordered)
        .buttonBorderShape(isRound ? .circle : .capsule)
    } else {
      button(isPadded: true)
        .buttonStyle(.plain)
        .background(isSolid ? Material.thick : Material.regular, in: Capsule())
    }
  }

  #if compiler(>=6.2)
    @available(macOS 26, iOS 26, *)
    @ViewBuilder private var glass: some View {
      if isAccent {
        button(isPadded: false)
          .buttonStyle(.glassProminent)
          .buttonBorderShape(isRound ? .circle : .capsule)
      } else if isSolid {
        button(isPadded: true)
          .buttonStyle(.plain)
          .glassEffect(Glass.regular.tint(solidTint).interactive(), in: Capsule())
      } else {
        button(isPadded: false)
          .buttonStyle(.glass)
          .buttonBorderShape(isRound ? .circle : .capsule)
      }
    }
  #endif
}

#if os(macOS)
  private struct LargeBubbleStyle: ButtonStyle {
    let isAccent: Bool
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
      let back: Color = isAccent ? Color.accentColor : Color.primary.opacity(0.08)
      let held: Color = isAccent ? Color.black.opacity(0.15) : Color.primary.opacity(0.1)
      return configuration.label
        .background(back, in: Capsule())
        .overlay { Capsule().fill(configuration.isPressed ? held : Color.clear) }
        .opacity(isEnabled ? 1 : 0.5)
    }
  }
#endif

/// Most of what is behind it can't be seen through this.
private var solidTint: Color {
  #if os(macOS)
    return Color(nsColor: .windowBackgroundColor).opacity(0.8)
  #else
    return Color(uiColor: .systemBackground).opacity(0.8)
  #endif
}

/// What the buttons of a group are on
struct GroupBack: View {
  let item: Item
  let widget: Widget

  var body: some View {
    back
      .overlay(alignment: .topLeading) { if widget.has("separators") { lines } }
      .opacity(widget.has("disabled") ? 0.5 : 1)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }

  private var lines: some View {
    let places: [CGFloat] = item.buttons.dropFirst().map { $0.rect.minX }
    return ForEach(places, id: \.self) { (x: CGFloat) in
      Divider()
        .frame(height: item.rect.height / 2)
        .offset(x: x, y: item.rect.height / 4)
    }
  }

  @ViewBuilder private var back: some View {
    let isSolid: Bool = widget.has("solid")
    #if compiler(>=6.2)
      if #available(macOS 26, iOS 26, *) {
        Color.clear.glassEffect(
          isSolid ? Glass.regular.tint(solidTint) : Glass.regular, in: Capsule())
      } else {
        Capsule().fill(isSolid ? Material.thick : Material.regular)
      }
    #else
      Capsule().fill(isSolid ? Material.thick : Material.regular)
    #endif
  }
}

/// Glass can't show other glass, so what is next to each other is drawn in one go.
struct GlassTogether: ViewModifier {
  let isOn: Bool

  func body(content: Content) -> some View {
    #if compiler(>=6.2)
      if #available(macOS 26, iOS 26, *) {
        if isOn { GlassEffectContainer(spacing: 0) { content } } else { content }
      } else {
        content
      }
    #else
      content
    #endif
  }
}
