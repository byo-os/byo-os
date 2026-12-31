import SwiftUI

extension Node {
  var progressFraction: Double? {
    guard !has("indeterminate"), let value = Double(self["value"]), value.isFinite else {
      return nil
    }
    let maximum = number("max", 1)
    return min(1, max(0, value / (maximum > 0 ? maximum : 1)))
  }
}

private struct TaskProgress: View {
  let n: Node
  var body: some View {
    let status = n["state"]
    let stopped = status == "error" || status == "paused"
    let tint: Color? = status == "error" ? .red : status == "paused" ? .secondary : nil
    let fraction = n.progressFraction
    VStack(alignment: .leading, spacing: 4) {
      if !n["label"].isEmpty || !n["detail"].isEmpty {
        HStack(spacing: 8) {
          if !n["label"].isEmpty { Text(verbatim: n["label"]).lineLimit(1) }
          if !n["detail"].isEmpty {
            Spacer(minLength: 0)
            Text(verbatim: n["detail"]).foregroundStyle(.secondary).monospacedDigit().lineLimit(1)
          }
        }.font(.subheadline)
      }
      HStack(spacing: 6) {
        if stopped {
          Image(systemName: status == "paused" ? "pause.circle" : "exclamationmark.circle")
            .font(.caption).foregroundStyle(tint ?? .secondary)
            .accessibilityLabel(status == "paused" ? "Paused" : "Error")
        }
        if let fraction {
          ProgressView(value: fraction).progressViewStyle(.linear).tint(tint)
        } else if !stopped {
          ProgressView().controlSize(.small)
        }
      }
    }.accessibilityElement(children: .combine)
  }
}

struct NumberRange {
  let bounds: ClosedRange<Double>
  let slider: Bool
  let step: Double
  let mark: Double?
  let origin: Double?
  let initial: Double
  let ticks: [Double]

  init(_ n: Node) {
    let slider = n.kind == "slider"
    self.slider = slider
    let low = n.number("min", slider ? 0 : -Double.greatestFiniteMagnitude)
    let high = max(low, n.number("max", slider ? 100 : Double.greatestFiniteMagnitude))
    let range = low...high
    bounds = range
    let increment = n.number("step", 1)
    step = slider || increment > 0 ? increment : 1
    let start = slider ? low / 2 + high / 2 : n.number("min")
    let value = Double(n.initialText) ?? start
    initial = value.isFinite ? min(high, max(low, value)) : start
    origin = Double(n["from"]).flatMap { range.contains($0) ? $0 : nil }
    let recommended = Double(n["mark"]).flatMap { slider && range.contains($0) ? $0 : nil }
    mark = recommended
    let count = n.number("ticks", increment > 0 ? (high - low) / increment + 1 : 0).rounded()
    var points = Set<Double>()
    if slider, (2...21).contains(count), (high - low).isFinite {
      for index in 0..<Int(count) {
        points.insert(low + (high - low) * (Double(index) / (count - 1)))
      }
    }
    if let recommended { points.insert(recommended) }
    ticks = points.sorted()
  }

  func clamp(_ value: Double) -> Double {
    min(bounds.upperBound, max(bounds.lowerBound, value))
  }
  func drag(_ raw: Double) -> Double {
    let span = bounds.upperBound - bounds.lowerBound
    if let mark, abs(mark - raw) <= span * 0.025 { return mark }
    return snapped(raw)
  }
  private func snapped(_ raw: Double) -> Double {
    guard step > 0 else { return clamp(raw) }
    let value = bounds.lowerBound + ((clamp(raw) - bounds.lowerBound) / step).rounded() * step
    return clamp(abs(value) < 1e6 ? (value * 1e9).rounded() / 1e9 : value)
  }
  func moved(_ value: Double, by steps: Double) -> Double {
    let distance = step > 0 ? step : (bounds.upperBound - bounds.lowerBound) / 100
    let new = clamp(value + steps * distance)
    if let mark, min(value, new) < mark && mark < max(value, new) { return mark }
    return slider ? snapped(new) : new
  }
}

struct Numeric: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var pending: Double?
  @State private var dragging = false

  var body: some View {
    if n.kind == "progress-bar" {
      TaskProgress(n: n)
    } else {
      let scale = NumberRange(n)
      let value = scale.clamp(pending ?? n.live?.committed ?? scale.initial)
      let text = value.formatted(.number.precision(.fractionLength(0...9))) + n["unit"]
      Group {
        if n.kind == "stepper" {
          HStack(spacing: 8) {
            if !n.has("plain") {
              Text(verbatim: text).monospacedDigit().lineLimit(1).accessibilityHidden(true)
            }
            Stepper(onIncrement: action(scale, value, 1), onDecrement: action(scale, value, -1)) {
              Text(verbatim: n.spokenTitle)
            }.labelsHidden().accessibilityValue(Text(verbatim: text))
          }.fixedSize(horizontal: true, vertical: false)
        } else {
          VStack(spacing: 0) {
            if !n.has("plain") && !n["label"].isEmpty {
              HStack {
                Text(verbatim: n["label"])
                Spacer(minLength: 4)
                Text(verbatim: text).monospacedDigit().foregroundStyle(.secondary)
              }.accessibilityHidden(true)
            }
            slider(scale, value)
              .accessibilityLabel(Text(verbatim: n.spokenTitle))
              .accessibilityValue(Text(verbatim: text))
          }
        }
      }
      .disabled(scale.bounds.lowerBound == scale.bounds.upperBound)
      .onKeyPress(phases: [.down, .repeat]) { key in
        guard key.modifiers.intersection([.command, .control, .option]).isEmpty else {
          return .ignored
        }
        let target: Double
        switch key.key {
        case .upArrow, .rightArrow: target = scale.moved(value, by: 1)
        case .downArrow, .leftArrow: target = scale.moved(value, by: -1)
        case .pageUp: target = scale.moved(value, by: 10)
        case .pageDown: target = scale.moved(value, by: -10)
        case .home where !n["min"].isEmpty || n.kind == "slider": target = scale.bounds.lowerBound
        case .end where !n["max"].isEmpty || n.kind == "slider": target = scale.bounds.upperBound
        default: return .ignored
        }
        if value != target { commit(target) }
        return .handled
      }
    }
  }
  private func action(_ scale: NumberRange, _ value: Double, _ delta: Double) -> (() -> Void)? {
    guard scale.moved(value, by: delta) != value else { return nil }
    return {
      let current = n.live?.committed ?? value
      let next = scale.moved(current, by: delta)
      if next != current { commit(next) }
    }
  }
  private func commit(_ value: Double) {
    if n.kind == "slider" { host.control(n, 2, String(value)) }
    host.control(n, 3, String(value))
  }
  private func editing(_ active: Bool) {
    dragging = active
    if !active, let change = pending {
      host.control(n, 3, String(change))
      pending = nil
    }
  }
  @ViewBuilder private func slider(_ scale: NumberRange, _ value: Double) -> some View {
    let span = scale.bounds.upperBound - scale.bounds.lowerBound
    if span <= 0 || !span.isFinite {
      Slider(value: .constant(0.0)).disabled(true)
    } else {
      let binding = Binding<Double>(
        get: { value },
        set: { raw in
          let next = scale.drag(raw)
          guard next != (pending ?? value) else { return }
          if dragging {
            pending = next
            host.control(n, 2, String(next))
          } else {
            commit(next)
          }
        })
      if #available(iOS 26, macOS 26, *) {
        Slider(
          value: binding, in: scale.bounds, neutralValue: scale.origin, label: { EmptyView() },
          ticks: {
            SliderTickContentForEach(scale.ticks, id: \.self) { tick in SliderTick(tick) }
          }, onEditingChanged: editing)
      } else {
        Slider(value: binding, in: scale.bounds, onEditingChanged: editing)
      }
    }
  }
}
