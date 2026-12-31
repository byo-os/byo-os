// A control of SwiftUI for each widget. What it looks like is up to the system.

import SwiftUI

/// One in a window, as large as the engine says
struct WidgetView: View {
  let item: Item
  let widget: Widget

  var body: some View {
    let hasRing: Bool = widget.hasFocus || widget.has("focused")
    WidgetBody(widget: widget, chosen: item.chosen, act: Act(item: item))
      .help(Text(verbatim: widget.text("tooltip")))
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
      .overlay { if hasRing { FocusRing() } }
  }

  private var alignment: Alignment {
    switch widget.name {
    case "checkbox", "switch", "radio-group": return .leading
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
    default: EmptyView()
    }
  }
}

/// In the color that the system has for it
struct FocusRing: View {
  var body: some View {
    #if os(macOS)
      let color = Color(nsColor: .keyboardFocusIndicatorColor)
      let radius: CGFloat = 7
    #else
      let color = Color.accentColor
      let radius: CGFloat = 12
    #endif
    RoundedRectangle(cornerRadius: radius)
      .stroke(color, lineWidth: 3)
      .padding(-2)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}
