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
        // SwiftUI doesn't hear about it if it has another size from now on.
        .id(widget.text("size"))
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

/// For AppKit, one is a full circle that begins at the top. Here, it is as on a stereo: it goes from the lower left over the top
/// to the lower right, so the middle is at the top. Only one that goes around is a full circle here, too.
private final class RoundSlider: NSSlider {
  var isEndless = false
  private var start: Double { isEndless ? 0 : 0.625 }
  private var sweep: Double { isEndless ? 1 : 0.75 }

  private(set) var isDragged = false
  var onEnd: () -> Void = {}
  /// With the keyboard or a screen reader, to this value
  var onStep: (Double) -> Void = { _ in }
  var least: Double = 0
  var most: Double = 100
  var step: Double = 1

  /// Between `least` and `most`
  var turned: Double {
    get {
      let from: Double = doubleValue - start + 1
      let part: Double = from.truncatingRemainder(dividingBy: 1) / sweep
      // Below, where nothing is, the closer end counts.
      let half: Double = (1 + 1 / sweep) / 2
      let at: Double = part <= 1 ? part : part < half ? 1 : 0
      return least + at * (most - least)
    }
    set {
      let value: Double = min(max(newValue, least), most)
      let part: Double = most > least ? (value - least) / (most - least) : 0
      let at: Double = start + part * sweep
      doubleValue = at.truncatingRemainder(dividingBy: 1)
    }
  }

  private func go(_ steps: Double) {
    guard isEnabled else { return }
    var next: Double = turned + steps * step
    if isEndless, next > most { next -= most - least }
    if isEndless, next < least { next += most - least }
    turned = next
    onStep(turned)
  }

  override func keyDown(with event: NSEvent) {
    switch event.specialKey {
    case .upArrow?, .rightArrow?: go(1)
    case .downArrow?, .leftArrow?: go(-1)
    default: super.keyDown(with: event)
    }
  }

  override func accessibilityValue() -> Any? { NSNumber(value: turned) }
  override func accessibilityMinValue() -> Any? { NSNumber(value: least) }
  override func accessibilityMaxValue() -> Any? { NSNumber(value: most) }

  override func accessibilityPerformIncrement() -> Bool {
    go(1)
    return true
  }

  override func accessibilityPerformDecrement() -> Bool {
    go(-1)
    return true
  }

  /// AppKit follows the pointer in here until someone lets go.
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

    @objc func turned(_ sender: NSSlider) {
      guard let slider = sender as? RoundSlider else { return }
      let now: Double = slider.turned
      // It doesn't go further than its ends.
      slider.turned = now
      if slider.isDragged { act.move(String(now)) } else { step(now) }
    }

    func step(_ value: Double) { act.change("value", String(value)) }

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
    slider.onStep = { [weak coordinator] value in coordinator?.step(value) }
    slider.minValue = 0
    slider.maxValue = 1
    return slider
  }

  func updateNSView(_ slider: RoundSlider, context: Context) {
    context.coordinator.act = act
    let least: Double = widget.number("min") ?? 0
    let most: Double = max(widget.number("max") ?? 100, least)
    slider.isEndless = widget.has("endless")
    slider.least = least
    slider.most = most
    let step: Double = widget.number("step") ?? 0
    slider.step = step > 0 ? step : (most - least) / 20
    slider.isEnabled = !widget.has("disabled") && most > least
    slider.controlSize = size
    slider.setAccessibilityLabel(widget.spoken)
    slider.setAccessibilityValueDescription(widget.props["text"])
    // While someone turns it, it is where the pointer is.
    guard !slider.isDragged else { return }
    let value: Double = chosen.flatMap { Double($0) } ?? widget.number("value") ?? least
    slider.turned = value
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
