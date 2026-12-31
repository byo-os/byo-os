import SwiftUI

// LazyVGrid supplies native scrolling and virtualisation but has no selection
// binding. Keep the moving end of a range separate from its fixed anchor.
struct GridCursor {
  private(set) var current: Int?
  private var anchor: Int?
  private var previous: IndexSet?

  mutating func sync(_ selection: IndexSet, count: Int) {
    if previous != selection || (current ?? 0) >= count {
      current = selection.last
      anchor = selection.first
      previous = selection
    }
  }

  mutating func choose(_ index: Int, multiple: Bool, modifiers: EventModifiers) -> IndexSet {
    let toggle = modifiers.contains(.command)
    var next = previous ?? []
    if multiple && modifiers.contains(.shift) {
      let start = anchor ?? 0
      if !toggle { next = [] }
      next.insert(integersIn: min(start, index)...max(start, index))
    } else {
      anchor = index
      if toggle && next.contains(index) {
        next.remove(index)
      } else {
        if !multiple || !toggle { next = [] }
        next.insert(index)
      }
    }
    current = index
    previous = next
    return next
  }

  func target(_ key: KeyEquivalent, count: Int, columns: Int, rows: Int) -> Int? {
    guard count > 0 else { return nil }
    let last = count - 1
    guard let at = current else {
      switch key {
      case .downArrow, .leftArrow, .rightArrow, .home: return 0
      case .upArrow, .end: return last
      default: return nil
      }
    }
    let page = rows * columns
    switch key {
    case .upArrow: return at < columns ? at : at - columns
    case .downArrow: return at / columns < last / columns ? min(last, at + columns) : at
    case .leftArrow: return max(0, at - 1)
    case .rightArrow: return min(last, at + 1)
    case .home: return 0
    case .end: return last
    case .pageUp: return at < page ? at % columns : at - page
    case .pageDown: return min(last, at + page)
    default: return nil
    }
  }

  @MainActor private func publish(_ selected: IndexSet, host: Host, node: Node, count: Int) {
    guard node["selection"] != "none" else { return }
    let value =
      selected.count == count && node["selection"] == "multiple"
      ? "all" : ListSelection.encode(selected)
    var fields: Object = ["selected": value]
    if let current { fields["current"] = String(current) }
    host.selections[node.id] = value
    host.event(node, "select", fields)
  }

  @MainActor mutating func select(
    _ index: Int, modifiers: EventModifiers, host: Host, node: Node, count: Int,
    blocked: IndexSet = []
  ) {
    guard (0..<count).contains(index), !node.has("disabled"), !blocked.contains(index) else {
      return
    }
    if node["selection"] == "none" {
      current = index
      return
    }
    let before = (previous, current)
    let selected = choose(index, multiple: node["selection"] == "multiple", modifiers: modifiers)
      .subtracting(blocked)
    previous = selected
    if before.0 != selected || before.1 != current {
      publish(selected, host: host, node: node, count: count)
    }
  }

  @MainActor mutating func drag(
    _ range: GridRange, to index: Int?, blocked: IndexSet, host: Host, node: Node, count: Int
  ) {
    guard node["selection"] == "multiple", !node.has("disabled") else { return }
    let next = index.map { range.selection(to: $0, excluding: blocked) } ?? range.original
    guard next != previous else { return }
    anchor = range.start
    current = index ?? next.first
    previous = next
    publish(next, host: host, node: node, count: count)
  }

  @MainActor mutating func key(
    _ key: KeyEquivalent, modifiers: EventModifiers, host: Host,
    node: Node, count: Int, columns: Int, rows: Int, blocked: IndexSet = []
  ) -> Bool {
    guard !node.has("disabled"), count > 0 else { return false }
    let selected = ListSelection.indices(host.selections[node.id] ?? node["selected"], count: count)
    sync(selected, count: count)
    let held = modifiers.intersection([.command, .option, .control, .shift])
    if held == .command && key == "a" && node["selection"] == "multiple" {
      let next = IndexSet(integersIn: 0..<count).subtracting(blocked)
      if selected != next {
        previous = next
        publish(next, host: host, node: node, count: count)
      }
      return true
    }
    guard held.subtracting(.shift).isEmpty else { return false }
    if key == .return {
      guard let current, !blocked.contains(current),
        selected.contains(current) || node["selection"] == "none"
      else { return false }
      host.event(node, "open", ["index": String(current)])
      return true
    }
    guard var index = target(key, count: count, columns: columns, rows: rows) else { return false }
    let step = key == .upArrow || key == .leftArrow || key == .pageUp || key == .end ? -1 : 1
    while blocked.contains(index) { index += step }
    guard (0..<count).contains(index) else { return true }
    select(index, modifiers: held, host: host, node: node, count: count, blocked: blocked)
    host.reveal[node.id] = ListJump(index: index)
    return true
  }
}

// A range is always relative to the selection at gesture start. Moving
// backwards restores the tiles that the fingers have passed over.
struct GridRange {
  let start: Int
  let original: IndexSet
  func selection(to end: Int, excluding blocked: IndexSet) -> IndexSet {
    let range = IndexSet(integersIn: min(start, end)...max(start, end)).subtracting(blocked)
    return original.contains(start) ? original.subtracting(range) : original.union(range)
  }
}

#if os(iOS)
  // LazyVGrid has no UICollectionView multiple-selection interaction. Use
  // the same two-finger pan and leave ordinary scrolling to UIScrollView.
  struct GridPan: UIViewRepresentable {
    let columns: Int
    let rowHeight: CGFloat
    let count: Int
    let move: (Int, Int?, UIGestureRecognizer.State) -> Void
    final class Marker: UIView {
      private weak var scroll: UIScrollView?
      var attached: Bool { scroll != nil && pan.view === scroll }
      private var oldLimit = Int.max
      private lazy var pan: UIPanGestureRecognizer = {
        let gesture = UIPanGestureRecognizer(target: self, action: #selector(track(_:)))
        gesture.minimumNumberOfTouches = 2
        gesture.maximumNumberOfTouches = 2
        gesture.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
        return gesture
      }()
      var config: GridPan?
      var start: Int?
      override func didMoveToWindow() {
        super.didMoveToWindow()
        detach()
        guard window != nil else { return }
        var view = superview
        while let v = view, !(v is UIScrollView) { view = v.superview }
        guard let parent = view as? UIScrollView else { return }
        scroll = parent
        oldLimit = parent.panGestureRecognizer.maximumNumberOfTouches
        parent.panGestureRecognizer.maximumNumberOfTouches = 1
        parent.addGestureRecognizer(pan)
      }
      func detach() {
        scroll?.removeGestureRecognizer(pan)
        scroll?.panGestureRecognizer.maximumNumberOfTouches = oldLimit
        scroll = nil
        start = nil
      }
      @objc func track(_ pan: UIPanGestureRecognizer) {
        guard let config else { return }
        let point = pan.location(in: self)
        if pan.state == .began {
          let delta = pan.translation(in: self)
          start = config.index(
            CGPoint(x: point.x - delta.x, y: point.y - delta.y), size: bounds.size)
        }
        guard let start else { return }
        config.move(start, config.index(point, size: bounds.size), pan.state)
        if pan.state != .began && pan.state != .changed { self.start = nil }
      }
    }
    func index(_ point: CGPoint, size: CGSize) -> Int? {
      guard point.x >= 0, point.y >= 0, point.x < size.width, point.y < size.height else {
        return nil
      }
      let index = Int(point.y / rowHeight) * columns + Int(point.x / size.width * CGFloat(columns))
      return index < count ? index : nil
    }
    func makeUIView(context: Context) -> Marker {
      let marker = Marker()
      marker.isUserInteractionEnabled = false
      return marker
    }
    func updateUIView(_ marker: Marker, context: Context) { marker.config = self }
    static func dismantleUIView(_ marker: Marker, coordinator: ()) {
      marker.detach()
      marker.config = nil
    }
  }
#endif
