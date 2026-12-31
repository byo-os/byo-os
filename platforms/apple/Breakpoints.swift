import SwiftUI

// Mirror the thresholds in system/compositor/src/style/breakpoint.rs.
// Keep only the last threshold reached so live resizing between thresholds
// doesn't publish invalidations to every native control in the window.
enum Breakpoints {
  static let window: [String: Int] = ["sm": 640, "md": 768, "lg": 1024, "xl": 1280, "2xl": 1536]
  static let container: [String: Int] = [
    "3xs": 256, "2xs": 288, "xs": 320, "sm": 384, "md": 448, "lg": 512,
    "xl": 576, "2xl": 672, "3xl": 768, "4xl": 896, "5xl": 1024, "6xl": 1152, "7xl": 1280,
  ]
  static let steps = Set(window.values).union(container.values).sorted()
  static func step(_ size: CGFloat) -> Int {
    steps.last { CGFloat($0) <= size + 0.01 } ?? 0
  }

  static func overrides(_ token: String, windowWidth: Int, containerWidth: Int) -> String? {
    guard let colon = token.firstIndex(of: ":") else { return nil }
    var prefix = token[..<colon]
    let local = prefix.first == "@"
    if local { prefix = prefix.dropFirst() }
    let upper = prefix.hasPrefix("max-")
    if upper { prefix = prefix.dropFirst(4) }
    guard let minWidth = (local ? container : window)[String(prefix)] else { return nil }
    let reached = (local ? containerWidth : windowWidth) >= minWidth
    return reached != upper ? String(token[token.index(after: colon)...]) : nil
  }
}

extension Node {
  var measuresWidth: Bool {
    kind == "app-window" || kind == "form-row" || classes.contains("@container")
      || classes.contains("@window")
  }
}
extension Host {
  func responsive(_ node: Node) -> Node {
    guard node["class"].contains(":") else { return node }
    var ancestor = node.parent
    var local: Int?
    var windowWidth = 0
    var seen = Set<String>()
    while let id = ancestor, seen.insert(id).inserted, let parent = nodes[id] {
      if local == nil && (parent.classes.contains("@container") || parent.kind == "form-row") {
        local = widthSteps[id] ?? 0
      }
      if parent.kind == "app-window" || parent.classes.contains("@window") {
        windowWidth = widthSteps[id] ?? 0
        break
      }
      ancestor = parent.parent
    }
    let overrides = node.classes.compactMap {
      Breakpoints.overrides($0, windowWidth: windowWidth, containerWidth: local ?? windowWidth)
    }
    guard !overrides.isEmpty || node["class"].contains("max-") else { return node }
    return Node(
      node.baseRecord, phone: phone, windowWidth: windowWidth, containerWidth: local ?? windowWidth,
      sharing: node.live)
  }
}

struct MeasureWidth: ViewModifier {
  @EnvironmentObject var host: Host
  let node: Node
  @ViewBuilder func body(content: Content) -> some View {
    if node.measuresWidth {
      content.onGeometryChange(
        for: Int.self, of: { Breakpoints.step($0.size.width) },
        action: { step in
          if host.nodes[node.id] != nil, host.widthSteps[node.id] != step {
            host.widthSteps[node.id] = step
          }
        })
    } else {
      content
    }
  }
}
