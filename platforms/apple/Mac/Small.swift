// `help-button` and `dial`, which only AppKit has

import AppKit
import SwiftUI

/// The round button with a question mark
struct HelpWidget: NSViewRepresentable {
  let widget: Widget
  let act: Act

  @MainActor final class Coordinator: NSObject {
    var onPress: () -> Void = {}
    @objc func press(_: NSButton) { onPress() }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> NSButton {
    let button = NSButton(
      title: "", target: context.coordinator, action: #selector(Coordinator.press(_:)))
    button.bezelStyle = .helpButton
    return button
  }

  func updateNSView(_ button: NSButton, context: Context) {
    context.coordinator.onPress = { act.press() }
    button.isEnabled = !widget.has("disabled")
    button.isHighlighted = widget.has("pressed")
    button.setAccessibilityLabel(widget.spoken)
  }

  func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSButton, context: Context) -> CGSize? {
    nsView.intrinsicContentSize
  }
}

/// A round slider, with its label above and its value below
struct DialWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  var body: some View {
    VStack(spacing: 2) {
      line(widget.text("label"), Color.primary)
      Knob(widget: widget, chosen: chosen, act: act).fixedSize()
      line(widget.text("text"), Color.secondary)
    }
  }

  @ViewBuilder private func line(_ text: String, _ color: Color) -> some View {
    if !text.isEmpty {
      Text(verbatim: text).monospacedDigit().foregroundStyle(color).lineLimit(1)
        .accessibilityHidden(true)
    }
  }
}

/// AppKit follows the pointer in here until someone lets go.
private final class RoundSlider: NSSlider {
  private(set) var isDragged = false
  var onEnd: () -> Void = {}

  override func mouseDown(with event: NSEvent) {
    isDragged = true
    super.mouseDown(with: event)
    isDragged = false
    onEnd()
  }
}

private struct Knob: NSViewRepresentable {
  let widget: Widget
  let chosen: String?
  let act: Act

  @MainActor final class Coordinator: NSObject {
    var act = Act(item: nil)

    @objc func turned(_ slider: NSSlider) {
      let value = String(slider.doubleValue)
      // A screen reader doesn't drag it.
      let isDragged: Bool = (slider as? RoundSlider)?.isDragged ?? false
      if isDragged { act.move(value) } else { act.change("value", value) }
    }

    /// Letting go is the only `!change`.
    func end() {
      guard let item = act.item, item.isHeld, let last = item.chosen else { return }
      act.change("value", last)
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> RoundSlider {
    let slider = RoundSlider()
    slider.sliderType = .circular
    slider.isContinuous = true
    slider.target = context.coordinator
    slider.action = #selector(Coordinator.turned(_:))
    let coordinator: Coordinator = context.coordinator
    slider.onEnd = { [weak coordinator] in coordinator?.end() }
    return slider
  }

  func updateNSView(_ slider: RoundSlider, context: Context) {
    context.coordinator.act = act
    let least: Double = widget.number("min") ?? 0
    let most: Double = max(widget.number("max") ?? 100, least)
    slider.minValue = least
    slider.maxValue = most
    slider.isEnabled = !widget.has("disabled") && most > least
    slider.controlSize = size
    slider.numberOfTickMarks = Int(min(max(widget.number("ticks") ?? 0, 0), 100))
    slider.setAccessibilityLabel(widget.spoken)
    slider.setAccessibilityValueDescription(widget.props["text"])
    // While someone turns it, it is where the pointer is.
    guard !slider.isDragged else { return }
    let value: Double = chosen.flatMap { Double($0) } ?? widget.number("value") ?? least
    slider.doubleValue = min(max(value, least), most)
  }

  private var size: NSControl.ControlSize {
    switch widget.text("size") {
    case "sm": return .small
    case "lg", "xl": return .large
    default: return .regular
    }
  }

  func sizeThatFits(_ proposal: ProposedViewSize, nsView: RoundSlider, context: Context)
    -> CGSize?
  {
    nsView.intrinsicContentSize
  }
}
