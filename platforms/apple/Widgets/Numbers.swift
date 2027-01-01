import SwiftUI

/// What is above a slider or a progress bar: what it is, and how much
private struct Heading: View {
  let label: String
  let detail: String

  var body: some View {
    if !label.isEmpty || !detail.isEmpty {
      HStack(alignment: .firstTextBaseline) {
        Text(verbatim: label)
        Spacer(minLength: 8)
        Text(verbatim: detail).foregroundStyle(.secondary).monospacedDigit()
      }
      .lineLimit(1)
      .accessibilityHidden(true)
    }
  }
}

struct SliderWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act
  @State private var isDragged = false

  private var bounds: ClosedRange<Double> {
    let least: Double = widget.number("min") ?? 0
    let most: Double = widget.number("max") ?? 100
    return least...max(most, least)
  }

  private var value: Double {
    let own: Double? = chosen.flatMap { Double($0) } ?? widget.number("value")
    return min(max(own ?? bounds.lowerBound, bounds.lowerBound), bounds.upperBound)
  }

  var body: some View {
    VStack(spacing: 4) {
      Heading(label: widget.text("label"), detail: widget.text("text"))
      slider
        .labelsHidden()
        .accessibilityLabel(Text(verbatim: widget.spoken))
        .accessibilityValue(Text(verbatim: widget.props["text"] ?? String(value)))
    }
  }

  private var binding: Binding<Double> {
    let now: Double = value
    return Binding<Double>(
      get: { now },
      set: { (new: Double) in
        guard new != now else { return }
        // A screen reader doesn't drag it.
        if isDragged { act.move(String(new)) } else { act.change("value", String(new)) }
      })
  }

  /// Letting go is the only `!change`.
  private func edit(_ isEditing: Bool) {
    isDragged = isEditing
    guard !isEditing, let item = act.item, item.isHeld, let last = item.chosen else { return }
    act.change("value", last)
  }

  /// Lines at even distances, and one at the mark
  private var ticks: [Double] {
    var all: [Double] = []
    let count = Int(min(widget.number("ticks") ?? 0, 100))
    if count > 1 {
      let step: Double = (bounds.upperBound - bounds.lowerBound) / Double(count - 1)
      all = (0..<count).map { bounds.lowerBound + step * Double($0) }
    }
    if let mark = widget.number("mark"), bounds.contains(mark), !all.contains(mark) {
      all.append(mark)
    }
    return all.sorted()
  }

  @ViewBuilder private var slider: some View {
    if bounds.upperBound <= bounds.lowerBound {
      Slider(value: Binding<Double>.constant(0)).disabled(true)
    } else {
      #if compiler(>=6.2)
        if #available(macOS 26, iOS 26, *) {
          marked
        } else {
          Slider(value: binding, in: bounds, onEditingChanged: edit)
        }
      #else
        Slider(value: binding, in: bounds, onEditingChanged: edit)
      #endif
    }
  }

  #if compiler(>=6.2)
    @available(macOS 26, iOS 26, *)
    private var marked: some View {
      let from: Double = min(
        max(widget.number("from") ?? bounds.lowerBound, bounds.lowerBound), bounds.upperBound)
      return Slider(
        value: binding, in: bounds, neutralValue: from, label: { EmptyView() },
        ticks: {
          SliderTickContentForEach(ticks, id: \.self) { (tick: Double) in SliderTick(tick) }
        }, onEditingChanged: edit)
    }
  #endif
}

struct StepperWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  var body: some View {
    let text: String = widget.text("text")
    HStack(spacing: 8) {
      if !text.isEmpty {
        Text(verbatim: text).monospacedDigit().lineLimit(1).accessibilityHidden(true)
      }
      Stepper(
        label: { Text(verbatim: widget.spoken) }, onIncrement: change(1), onDecrement: change(-1)
      )
      .labelsHidden()
      // Otherwise, it isn't in the middle of the row on iOS.
      .fixedSize()
      .accessibilityLabel(Text(verbatim: widget.spoken))
      .accessibilityValue(Text(verbatim: text.isEmpty ? String(value) : text))
    }
  }

  private var value: Double { chosen.flatMap { Double($0) } ?? widget.number("value") ?? 0 }

  /// Nothing if it is at its end already
  private func change(_ by: Double) -> (() -> Void)? {
    let step: Double = widget.number("step") ?? 1
    let now: Double = value
    var next: Double = now + by * (step > 0 ? step : 1)
    if let least = widget.number("min") { next = max(next, least) }
    if let most = widget.number("max") { next = min(next, most) }
    guard next != now else { return nil }
    return { act.change("value", String(next)) }
  }
}

struct ProgressWidget: View {
  let widget: Widget

  var body: some View {
    VStack(spacing: 4) {
      Heading(label: widget.text("label"), detail: widget.text("detail"))
      HStack(spacing: 6) {
        bar
          .tint(tint)
          .labelsHidden()
          .accessibilityLabel(Text(verbatim: widget.spoken))
        if let state = sign {
          Image(systemName: state).foregroundStyle(tint ?? Color.secondary).imageScale(.small)
            .accessibilityLabel(Text(verbatim: widget.text("state") == "error" ? "Error" : "Paused"))
        }
      }
    }
  }

  @ViewBuilder private var bar: some View {
    if let value = widget.number("value") {
      ProgressView(value: min(max(value, 0), 1)).progressViewStyle(.linear)
    } else {
      #if os(macOS)
        ProgressView().progressViewStyle(.linear)
      #else
        // iOS has no bar that shows this.
        ProgressView().progressViewStyle(.circular)
      #endif
    }
  }

  private var tint: Color? {
    switch widget.text("state") {
    case "error": return Color.red
    case "paused": return Color.secondary
    default: return nil
    }
  }

  private var sign: String? {
    switch widget.text("state") {
    case "error": return "exclamationmark.circle.fill"
    case "paused": return "pause.circle.fill"
    default: return nil
    }
  }
}
