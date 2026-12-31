import SwiftUI

extension Node {
  // Resolve variants before both Taffy sizing and SwiftUI placement. A
  // phone width must replace the desktop width in both representations.
  static func resolveClasses(
    _ raw: String, phone: Bool, windowWidth: Int = 0, containerWidth: Int = 0
  ) -> String {
    let prefix = phone ? "phone:" : "desktop:"
    var tokens = raw.split(separator: " ").map(String.init)
    let overrides = tokens.compactMap { token in
      token.hasPrefix(prefix)
        ? String(token.dropFirst(prefix.count))
        : Breakpoints.overrides(token, windowWidth: windowWidth, containerWidth: containerWidth)
    }
    for value in overrides {
      if let axis = [
        "w-", "h-", "min-w-", "min-h-", "max-w-", "max-h-", "py-", "pb-", "pl-", "pr-", "pt-",
        "px-", "p-", "top-", "bottom-", "left-", "right-", "gap-", "items-", "justify-",
      ].first(
        where: { value.hasPrefix($0) })
      {
        tokens.removeAll { $0.hasPrefix(axis) }
      } else if ["flex-1", "flex-none"].contains(value) {
        tokens.removeAll { ["flex-1", "flex-none", "grow"].contains($0) }
      } else if value == "flex-row" || value == "flex-col" {
        tokens.removeAll { $0 == "flex-row" || $0 == "flex-col" }
      } else if value == "flex" || value == "block" {
        tokens.removeAll { $0 == "hidden" }
      }
      switch value {
      case "flex-none": tokens.append("shrink-0")
      case "w-auto", "h-auto", "max-w-none": break
      default: tokens.append(value)
      }
    }
    if raw.contains("-safe") { tokens = tokens.map(nativeInset) }
    return tokens.joined(separator: " ")
  }

  // Native navigation, toolbars and scroll views already reserve the safe area.
  // Within their content proposal the remaining edge inset is zero, so both
  // an offset and a minimum contribute exactly the requested spacing.
  private static func nativeInset(_ token: String) -> String {
    guard let marker = token.range(of: "-safe") else { return token }
    let axis = token[..<marker.lowerBound]
    var rest = token[marker.upperBound...]
    let beside =
      rest == "-top" || rest.hasPrefix("-top-") || rest == "-bottom" || rest.hasPrefix("-bottom-")
    switch axis {
    case "h", "min-h", "max-h": guard beside else { return token }
    case "px", "pl", "pr", "left", "right": break
    case "p", "py", "pt", "pb", "top", "bottom": guard !beside else { return token }
    default: return token
    }
    if beside { rest = rest.dropFirst(rest.hasPrefix("-top") ? 4 : 7) }
    if rest.isEmpty { return axis + "-0" }
    for prefix in ["-or-", "-offset-"] where rest.hasPrefix(prefix) {
      return String(axis) + "-" + rest.dropFirst(prefix.count)
    }
    return token
  }

  // More specific edge values replace the axis or all-edge default.
  var contentInsets: EdgeInsets {
    // The grid in it has them, so that characters scroll below the edge.
    if kind == "character-view" { return EdgeInsets() }
    let all = units("p") ?? 0
    let horizontal = units("px") ?? all
    let vertical = units("py") ?? all
    return EdgeInsets(
      top: units("pt") ?? vertical, leading: units("pl") ?? horizontal,
      bottom: units("pb") ?? vertical, trailing: units("pr") ?? horizontal)
  }

  private static let padding =
    resources.object(forInfoDictionaryKey: "Paddings") as? [String: Double] ?? [:]
  private static let compactPadding =
    resources.object(forInfoDictionaryKey: "PhonePaddings") as? [String: Double] ?? [:]

  // Native widgets supply their own insets. Resolve theme lengths for the
  // app's layout containers and custom rows, preserving the original classes.
  private func namedSpacing(_ name: Substring) -> CGFloat? {
    guard kind == "view" || kind == "list-item" || kind == "slot" else { return nil }
    return themeSpacing(name)
  }

  private func themeSpacing(_ name: Substring) -> CGFloat? {
    return (phoneSpacing ? Self.compactPadding : Self.padding)[String(name)].map { CGFloat($0) }
  }

  func units(_ key: String) -> CGFloat? {
    let prefix = key + "-"
    for token in classes where token.hasPrefix(prefix) {
      let raw = token.dropFirst(prefix.count)
      if raw == "px" { return 1 }
      if ["p", "px", "py", "pt", "pb", "pl", "pr"].contains(key), let spacing = namedSpacing(raw) {
        return spacing
      }
      if let value = Double(raw), value.isFinite { return value * 4 }
      if raw.hasPrefix("["), raw.hasSuffix("px]"), let value = Double(raw.dropFirst().dropLast(3)),
        value.isFinite
      {
        return value
      }
    }
    return nil
  }
  // An annotation's width controls the pen. Its page dimensions come from
  // layout classes in both the flex calculation and native placement.
  func layoutProperty(_ key: String) -> String {
    kind == "annotation-view" && key == "width" ? "" : self[key]
  }
  func length(_ key: String, _ axis: CGFloat? = nil) -> CGFloat? {
    let raw = layoutProperty(key)
    if let axis, raw.hasSuffix("%"), let percent = Double(raw.dropLast()), percent.isFinite {
      return axis * percent / 100
    }
    if let value = Double(raw), value.isFinite { return value }
    return units(key == "width" ? "w" : key == "height" ? "h" : key)
  }
  var row: Bool {
    classes.contains("flex-row")
      || ["button-group", "toolbar", "form-row", "tab-bar"].contains(kind)
  }
  var absolute: Bool { classes.contains("absolute") || kind == "layer" && has("left") }
  var tint: Color? {
    if has("selected") || has("pressed") || self["tone"] == "accent" { return .accentColor }
    if self["tone"] == "danger" || self["variant"] == "danger" { return .red }
    return nil
  }
  var textPoints: Double {
    let sizes: [String: CGFloat] = [
      "text-xs": 12, "text-sm": 14, "text-base": 16, "text-lg": 18,
      "text-xl": 20, "text-2xl": 24, "text-3xl": 30, "text-4xl": 36, "text-5xl": 48, "text-6xl": 60,
    ]
    return number("font-size", units("text") ?? classes.compactMap { sizes[$0] }.first ?? 0)
  }
  func font(_ reading: Reading, unit: CGFloat, files: FontFiles) -> Font {
    let size = textPoints
    let points = min(4096, max(1, (size > 0 ? size : 16) * unit))
    if let face = files.resolve(self, size: points) { return Font(face) }
    if size <= 0 && !classes.contains(where: { $0.hasPrefix("font-") })
      && !has("font-weight") && !has("font-style") && !classes.contains("italic")
    {
      return reading.font(.body)
    }
    let design: Font.Design =
      classes.contains("font-mono")
      ? .monospaced : classes.contains("font-serif") ? .serif : .default
    let base = Font.system(size: points, weight: fontWeight.swift, design: design)
    return fontItalic ? base.italic() : base
  }
}

// SwiftUI supplies native ideal sizes. Taffy returns parent-relative frames
// for both flex and positioned children. A new proposal reuses the measures.
private struct WidthDependent: LayoutValueKey {
  static let defaultValue = false
}
private struct Reflow: LayoutValueKey {
  static let defaultValue = false
}
private struct ChildStyle: LayoutValueKey {
  static let defaultValue = "{}"
}
struct Flex: Layout {
  let parentStyle: String
  final class Solver {
    private let tree: OpaquePointer?
    private let lock = NSLock()
    // Copies of SwiftUI's cache can share this mutable Rust allocation.
    func solve(_ boxes: inout [AppleBox]) -> Bool {
      lock.lock()
      defer { lock.unlock() }
      let count = boxes.count
      return apple_layout(tree, &boxes, count)
    }
    init(_ styles: String) { tree = apple_flex_new(styles) }
    deinit { apple_flex_free(tree) }
  }
  struct Cache {
    var solver: Solver?
    var ideal: [AppleBox]
    var proposal: ProposedViewSize?
    var result: [AppleBox] = []
    var styles = ""
  }
  func makeCache(subviews: Subviews) -> Cache {
    Cache(
      ideal: subviews.map { subview in
        let size = subview.sizeThatFits(.unspecified)
        return AppleBox(x: 0, y: 0, width: size.width, height: size.height)
      })
  }
  func updateCache(_ cache: inout Cache, subviews: Subviews) {
    // Refresh native intrinsic sizes even if the node styles are unchanged.
    cache.ideal = makeCache(subviews: subviews).ideal
    cache.proposal = nil
  }
  func solve(_ proposal: ProposedViewSize, _ cache: inout Cache, _ subviews: Subviews) {
    // A conditional or animating child may currently contribute zero
    // or several subviews. Read each style from the view we measure.
    if cache.ideal.count != subviews.count { cache = makeCache(subviews: subviews) }
    let styles =
      "[" + ([parentStyle] + subviews.map { $0[ChildStyle.self] }).joined(separator: ",") + "]"
    if cache.proposal == proposal && styles == cache.styles { return }
    if cache.styles != styles || cache.solver == nil { cache.solver = Solver(styles) }
    let parent = AppleBox(x: 0, y: 0, width: proposal.width ?? -1, height: proposal.height ?? -1)
    // Unconstrained SwiftUI text measures as a single line. Give flexible
    // children a bounded proposal before Taffy distributes the available
    // space, so the extra lines contribute to the parent's intrinsic height.
    var measured = cache.ideal
    if let width = proposal.width, width.isFinite && width > 0 {
      // Wrapped rows may be narrower than the proposal at their ideal
      // size, yet need two lines once a percentage child fills the row.
      for index in measured.indices
      where measured[index].width > width || subviews[index][WidthDependent.self] {
        let size = subviews[index].sizeThatFits(ProposedViewSize(width: width, height: nil))
        measured[index].width = min(size.width, width)
        measured[index].height = size.height
      }
    }
    var result = [parent] + measured
    let count = result.count
    if cache.solver?.solve(&result) != true {
      NSLog("Unable to lay out %d BYO controls", count - 1)
      result[0].width = 0
      result[0].height = 0
    }
    // Text and flexible groups can wrap only after Taffy has reserved
    // space for the other controls in this row. Keep the intrinsic widths
    // so the second pass changes heights without redistributing the row.
    if parent.width > 0 {
      var changed = false
      for index in measured.indices where subviews[index][Reflow.self] {
        let width = result[index + 1].width
        guard width > 0, width + 0.5 < measured[index].width else { continue }
        let size = subviews[index].sizeThatFits(ProposedViewSize(width: width, height: nil))
        if size.height.isFinite && size.height > measured[index].height + 0.5 {
          measured[index].height = size.height
          changed = true
        }
      }
      if changed {
        var wrapped = [parent] + measured
        if cache.solver?.solve(&wrapped) == true { result = wrapped }
      }
    }
    cache.styles = styles
    cache.proposal = proposal
    cache.result = result
  }
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
    solve(proposal, &cache, subviews)
    return CGSize(width: cache.result[0].width, height: cache.result[0].height)
  }
  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache
  ) {
    solve(ProposedViewSize(bounds.size), &cache, subviews)
    for (view, box) in zip(subviews, cache.result.dropFirst()) {
      view.place(
        at: CGPoint(x: bounds.minX + box.x, y: bounds.minY + box.y), anchor: .topLeading,
        proposal: ProposedViewSize(width: box.width, height: box.height))
    }
  }
}
extension Node {
  var layoutStyle: Object {
    var spec = styleProps.filter {
      ["left", "right", "top", "bottom", "width", "height"].contains($0.key)
        && !layoutProperty($0.key).isEmpty
    }
    if let thumbnailSize {
      spec["width"] = String(describing: thumbnailSize)
      spec["height"] = String(describing: thumbnailSize)
    }
    var tokens = self["class"].split(separator: " ").map { token in
      if token.hasPrefix("gap-"), let spacing = namedSpacing(token.dropFirst(4)) {
        return "gap-[\(spacing)px]"
      }
      // Taffy handles the external margin. Native controls only supply
      // their own internal padding, so resolve named margins on every kind.
      if token.hasPrefix("-m") || token.hasPrefix("m") {
        let unsigned = token.hasPrefix("-") ? token.dropFirst() : token
        if let dash = unsigned.firstIndex(of: "-"),
          ["m", "mx", "my", "mt", "mr", "mb", "ml"].contains(unsigned[..<dash]),
          let spacing = themeSpacing(token[token.index(after: dash)...])
        {
          return "\(token[...dash])[\(spacing)px]"
        }
      }
      return token == "flex-auto" ? "grow" : String(token)
    }
    if !tokens.contains("flex-row") && !tokens.contains("flex-col")
      && ["app-window", "layer", "tab", "scroll-view", "floating-panel"].contains(kind)
    {
      tokens.append("flex-col")
    }
    if kind == "text-field", has("multiline"), self["variant"] == "plain", !has("grow") {
      // Plain document fields occupy the stage. Preserve explicit dimensions.
      if !has("width") && !tokens.contains(where: { $0.hasPrefix("w-") }) {
        tokens.append("w-full")
      }
      if !has("height") && !tokens.contains(where: { $0.hasPrefix("h-") }) {
        tokens.append("h-full")
        if !tokens.contains(where: { $0.hasPrefix("min-h-") }) { tokens.append("min-h-0") }
      }
    }
    if kind == "toolbar-space" && has("flexible") { tokens.append("flex-1") }
    if kind == "button-group" { tokens.append("items-center") }
    spec["class"] = tokens.joined(separator: " ")
    return spec
  }
}
struct Box: View {
  @Environment(\.accessibilityReduceMotion) var systemMotion
  @Environment(\.reading) var reading
  var reduceMotion: Bool { systemMotion || reading.reduceMotion }
  @EnvironmentObject var host: Host
  let node: Node
  var body: some View {
    let children = host.children(node)
    let geometry = Motion.Geometry(children, reduce: reduceMotion)
    Flex(parentStyle: json(node.layoutStyle)) {
      ForEach(children) { child in
        // Taffy positions the cell. A stretched text cell still needs
        // its own typographic alignment for a short, single-line label.
        let alignment: Alignment =
          child.kind != "text" || child.classes.contains("text-center")
          ? .center : child.classes.contains("text-right") ? .trailing : .leading
        Widget(n: child).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
          .zIndex(child.number("order"))
          .transition(
            reduceMotion || child["transition"].isEmpty
              ? .identity : Motion(child["transition"]).transition(child)
          )
          .layoutValue(
            key: WidthDependent.self,
            value: child.kind == "text-field" && child.has("multiline")
              || child.kind == "view" && child.classes.contains("w-full")
                && !child.classes.contains("flex-1")
          )
          .layoutValue(
            key: Reflow.self,
            value: node.row && !child.absolute
              && (child.growingField || child.kind == "text" && !child.classes.contains("truncate")
                || child.kind == "view" && child.classes.contains("flex-1"))
          )
          .layoutValue(key: ChildStyle.self, value: json(child.layoutStyle))
      }
    }.animation(geometry.animation, value: geometry.key)
  }
}

struct Place: ViewModifier {
  @Environment(\.accessibilityReduceMotion) var systemMotion
  @Environment(\.reading) var reading
  var reduceMotion: Bool { systemMotion || reading.reduceMotion }
  @Environment(\.colorScheme) var scheme
  @EnvironmentObject var host: Host
  @Environment(\.isInRow) private var isInRow
  let n: Node
  func body(content: Content) -> some View {
    #if os(iOS)
      // Its value belongs to the end of the row, however wide the app wants it.
      let hugs = isInRow && n.kind == "select"
    #else
      let hugs = false
    #endif
    let motion = reduceMotion || n["transition"].isEmpty ? nil : Motion(n["transition"])
    let c = n.classes
    let row = n.parent.flatMap { host.nodes[$0]?.row } ?? false
    let grow = c.contains("flex-1") || c.contains("grow") || c.contains("flex-auto")
    let width = hugs ? nil : n.length("width")
    // Give a native menu its ideal label width when a wide form row has
    // space. The declared width still reserves room for shorter choices.
    let flexibleMenu =
      n.kind == "select" && n.parent.flatMap { host.nodes[$0] }?.kind == "form-row"
      && (host.widthSteps[n.parent ?? ""] ?? 0) >= 448
    let height = n.length("height")
    let constrained = c.contains { $0.hasPrefix("max-w-") }
    let relativeWidth =
      n.layoutProperty("width").hasSuffix("%")
      || c.contains { $0.hasPrefix("w-[") && $0.hasSuffix("%]") }
    let relativeHeight =
      n["height"].hasSuffix("%") || c.contains { $0.hasPrefix("h-[") && $0.hasSuffix("%]") }
    let fillX =
      !hugs && (relativeWidth || constrained || n.absolute || c.contains("w-full") || grow && row)
      || ["app-window", "toolbar", "form-row", "form-group"].contains(n.kind)
    let fillY =
      relativeHeight || n.absolute || c.contains("h-full") || grow && !row || n.kind == "app-window"
    let alignment: Alignment =
      c.contains("text-right") || c.contains("items-end")
      ? .trailing
      : c.contains("items-center") || c.contains("text-center") || c.contains("justify-center")
        || n.kind == "button" ? .center : .topLeading
    let shape = n.surfaceShape
    let fill =
      Color.resolve(n["background-color"]) ?? Color.resolve(n["background"])
      ?? (host.fillsSidebar(n) ? .clear : n.color("bg-", scheme))
      ?? (c.contains("skin-canvas") ? .canvas : .clear)
    content
      .padding(n.contentInsets)
      .padding(.horizontal, c.contains("px-status") && n.units("px") == nil ? nil : 0)
      .frame(
        maxWidth: fillX ? .infinity : nil, maxHeight: fillY ? .infinity : nil, alignment: alignment
      )
      .frame(
        width: n.kind == "app-window" || constrained || flexibleMenu
          ? nil : width.map { max(0, $0) },
        height: n.kind == "app-window" ? nil : height.map { max(0, $0) }, alignment: alignment
      )
      .frame(minWidth: flexibleMenu ? width.map { max(0, $0) } : nil, alignment: .trailing)
      .modifier(
        OverflowClip(
          enabled: !n.fillsWindow
            && (c.contains("overflow-clip") || c.contains("overflow-hidden")), shape: shape)
      )
      .background {
        if let image = host.images.get(n) {
          Image(decorative: image, scale: 1).resizable()
        } else if c.contains("bg-linear-to-b"), let from = n.color("from-", scheme),
          let to = n.color("to-", scheme)
        {
          shape.fill(LinearGradient(colors: [from, to], startPoint: .top, endPoint: .bottom))
        } else {
          shape.fill(fill).animation(motion?.animation("background-color"), value: fill)
        }
      }
      .background {
        if let shadow = n["class"].split(separator: " ").last(where: {
          $0 == "shadow" || $0.hasPrefix("shadow-")
        }) {
          SurfaceShadow(shape: shape, style: String(shadow)).allowsHitTesting(false)
        }
      }
      .overlay {
        let stroke =
          Color.resolve(n["border-color"], increased: reading.highContrast)
          ?? n.color("border-", scheme, increased: reading.highContrast)
          ?? (reading.highContrast ? Color.secondary : Color.separator)
        let thickness = n.number("border-width", n.borderWidth)
        if thickness > 0 {
          shape.strokeBorder(stroke, lineWidth: thickness).allowsHitTesting(false)
        } else if c.contains("border-t") || c.contains("border-b") || c.contains("border-l")
          || c.contains("border-r")
        {
          ZStack {
            if c.contains("border-t") {
              stroke.frame(height: 1).frame(maxHeight: .infinity, alignment: .top)
            }
            if c.contains("border-b") {
              stroke.frame(height: 1).frame(maxHeight: .infinity, alignment: .bottom)
            }
            if c.contains("border-l") {
              stroke.frame(width: 1).frame(maxWidth: .infinity, alignment: .leading)
            }
            if c.contains("border-r") {
              stroke.frame(width: 1).frame(maxWidth: .infinity, alignment: .trailing)
            }
          }.clipShape(shape).allowsHitTesting(false)
        }
      }
      .opacity(min(1, max(0, n.number("opacity", (n.units("opacity") ?? 400) / 400))))
      .animation(
        motion?.animation("opacity"), value: n.number("opacity", (n.units("opacity") ?? 400) / 400)
      )
      .scaleEffect(n.kind == "view" ? n.number("scale", 1) : 1)
      .animation(motion?.animation("scale"), value: n.number("scale", 1))
      .rotationEffect(.degrees(n.number("rotate")))
      .animation(motion?.animation("rotate"), value: n.number("rotate"))
      .offset(x: n.number("translate-x"), y: n.number("translate-y"))
      .animation(motion?.animation("translate-x"), value: n.number("translate-x"))
      .animation(motion?.animation("translate-y"), value: n.number("translate-y"))
      .disabled(n.kind != "form-row" && n.has("disabled"))
      .allowsHitTesting(!c.contains("pointer-events-none") || !n.children.isEmpty)
      .accessibilityIdentifier(n.id)
  }
}

extension Node {
  /// The system gives windows and sheets their shape. Clipping their content
  /// as well would cut off what scrolls below the bars of iOS.
  var fillsWindow: Bool {
    #if os(iOS)
      classes.contains("skin-window-content")
    #else
      false
    #endif
  }
}

private struct OverflowClip: ViewModifier {
  let enabled: Bool
  let shape: UnevenRoundedRectangle
  @ViewBuilder func body(content: Content) -> some View {
    if enabled { content.clipShape(shape) } else { content }
  }
}

struct Interactions: ViewModifier {
  @EnvironmentObject var host: Host
  @Environment(\.displayScale) var scale
  @State var dragging = false
  @State private var previewZoomed = false
  @State var lastMagnification: CGFloat?
  @State var area = CGSize.zero
  let n: Node
  @State private var clientOrigin = CGPoint.zero
  func pointer(_ phase: String, _ point: CGPoint) {
    guard n.inputEvents.contains(phase) else { return }
    #if os(iOS)
      let type = "touch"
    #else
      let type = "mouse"
    #endif
    let sample = PointerSample(
      point: point, client: CGPoint(x: point.x + clientOrigin.x, y: point.y + clientOrigin.y),
      kind: type, buttons: phase == "pointerdown" || phase == "pointermove" && dragging ? 1 : 0)
    var fields = sample.fields
    fields["width"] = String(Double(area.width))
    fields["height"] = String(Double(area.height))
    fields["target"] = n.id
    host.event(n, phase, fields)
  }
  func pinch(_ gesture: MagnifyGesture.Value, _ phase: String) {
    let value = gesture.magnification
    let delta = value / max(0.001, lastMagnification ?? 1)
    #if os(iOS)
      let source = "touch"
    #else
      let source = "touchpad"
    #endif
    let fields: Object = [
      "source": source, "phase": phase, "scale": String(Double(value)),
      "delta": String(Double(delta)),
      "x": String(Int(area.width * gesture.startAnchor.x)),
      "y": String(Int(area.height * gesture.startAnchor.y)),
    ]
    host.event(n, "pinch", fields)
    lastMagnification = phase == "end" ? nil : value
  }
  @ViewBuilder func body(content: Content) -> some View {
    let events = n["events"]
    let native = host.pointerSurface(n)
    let base = pointers(content, native: native)
    #if os(iOS)
      let nativePinch = native
    #else
      let nativePinch = false
    #endif
    if events.contains("pinch") && !nativePinch {
      base.contentShape(Rectangle()).simultaneousGesture(
        MagnifyGesture().onChanged { gesture in
          if lastMagnification == nil { pinch(gesture, "start") }
          pinch(gesture, "move")
        }.onEnded { pinch($0, "end") })
    } else if !native && events.contains("dblclick") {
      base.simultaneousGesture(
        SpatialTapGesture(count: 2).onEnded { pointer("dblclick", $0.location) })
    } else if !native && (events.contains("pointerenter") || events.contains("pointerleave")) {
      base.onContinuousHover { phase in
        switch phase {
        case .active(let point): pointer("pointerenter", point)
        case .ended: pointer("pointerleave", .zero)
        }
      }
    } else {
      base
    }
  }
  @ViewBuilder func pointers(_ content: Content, native: Bool) -> some View {
    let events = n["events"]
    let observed = content.onGeometryChange(
      for: CGRect.self,
      of: { proxy in
        if !native && (events.contains("pointer") || events.contains("click")) {
          return proxy.frame(in: .global)
        }
        return CGRect(origin: .zero, size: proxy.size)
      },
      action: { frame in
        let size = frame.size
        let changed = area != size
        if events.contains("pinch")
          || (!native && (events.contains("pointer") || events.contains("click")))
        {
          clientOrigin = frame.origin
          area = size
        }
        if changed && events.contains("resize") && size.width > 0 && size.height > 0 {
          host.event(
            n, "resize",
            [
              "width": String(Int(size.width)), "height": String(Int(size.height)),
              "scale": String(Double(scale)),
            ])
        }
      })
    let direct = n["touch-action"] == "none"
    if native {
      observed.overlay { PointerSurface(host: host, node: n) }
    } else if events.contains("pointerdown") && (direct || events.contains("pointerup")) {
      observed.contentShape(Rectangle())
        .onPreferenceChange(ZoomActivity.self) { value in
          if value && dragging {
            pointer("pointercancel", .zero)
            dragging = false
          }
          previewZoomed = value
        }
        .simultaneousGesture(
          DragGesture(minimumDistance: 0).onChanged { gesture in
            guard !previewZoomed else { return }
            if !dragging {
              dragging = true
              pointer("pointerdown", gesture.startLocation)
            } else if direct || events.contains("pointermove") {
              pointer("pointermove", gesture.location)
            }
          }.onEnded { gesture in
            guard dragging && !previewZoomed else { return }
            dragging = false
            pointer("pointerup", gesture.location)
          })
    } else if events.contains("click") || events.contains("pointerdown") {
      observed.contentShape(Rectangle()).onTapGesture { point in
        pointer(events.contains("click") ? "click" : "pointerdown", point)
      }
    } else {
      observed
    }
  }
}
