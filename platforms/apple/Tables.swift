import SwiftUI

struct ColumnSpec: Identifiable, Hashable {
  let id, label: String
  let width: CGFloat
  let right: Bool
  init?(_ line: Substring) {
    guard !line.isEmpty else { return nil }
    guard let split = line.firstIndex(of: "=") else {
      id = String(line)
      label = id
      width = 120
      right = false
      return
    }
    guard split != line.startIndex else { return nil }
    id = String(line[..<split])
    var words = line[line.index(after: split)...].split(separator: " ")
    right = words.last == "right"
    if right { words.removeLast() }
    if let raw = words.last, let value = Double(raw), value.isFinite {
      width = min(4000, max(40, value))
      words.removeLast()
    } else {
      width = 120
    }
    label = words.joined(separator: " ")
  }
}

enum ListSelection {
  @MainActor static func binding(_ host: Host, _ node: Node, _ count: Int) -> Binding<Set<Int>> {
    Binding(
      get: { ListSelection.decode(host.selections[node.id] ?? node["selected"], count: count) },
      set: { next in
        guard node["selection"] != "none" else { return }
        let current =
          next.subtracting(decode(host.selections[node.id] ?? node["selected"], count: count)).min()
          ?? next.min()
        let ids = node["selection"] == "multiple" ? next : Set([current].compactMap { $0 })
        let encoded = ListSelection.encode(ids)
        guard encoded != (host.selections[node.id] ?? node["selected"]) else { return }
        var fields: Object = ["selected": encoded]
        if let current { fields["current"] = String(current) }
        DispatchQueue.main.async {
          host.selections[node.id] = encoded
          host.event(node, "select", fields)
        }
      })
  }

  static func decode(_ text: String, count: Int) -> Set<Int> {
    Set(indices(text, count: count))
  }
  static func indices(_ text: String, count: Int) -> IndexSet {
    guard count > 0 else { return [] }
    if text == "all" { return IndexSet(integersIn: 0..<count) }
    var indexes = IndexSet()
    for range in text.split(whereSeparator: { $0 == "," || $0 == " " }) {
      let bounds = range.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
      guard let lo = Int(bounds[0]), let hi = Int(bounds.last!), lo >= 0, lo < count, lo <= hi
      else { continue }
      indexes.insert(integersIn: lo...min(count - 1, hi))
    }
    return indexes
  }
  static func encode(_ selected: Set<Int>) -> String {
    encode(IndexSet(selected))
  }
  static func encode(_ selected: IndexSet) -> String {
    selected.rangeView.map { range in
      range.count == 1 ? String(range.lowerBound) : "\(range.lowerBound)-\(range.upperBound-1)"
    }.joined(separator: " ")
  }
}

private struct TableIndex: Identifiable, Hashable { let id: Int }

// The controller sorts the entire data set, including unloaded rows.
// A local comparison of just the visible range would reorder the wrong data.
private struct ColumnOrder: SortComparator {
  let name: String
  var order: SortOrder = .forward
  func compare(_ lhs: TableIndex, _ rhs: TableIndex) -> ComparisonResult { .orderedSame }
}

struct ColumnList: View {
  @Environment(\.reading) var reading
  @ObservedObject var host: Host
  @Environment(\.horizontalSizeClass) var sizeClass
  let node: Node
  let columns: [ColumnSpec]
  let count: Int
  let items: [Int: Node]
  let visibility: (Int, Bool) -> Void
  #if os(macOS)
    @StateObject private var tracker = ColumnTracker()
  #endif
  var selection: Binding<Set<Int>> { ListSelection.binding(host, node, count) }
  private var sort: Binding<[ColumnOrder]> {
    Binding(
      get: {
        guard node.has("sort") else { return [] }
        return [
          ColumnOrder(name: node["sort"], order: node.has("descending") ? .reverse : .forward)
        ]
      },
      set: { orders in
        guard let first = orders.first else { return }
        var fields: Object = ["column": first.name]
        if first.order == .reverse { fields["descending"] = true }
        host.event(node, "sort", fields)
      })
  }
  @ViewBuilder func field(_ column: ColumnSpec, _ index: Int) -> some View {
    if let row = items[index], let slot = host.nodes["/slot/" + row.id + "/" + column.id] {
      ForEach(host.children(slot)) { child in
        // AppKit hosts table cells in independent view trees.
        Widget(n: child).environmentObject(host).frame(
          maxWidth: .infinity, alignment: column.right ? .trailing : .leading)
      }
    } else {
      Color.clear
    }
  }
  var compact: some View {
    List(selection: selection) {
      if node.has("sort") {
        Menu {
          Picker(
            "Sort By",
            selection: Binding(
              get: { node["sort"] },
              set: { id in
                sort.wrappedValue = [ColumnOrder(name: id)]
              })
          ) {
            ForEach(columns) { column in Text(column.label).tag(column.id) }
          }
          Picker(
            "Order",
            selection: Binding(
              get: { node.has("descending") },
              set: { down in
                sort.wrappedValue = [
                  ColumnOrder(name: node["sort"], order: down ? .reverse : .forward)
                ]
              })
          ) {
            Text("Ascending").tag(false)
            Text("Descending").tag(true)
          }
        } label: {
          HStack {
            Text("Sort By").foregroundStyle(.secondary)
            Spacer()
            Text(columns.first(where: { $0.id == node["sort"] })?.label ?? node["sort"])
            Image(systemName: node.has("descending") ? "arrow.down" : "arrow.up")
          }.font(reading.font(.subheadline))
        }
        .accessibilityValue(node.has("descending") ? Text("Descending") : Text("Ascending"))
        .selectionDisabled()
        .listRowSeparator(.hidden)
      }
      ForEach(0..<count, id: \.self) { i in
        VStack(alignment: .leading, spacing: 4) {
          if let first = columns.first { field(first, i) }
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) {
              ForEach(columns.dropFirst().prefix(2)) { column in
                HStack(spacing: 4) {
                  Text(column.label).foregroundStyle(.secondary)
                  field(column, i).fixedSize(horizontal: true, vertical: false)
                }.font(reading.font(.caption)).lineLimit(1)
              }
            }.fixedSize(horizontal: true, vertical: false)
            VStack {
              ForEach(columns.dropFirst().prefix(2)) { column in
                LabeledContent(column.label) { field(column, i) }
              }
            }.font(reading.font(.caption))
          }
          if columns.count > 3 {
            DisclosureGroup("Details") {
              ForEach(columns.dropFirst(3)) { column in
                LabeledContent(column.label) { field(column, i) }
              }
            }.font(reading.font(.subheadline))
          }
        }
        .frame(
          maxWidth: .infinity, minHeight: max(60, node.number("item-height")), alignment: .leading
        )
        .contentShape(Rectangle()).tag(i)
        .modifier(RowMenu(list: node, item: items[i], index: i)).environmentObject(host)
        .onTapGesture {
          selection.wrappedValue = [i]
          host.event(node, node["tap"] == "open" ? "open" : "press", ["index": String(i)])
        }
        .onAppear { visibility(i, true) }
        .onDisappear { visibility(i, false) }
      }
    }.listStyle(.plain)
  }
  @available(iOS 17.4, macOS 14.4, *)
  private func wide(_ viewport: CGFloat) -> some View {
    Table(of: TableIndex.self, selection: selection, sortOrder: sort) {
      TableColumnForEach(columns) { column in
        TableColumn(column.label, sortUsing: ColumnOrder(name: column.id)) { (row: TableIndex) in
          field(column, row.id)
            .frame(
              maxWidth: .infinity, minHeight: node.number("item-height", 24),
              alignment: column.right ? .trailing : .leading
            )
            .contentShape(Rectangle())
            .modifier(RowMenu(list: node, item: items[row.id], index: row.id)).environmentObject(
              host
            )
            #if os(macOS)
              .background {
                if column.id == columns.first?.id {
                  ColumnMarker(tracker: tracker, host: host, list: node.id, columns: columns)
                }
              }
            #endif
            .onAppear { if column.id == columns.first?.id { visibility(row.id, true) } }
            .onDisappear { if column.id == columns.first?.id { visibility(row.id, false) } }
        }
        #if os(macOS)
          .width(min: 40, ideal: TableWidths(columns).fitted(column, in: max(1, viewport)))
        #else
          .width(column.id == columns.first?.id ? nil : column.width)
        #endif
      }
    } rows: {
      ForEach(0..<count, id: \.self) { i in TableRow(TableIndex(id: i)) }
    }
    .contextMenu(forSelectionType: Int.self) { _ in
      EmptyView()
    } primaryAction: { ids in
      if let i = ids.min() { host.event(node, "open", ["index": String(i)]) }
    }
  }
  var body: some View {
    if #available(iOS 17.4, macOS 14.4, *), sizeClass != .compact {
      GeometryReader { proxy in wide(proxy.size.width) }
    } else {
      compact
    }
  }
}
