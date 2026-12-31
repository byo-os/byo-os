import SwiftUI

#if os(macOS)
  private typealias Ink = NSColor
#else
  private typealias Ink = UIColor
#endif

extension Node {
  var lineHeight: CGFloat? {
    guard let token = classes.first(where: { $0.hasPrefix("leading-[") && $0.hasSuffix("]") }),
      let value = Double(token.dropFirst(9).dropLast()), value.isFinite, value > 0
    else { return nil }
    return min(10, value)
  }
  func proseFont(_ files: FontFiles, unit: CGFloat) -> PlatformFont {
    let points = max(
      1, min(4096, (textPoints > 0 ? textPoints : PlatformFont.systemFontSize) * unit))
    if let face = files.resolve(self, size: points) { return face as PlatformFont }
    let weight = PlatformFont.Weight(rawValue: fontWeight.trait)
    let font =
      classes.contains("font-mono")
      ? PlatformFont.monospacedSystemFont(ofSize: points, weight: weight)
      : PlatformFont.systemFont(ofSize: points, weight: weight)
    guard fontItalic else { return font }
    #if os(macOS)
      return NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask)
    #else
      guard
        let style = font.fontDescriptor.withSymbolicTraits(
          font.fontDescriptor.symbolicTraits.union(.traitItalic))
      else { return font }
      return UIFont(descriptor: style, size: points)
    #endif
  }

  // Split at scalar boundaries, combining all styles active at each interval.
  func styledText(_ files: FontFiles, _ reading: Reading, _ scheme: ColorScheme, unit: CGFloat)
    -> NSAttributedString
  {
    let string = title
    let offsets = Offsets(string)
    let alignment = NSMutableParagraphStyle()
    let face = proseFont(files, unit: unit)
    if let leading = lineHeight {
      let height = face.pointSize * leading
      alignment.minimumLineHeight = height
      alignment.maximumLineHeight = height
    }
    if classes.contains("text-justify") { alignment.alignment = .justified }
    if classes.contains("text-center") { alignment.alignment = .center }
    if classes.contains("text-right") { alignment.alignment = .right }
    let result = NSMutableAttributedString(
      string: string,
      attributes: [
        .font: face, .foregroundColor: Ink(foreground(scheme, reading)),
        .paragraphStyle: alignment,
      ])
    let records = textRecords(self["spans"]) + textRecords(self["marks"])
    var changes: [Int: [Int]] = [:]
    for (i, span) in records.enumerated() where span.1 < offsets.units.count {
      changes[span.0, default: []].append(i)
      changes[span.1, default: []].append(i)
    }
    var active = Set<Int>()
    var start = 0
    for stop in changes.keys.sorted() {
      defer {
        for i in changes[stop] ?? [] {
          if records[i].0 == stop { active.insert(i) } else { active.remove(i) }
        }
        start = stop
      }
      guard !active.isEmpty, let range = offsets.range(start, stop) else { continue }
      let names = active.sorted().flatMap { records[$0].2 }
      let tokens = Set(names)
      var props = self.props
      props["class"] = names.joined(separator: " ")
      let span = Node(["id": id, "kind": "text", "props": ["class": names.joined(separator: " ")]])
      if let color = span.color("text-", scheme, increased: reading.highContrast) {
        result.addAttribute(.foregroundColor, value: Ink(color), range: range)
      }
      if let color = span.color("bg-", scheme, increased: reading.highContrast) {
        result.addAttribute(.backgroundColor, value: Ink(color), range: range)
      }
      if tokens.contains("underline") || names.contains(where: { $0.hasPrefix("border-b") }) {
        let style =
          tokens.contains("border-dotted") ? NSUnderlineStyle.single.union(.patternDot) : .single
        result.addAttribute(.underlineStyle, value: style.rawValue, range: range)
        if let color = span.color("border-", scheme) {
          result.addAttribute(.underlineColor, value: Ink(color), range: range)
        }
      }
      if tokens.contains("line-through") {
        result.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      }
      if names.contains(where: { $0.hasPrefix("font-") || $0 == "italic" }) || span.textPoints > 0 {
        if tokens.contains("font-mono") { props["font-family"] = nil }
        if span.fontWeight.css != 400 || tokens.contains("font-normal") {
          props["font-weight"] = String(span.fontWeight.css)
        }
        if span.textPoints > 0 { props["font-size"] = String(span.textPoints) }
        props["class"] = self["class"] + " " + names.joined(separator: " ")
        let styled = Node(["id": id, "kind": "text", "props": props])
        result.addAttribute(.font, value: styled.proseFont(files, unit: unit), range: range)
      }
    }
    return result
  }
}

// Use the mounted TextKit layout for both measurement and pointer queries.
// These views never take focus or consume touches from the controller.
@MainActor final class ProseLayout: ObservableObject {
  let manager = NSLayoutManager()
  let storage = NSTextStorage()
  let container = NSTextContainer(size: CGSize(width: 1, height: 1_000_000))
  let view: PlatformText
  var frame = CGRect.zero
  var offsets = Offsets("")
  init() {
    storage.addLayoutManager(manager)
    container.lineFragmentPadding = 0
    manager.addTextContainer(container)
    view = PlatformText(frame: .zero, textContainer: container)
    view.isEditable = false
    view.isSelectable = false
    #if os(macOS)
      view.drawsBackground = false
      view.textContainerInset = .zero
      view.isHorizontallyResizable = false
      view.isVerticallyResizable = false
    #else
      view.isScrollEnabled = false
      view.isUserInteractionEnabled = false
      view.backgroundColor = .clear
      view.textContainerInset = .zero
      view.isAccessibilityElement = true
      view.accessibilityTraits = .staticText
    #endif
    container.widthTracksTextView = false
    container.heightTracksTextView = false
  }
  func update(_ text: NSAttributedString, node: Node) {
    container.maximumNumberOfLines =
      node.classes.contains("truncate") || node.classes.contains("whitespace-nowrap") ? 1 : 0
    container.lineBreakMode =
      node.classes.contains("truncate") ? .byTruncatingTail : .byWordWrapping
    if !storage.isEqual(to: text) {
      storage.setAttributedString(text)
      offsets = Offsets(text.string)
      #if os(iOS)
        view.accessibilityLabel = text.string
      #endif
    }
  }
  func fit(_ width: CGFloat) -> CGSize {
    let limit = max(1, min(width, 1_000_000))
    if container.size.width != limit {
      container.size = CGSize(width: limit, height: 1_000_000)
    }
    manager.ensureLayout(for: container)
    let used = manager.usedRect(for: container)
    return CGSize(width: min(limit, ceil(used.width)), height: ceil(used.height))
  }
  func measure(_ width: CGFloat?) -> CGSize {
    let result = fit(width ?? 1_000_000)
    // SwiftUI can finish a measurement pass with an unconstrained
    // proposal even when the mounted view is narrow.
    if frame.width > 0 && frame.width != container.size.width { _ = fit(frame.width) }
    return result
  }
  func hit(_ point: CGPoint) -> Int {
    _ = fit(frame.width)
    let local = CGPoint(x: point.x - frame.minX, y: point.y - frame.minY)
    return offsets.scalar(
      manager.characterIndex(
        for: local, in: container, fractionOfDistanceBetweenInsertionPoints: nil))
  }
  func caret(_ index: Int) -> CGRect? {
    guard offsets.units.indices.contains(index), storage.length > 0 else { return nil }
    _ = fit(frame.width)
    let end = index == offsets.units.count - 1
    let glyph = manager.glyphIndexForCharacter(at: min(storage.length - 1, offsets.units[index]))
    let box = manager.boundingRect(
      forGlyphRange: NSRange(location: glyph, length: 1), in: container)
    return CGRect(
      x: frame.minX + (end ? box.maxX : box.minX), y: frame.minY + box.minY, width: 1,
      height: box.height)
  }
}

struct Prose: View {
  @EnvironmentObject var host: Host
  @Environment(\.reading) var reading
  @Environment(\.colorScheme) var scheme
  let node: Node
  let unit: CGFloat
  @StateObject private var layout = ProseLayout()
  var body: some View {
    ProseView(
      layout: layout, node: node, text: node.styledText(host.faces, reading, scheme, unit: unit)
    )
    .allowsHitTesting(false)
    .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
      layout.frame = frame
      _ = layout.fit(frame.width)
    }
    .onAppear { host.prose[node.id] = layout }
    .onDisappear { if host.prose[node.id] === layout { host.prose[node.id] = nil } }
  }
}
private struct ProseView {
  let layout: ProseLayout
  let node: Node
  let text: NSAttributedString
}
#if os(macOS)
  extension ProseView: NSViewRepresentable {
    func makeNSView(context: Context) -> NSTextView { layout.view }
    func updateNSView(_ view: NSTextView, context: Context) { layout.update(text, node: node) }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSTextView, context: Context) -> CGSize?
    {
      layout.measure(proposal.width)
    }
  }
#else
  extension ProseView: UIViewRepresentable {
    func makeUIView(context: Context) -> UITextView { layout.view }
    func updateUIView(_ view: UITextView, context: Context) { layout.update(text, node: node) }
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize?
    {
      layout.measure(proposal.width)
    }
  }
#endif

extension Host {
  func needsProse(_ node: Node) -> Bool {
    if node.has("spans") || node.has("marks") || node.lineHeight != nil
      || node.classes.contains("text-justify") || measuring.contains(node.id)
    {
      return true
    }
    var parent = node.parent
    while let id = parent, let view = nodes[id], view.kind == "view" {
      if view.inputEvents.contains("click") || view.inputEvents.contains("pointerdown") {
        return true
      }
      parent = view.parent
    }
    return false
  }
  func textAt(_ point: CGPoint, in root: String) -> (String, Int)? {
    var best: (String, Int)?
    var distance = CGFloat.infinity
    for (id, layout) in prose where layout.view.window != nil && !layout.frame.isEmpty {
      var ancestor = nodes[id]
      while let node = ancestor, node.id != root { ancestor = node.parent.flatMap { nodes[$0] } }
      guard ancestor != nil else { continue }
      let frame = layout.frame
      let d = hypot(
        max(frame.minX - point.x, point.x - frame.maxX, 0),
        max(frame.minY - point.y, point.y - frame.maxY, 0))
      if d < distance {
        best = (id, layout.hit(point))
        distance = d
      }
    }
    return best
  }
  func geometry(_ target: String, index: Int?, reply: @escaping (Object) -> Void) {
    guard nodes[target] != nil else {
      reply(["error": "missing target"])
      return
    }
    if !measuring.contains(target) { measuring.insert(target) }
    Task { @MainActor in
      for _ in 0..<30 {
        try? await Task.sleep(for: .milliseconds(16))
        guard nodes[target] != nil else { break }
        let rect = index.flatMap { prose[target]?.caret($0) } ?? measured[target]
        if let r = rect {
          reply([
            "x": String(Double(r.minX)), "y": String(Double(r.minY)),
            "width": String(Double(r.width)), "height": String(Double(r.height)),
          ])
          return
        }
      }
      reply(["error": "unavailable geometry"])
    }
  }
}
