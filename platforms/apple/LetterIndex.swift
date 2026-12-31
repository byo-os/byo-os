import SwiftUI

// Section boundaries belong to the whole collection, including rows the
// controller hasn't sent yet. Adjacent empty letters share the next start.
struct LetterIndex: Equatable {
  struct Part: Identifiable, Equatable {
    let id: Int
    let label: String
    let range: Range<Int>
  }
  let parts: [Part]
  let headings: Set<Int>
  let count: Int
  init(_ raw: String, count: Int, headings: Bool) {
    self.count = count
    var labels: [(Int, String)] = []
    for line in raw.split(separator: "\n") {
      let pieces = line.split(maxSplits: 1, whereSeparator: \.isWhitespace)
      guard pieces.count == 2, let start = Int(pieces[0]), start >= (labels.last?.0 ?? 0),
        start <= count
      else { continue }
      let text = pieces[1].trimmingCharacters(in: .whitespacesAndNewlines)
      if !text.isEmpty { labels.append((start, String(text.prefix(3)))) }
    }
    parts = labels.indices.map { i in
      let end = i + 1 < labels.count ? labels[i + 1].0 : count
      return Part(id: i, label: labels[i].1, range: labels[i].0..<end)
    }
    self.headings =
      headings ? Set(parts.filter { !$0.range.isEmpty }.map { $0.range.lowerBound }) : []
  }

  func next(from current: Int, down: Bool) -> (row: Int, start: Int)? {
    var previous: (Int, Int)?
    for part in parts where !part.range.isEmpty {
      let start = part.range.lowerBound
      let row = start + (headings.contains(start) ? 1 : 0)
      guard row < part.range.upperBound else { continue }
      if down && row > current { return (row, start) }
      if !down && row < current { previous = (row, start) }
    }
    return previous
  }

  @MainActor func navigate(_ host: Host, list: Node, from current: Int, down: Bool) -> Bool {
    guard !list.has("disabled"), let target = next(from: current, down: down) else { return false }
    if list["selection"] != "none" {
      ListSelection.binding(host, list, count).wrappedValue = [target.row]
    }
    host.reveal[list.id] = ListJump(index: target.start, top: true)
    return true
  }
}

#if os(iOS)
  // A virtual row can change its content between a reveal and SwiftUI's
  // lookup of its ID. Resolve the flat index in the mounted collection
  // instead. Empty sections can be present or omitted by the data source.
  @MainActor final class SectionViewport {
    weak var collection: UICollectionView?

    func reveal(_ jump: ListJump, count: Int) async -> Bool {
      guard let collection, collection.window != nil, jump.index >= 0, jump.index < count
      else { return false }
      collection.layoutIfNeeded()
      var offset = 0
      var path: IndexPath?
      for section in 0..<collection.numberOfSections {
        let size = collection.numberOfItems(inSection: section)
        if (offset..<(offset + size)).contains(jump.index) {
          path = IndexPath(item: jump.index - offset, section: section)
        }
        offset += size
      }
      guard offset == count, let path else { return false }
      let position: UICollectionView.ScrollPosition
      if jump.top || jump.index == 0 {
        position = .top
      } else if jump.index == count - 1 {
        position = .bottom
      } else {
        let viewport = collection.bounds.inset(by: collection.adjustedContentInset)
        if let cell = collection.cellForItem(at: path),
          viewport.minY <= cell.frame.minY && viewport.maxY >= cell.frame.maxY
        {
          return true
        }
        position = .centeredVertically
      }
      collection.scrollToItem(at: path, at: position, animated: false)
      // Self-sizing cells can change the content extent as placeholders
      // acquire labels. Verify the mounted cell before consuming the jump.
      var stable = 0
      var extent = collection.contentSize
      for _ in 0..<24 {
        do { try await Task.sleep(for: .milliseconds(16)) } catch { return true }
        guard collection === self.collection, collection.window != nil,
          !collection.isTracking, !collection.isDragging, !collection.isDecelerating,
          path.section < collection.numberOfSections,
          path.item < collection.numberOfItems(inSection: path.section)
        else { return true }
        collection.layoutIfNeeded()
        let inset = collection.adjustedContentInset
        let viewport = collection.bounds.inset(by: inset)
        if collection.contentSize != extent {
          extent = collection.contentSize
          stable = 0
        }
        if let cell = collection.cellForItem(at: path),
          cell.frame.minY >= viewport.minY - 0.5, cell.frame.maxY <= viewport.maxY + 0.5
        {
          stable += 1
          if stable >= 5 { return true }
          continue
        }
        stable = 0
        if jump.index == 0 || jump.index == count - 1 {
          let end = collection.contentSize.height + inset.bottom - collection.bounds.height
          let y = jump.index == 0 ? -inset.top : max(-inset.top, end)
          collection.setContentOffset(CGPoint(x: collection.contentOffset.x, y: y), animated: false)
        } else {
          collection.scrollToItem(at: path, at: position, animated: false)
        }
      }
      return true
    }
  }

  struct SectionMarker: UIViewRepresentable {
    let viewport: SectionViewport
    final class Marker: UIView {
      weak var viewport: SectionViewport?
      override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { connect() }
      }
      func connect() {
        var parent = superview
        while let view = parent {
          if let list = view as? UICollectionView {
            viewport?.collection = list
            return
          }
          parent = view.superview
        }
      }
    }
    func makeUIView(context: Context) -> Marker {
      let marker = Marker()
      marker.isUserInteractionEnabled = false
      return marker
    }
    func updateUIView(_ marker: Marker, context: Context) {
      marker.viewport = viewport
      if marker.window != nil && viewport.collection?.window == nil { marker.connect() }
    }
  }

  @available(iOS 26, *)
  struct IndexedRows<Row: View>: View {
    let letters: LetterIndex
    let row: (Int) -> Row
    var body: some View {
      if let first = letters.parts.first, first.range.lowerBound > 0 {
        ForEach(0..<first.range.lowerBound, id: \.self, content: row)
      }
      ForEach(letters.parts) { part in
        Section {
          ForEach(part.range, id: \.self, content: row)
        }.sectionIndexLabel(Text(verbatim: part.label))
      }
    }
  }
#endif

// SwiftUI exposes a native index for lists only. Keep the fallback outside
// the scrolling content, so dragging the index doesn't activate a row.
struct LetterRail: View {
  let letters: LetterIndex
  let reveal: (Int) -> Void
  @State private var active: Int?
  @State private var position = 0
  var body: some View {
    GeometryReader { geometry in
      let total = letters.parts.count
      let height = min(geometry.size.height, CGFloat(total) * 16)
      let capacity = max(1, Int(height / 14))
      let step =
        total <= capacity
        ? 1 : max(2, Int(ceil(Double(total - 1) / Double(max(1, (capacity - 1) / 2)))))
      let shown = letters.parts.filter { $0.id % step == 0 || $0.id == total - 1 }
      VStack(spacing: 0) {
        ForEach(shown) { part in
          if part.id > 0 && step > 1 { Text("·") }
          Text(verbatim: part.label)
        }
      }
      .font(.system(size: 11, weight: .semibold))
      .foregroundStyle(Color.accentColor)
      .frame(width: 20, height: height).contentShape(Rectangle())
      .overlay(alignment: .trailing) {
        if let active, letters.parts.indices.contains(active) {
          Text(verbatim: letters.parts[active].label).font(.title.bold())
            .frame(minWidth: 52, minHeight: 52).background(.regularMaterial, in: Circle())
            .offset(x: -32, y: (CGFloat(active) + 0.5) * height / CGFloat(total) - height / 2)
            .allowsHitTesting(false)
        }
      }
      .gesture(
        DragGesture(minimumDistance: 0).onChanged { event in
          guard total > 0, height > 0 else { return }
          let i = max(0, min(total - 1, Int(event.location.y / height * CGFloat(total))))
          guard active != i else { return }
          active = i
          position = i
          reveal(letters.parts[i].range.lowerBound)
        }.onEnded { _ in active = nil }
      )
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(
        Text(
          verbatim: letters.parts.indices.contains(position) ? letters.parts[position].label : "")
      )
      .accessibilityAdjustableAction { direction in
        guard total > 0 else { return }
        position = min(total - 1, max(0, position + (direction == .increment ? 1 : -1)))
        reveal(letters.parts[position].range.lowerBound)
      }
      .frame(maxHeight: .infinity)
    }.frame(width: 20)
  }
}
