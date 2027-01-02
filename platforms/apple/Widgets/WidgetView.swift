// A control of SwiftUI for each widget. What it looks like is up to the system.

import SwiftUI

/// One in a window, as large as the engine says
struct WidgetView: View {
  let item: Item
  let widget: Widget

  var body: some View {
    let isField: Bool = widget.name == "text-frame"
    let hasRing: Bool = !isField && (widget.hasFocus || widget.has("focused"))
    WidgetBody(widget: widget, chosen: item.chosen, act: Act(item: item))
      .help(Text(verbatim: widget.text("tooltip")))
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
      .overlay { if hasRing { FocusRing(radius: radius) } }
      .environment(\.layoutDirection, widget.has("rtl") ? .rightToLeft : .leftToRight)
  }

  /// That of a button which isn't one of the system
  private var radius: CGFloat? {
    #if os(macOS)
      let isBubble: Bool = widget.text("variant") == "bubble"
      return widget.tallness(item).map { isBubble ? $0 / 2 : TallButtonStyle.radius($0) }
    #else
      return nil
    #endif
  }

  private var alignment: Alignment {
    switch widget.name {
    case "checkbox", "switch", "radio-group", "spinner", "hyperlink": return .leading
    default: return .center
    }
  }
}

struct WidgetBody: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  var body: some View {
    control
      .controlSize(widget.controlSize)
      .disabled(widget.has("disabled"))
      // The engine has the focus, and says where to show it.
      .focusEffectDisabled()
  }

  @ViewBuilder private var control: some View {
    switch widget.name {
    case "button": ButtonWidget(widget: widget, act: act)
    case "checkbox", "switch": ToggleWidget(widget: widget, chosen: chosen, act: act)
    case "radio-group": RadioWidget(widget: widget, chosen: chosen, act: act)
    case "segmented": SegmentedWidget(widget: widget, chosen: chosen, act: act)
    case "select": SelectWidget(widget: widget, chosen: chosen, act: act)
    case "slider": SliderWidget(widget: widget, chosen: chosen, act: act)
    case "stepper": StepperWidget(widget: widget, chosen: chosen, act: act)
    case "progress-bar": ProgressWidget(widget: widget)
    case "spinner": SpinnerWidget(widget: widget)
    case "hyperlink": LinkWidget(widget: widget, act: act)
    #if os(iOS)
      case "video": VideoWidget(widget: widget)
      case "web": WebWidget(widget: widget, act: act)
    #endif
    #if os(macOS)
      case "help-button": HelpWidget(widget: widget, act: act)
      case "dial": DialWidget(widget: widget, chosen: chosen, act: act)
    #endif
    case "text-frame": TextFrameWidget(widget: widget, height: act.item?.rect.height ?? 0)
    default: EmptyView()
    }
  }
}

/// In the color that the system has for it
struct FocusRing: View {
  /// Of what it is around, if that isn't the usual one
  var radius: CGFloat? = nil

  var body: some View {
    #if os(macOS)
      let color = Color(nsColor: .keyboardFocusIndicatorColor)
      let usual: CGFloat = 7
    #else
      let color = Color.accentColor
      let usual: CGFloat = 12
    #endif
    RoundedRectangle(cornerRadius: radius.map { $0 + 2 } ?? usual)
      .stroke(color, lineWidth: 3)
      .padding(-2)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}

/// Whether the system has glass, and rounder controls with it. They are only there with an SDK that knows them, too.
var hasGlass: Bool {
  #if compiler(>=6.2)
    if #available(macOS 26, iOS 26, *) { return true }
  #endif
  return false
}
