import SwiftUI

struct ButtonWidget: View {
  let widget: Widget
  let act: Act

  var body: some View {
    styled
      // Return comes from the engine. This only says what it looks like.
      .keyboardShortcut(shortcut)
      .brightness(widget.has("pressed") ? -0.12 : 0)
      .accessibilityLabel(Text(verbatim: widget.spoken))
  }

  private var shortcut: KeyboardShortcut? {
    #if os(macOS)
      return widget.has("default") ? KeyboardShortcut.defaultAction : nil
    #else
      return nil
    #endif
  }

  @ViewBuilder private var styled: some View {
    if widget.has("toolbar") || widget.text("variant") == "bubble" {
      BubbleButton(widget: widget, height: height, press: { act.press() })
    } else {
      ordinary
    }
  }

  @ViewBuilder private var ordinary: some View {
    #if os(macOS)
      if let height = height {
        let isPrimary: Bool = widget.text("variant") == "primary" || widget.has("default")
        if widget.hasDrawnIcon {
          button.buttonStyle(
            TallButtonStyle(
              height: height, isPrimary: isPrimary, isDanger: widget.text("variant") == "danger"))
        } else {
          TallButton(
            widget: widget, height: height, isPrimary: isPrimary, press: { act.press() })
        }
      } else {
        usual
      }
    #else
      usual
    #endif
  }

  /// Only if it is higher than those of the system
  private var height: CGFloat? { widget.tallness(act.item) }

  @ViewBuilder private var usual: some View {
    switch widget.text("variant") {
    case "primary": button.buttonStyle(.borderedProminent)
    case "plain": button.buttonStyle(.borderless)
    default: button.buttonStyle(.bordered)
    }
  }

  private var button: some View {
    let role: ButtonRole? = widget.text("variant") == "danger" ? .destructive : nil
    return Button(role: role, action: { act.press() }) {
      caption
        .lineLimit(1)
        .modifier(TallLabel(height: height))
        .frame(maxWidth: .infinity, maxHeight: fillsHeight ? CGFloat.infinity : nil)
        .contentShape(Rectangle())
    }
  }

  /// On iOS, all buttons are as high as what is in them. On a Mac, those of the system have their own height.
  private var fillsHeight: Bool {
    guard act.item != nil else { return false }
    #if os(macOS)
      return height != nil
    #else
      return true
    #endif
  }

  @ViewBuilder private var caption: some View {
    let label: String = widget.text("label")
    if widget.hasDrawnIcon {
      IconSpace(widget: widget)
    } else if let name = symbol(widget.text("icon")) {
      if label.isEmpty {
        Image(systemName: name)
      } else {
        Label(title: { Text(verbatim: label) }, icon: { Image(systemName: name) })
          .labelStyle(.titleAndIcon)
      }
    } else {
      Text(verbatim: widget.props["label"] ?? widget.spoken)
    }
  }
}

extension Widget {
  /// How high a button is, if our layout has made it clearly higher than those of the system, such as the keys of a calculator
  @MainActor func tallness(_ item: Item?) -> CGFloat? {
    guard let item = item, name == "button", !has("toolbar"),
      text("variant") != "plain"
    else { return nil }
    let natural: CGFloat = item.session?.natural(self)?.height ?? usualHeight
    let height: CGFloat = item.rect.height
    return height > natural + 3 ? height : nil
  }

  private var usualHeight: CGFloat {
    #if os(macOS)
      switch text("size") {
      case "sm": return 20
      case "lg": return 30
      case "xl": return 36
      default: return 24
      }
    #else
      switch text("size") {
      case "sm": return 28
      case "lg", "xl": return 50
      default: return 35
      }
    #endif
  }
}

/// Larger letters in a high button
struct TallLabel: ViewModifier {
  let height: CGFloat?

  #if os(macOS)
    private static let least: CGFloat = 13
    private static let most: CGFloat = 24
  #else
    private static let least: CGFloat = 17
    private static let most: CGFloat = 28
  #endif

  static func size(_ height: CGFloat) -> CGFloat { min(max(height * 0.36, least), most) }

  func body(content: Content) -> some View {
    let size: CGFloat = TallLabel.size(height ?? 0)
    // The usual one follows the text size that people have chosen.
    if size > TallLabel.least {
      content.font(.system(size: size)).minimumScaleFactor(0.5)
    } else {
      content
    }
  }
}

/// A checkbox or a switch. iOS has only the latter, so a checkbox is one there, too, as in its own settings.
struct ToggleWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  var body: some View {
    let label: String = widget.text("label")
    if label.isEmpty {
      toggle.labelsHidden()
    } else {
      toggle
    }
  }

  private var isMixed: Bool { chosen == nil && widget.has("mixed") }

  private var isOn: Binding<Bool> {
    let now: Bool = chosen.map { $0 == "true" } ?? widget.has("checked")
    return Binding<Bool>(
      get: { now },
      set: { (new: Bool) in act.change("checked", new ? "true" : "false") })
  }

  /// The system shows two that differ as mixed. Only the first one tells the app.
  private var sources: [Binding<Bool>] {
    guard isMixed else { return [isOn] }
    let first = Binding<Bool>(get: { false }, set: { (_: Bool) in act.change("checked", "true") })
    return [first, Binding<Bool>.constant(true)]
  }

  private var caption: some View {
    Text(verbatim: widget.text("label")).accessibilityLabel(Text(verbatim: widget.spoken))
  }

  @ViewBuilder private var toggle: some View {
    #if os(macOS)
      if widget.name == "checkbox" {
        Toggle(sources: sources, isOn: \.self) { caption }.toggleStyle(.checkbox)
      } else {
        Toggle(isOn: isOn) { caption }.toggleStyle(.switch)
      }
    #else
      Toggle(isOn: isOn) {
        HStack {
          caption
          if isMixed { Image(systemName: "minus.square").accessibilityLabel(Text(verbatim: Words.mixed)) }
        }
      }
      .toggleStyle(.switch)
    #endif
  }
}
