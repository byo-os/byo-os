import SwiftUI

/// Only animate changes explicitly requested by a controller. Taffy owns the
/// destination frames. SwiftUI interpolates between the two placements.
struct Motion {
  struct Timing: Equatable {
    var duration: Double
    var curve: String
    var delay: Double
    var animation: Animation {
      let base: Animation
      switch curve {
      case "linear": base = .linear(duration: duration)
      case "ease-in": base = .easeIn(duration: duration)
      case "ease-out": base = .easeOut(duration: duration)
      default: base = .easeInOut(duration: duration)
      }
      return base.delay(delay)
    }
  }

  var timings: [String: Timing] = [:]
  init(_ description: String) {
    func seconds(_ raw: Substring) -> Double? {
      let ms = raw.hasSuffix("ms")
      guard raw.hasSuffix("s"), let n = Double(raw.dropLast(ms ? 2 : 1)), n.isFinite, n >= 0 else {
        return nil
      }
      return ms ? n / 1000 : n
    }
    for part in description.split(separator: ",") {
      let fields = part.split(whereSeparator: { $0.isWhitespace })
      guard fields.count >= 2, let duration = seconds(fields[1]), duration > 0 else { continue }
      let curve = fields.count > 2 ? String(fields[2]) : "ease-in-out"
      let delay = fields.count > 3 ? seconds(fields[3]) ?? 0 : 0
      timings[String(fields[0])] = Timing(duration: duration, curve: curve, delay: delay)
    }
  }

  func animation(_ property: String) -> Animation? {
    (timings[property] ?? timings["all"])?.animation
  }

  static let axes = ["left", "top", "right", "bottom", "width", "height"]
  struct Geometry {
    var key: [String] = []
    var animation: Animation?
    init(_ children: [Node], reduce: Bool) {
      guard !reduce else { return }
      for child in children where !child["transition"].isEmpty {
        let motion = Motion(child["transition"])
        let axes = Motion.axes.filter { motion.timings[$0] != nil || motion.timings["all"] != nil }
        guard let first = axes.first else { continue }
        if animation == nil { animation = motion.animation(first) }
        key.append(child.id)
        for axis in axes {
          key.append(child[axis])
          let name = axis == "width" ? "w" : axis == "height" ? "h" : axis
          key.append(child.classes.first { $0.hasPrefix(name + "-") } ?? "")
        }
      }
    }
  }

  func transition(_ node: Node) -> AnyTransition {
    guard let opacity = animation("opacity") else { return .identity }
    func fade(_ style: String) -> AnyTransition {
      style.split(separator: " ").contains("opacity-0") ? .opacity.animation(opacity) : .identity
    }
    return .asymmetric(insertion: fade(node["enter"]), removal: fade(node["exit"]))
  }
}
