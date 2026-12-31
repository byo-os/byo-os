import SwiftUI

struct FormRow: View {
  @Environment(\.reading) var reading
  @EnvironmentObject var host: Host
  @Environment(\.horizontalSizeClass) private var sizeClass
  let node: Node
  var caption: some View {
    HStack {
      if let symbol = node.symbol { Image(systemName: symbol) }
      VStack(alignment: .leading) {
        if !node.title.isEmpty { Text(verbatim: node.title) }
        if node.has("note") {
          Text(verbatim: node["note"]).font(reading.font(.caption)).foregroundStyle(
            reading.highContrast ? Color.primary : Color.secondary)
        }
      }
    }.opacity(node.has("disabled") ? 0.5 : 1)
  }
  var body: some View {
    let width = host.widthSteps[node.id] ?? 448
    let children = host.children(node)
    let compact = host.phone || sizeClass == .compact
    let wideFields =
      compact
      && children.reduce(CGFloat.zero) { total, field in
        // A menu is only as wide as what is chosen in it.
        field.kind == "select"
          ? total
          : total
            + (field.length("width", CGFloat(width))
              ?? (field.classes.contains("w-full") ? CGFloat(width) : 0))
      } > CGFloat(width) / 2
    let stack =
      (node.has("stacked") && node["stacked"] != "auto") || width < 288 || wideFields
      || (node["stacked"] == "auto" && CGFloat(width) < 448 * max(1, reading.scale))
    let fields = HStack {
      ForEach(children) { child in
        let inherited =
          child.spokenTitle.isEmpty
          && ["select", "segmented", "stepper", "slider", "switch", "checkbox", "text-field"]
            .contains(child.kind)
        Widget(n: child).environment(\.isInRow, !stack)
          .fixedSize(horizontal: false, vertical: true)
          .modifier(SpokenName(name: inherited ? node.spokenTitle : ""))
      }
    }
    if node.title.isEmpty && !node.has("note") && node.symbol == nil {
      fields.frame(maxWidth: .infinity, alignment: .leading)
    } else if let field = children.first, children.count == 1,
      field.kind == "switch" || field.kind == "checkbox", field.title.isEmpty && !stack
    {
      CheckControl(field: field) { caption }
    } else if stack {
      VStack(alignment: .leading, spacing: 8) {
        caption.fixedSize(horizontal: false, vertical: true)
        fields
      }.frame(maxWidth: .infinity, alignment: .leading)
    } else {
      LabeledContent {
        fields
      } label: {
        caption
      }
    }
  }
}

struct FormBlock: Identifiable {
  let row: Node
  let attached: [Node]
  var id: String { row.id }
  var movable: Bool { row.has("movable") }

  static func arrange(_ rows: [Node], order: [String]) -> [Self] {
    let ids = Set(rows.map(\.id))
    var rank = [String: Int]()
    for (i, id) in order.enumerated() { rank[id] = i }
    let grouped = Dictionary(grouping: rows, by: { $0["with"] })
    let first = rows.filter { !ids.contains($0["with"]) }
    let sorted = first.sorted { (rank[$0.id] ?? -1) < (rank[$1.id] ?? -1) }
    return sorted.map { Self(row: $0, attached: grouped[$0.id] ?? []) }
  }

  static func move(_ blocks: [Self], from: Int, to: Int) -> [String]? {
    guard blocks.indices.contains(from), blocks[from].movable else { return nil }
    let ids = blocks.filter(\.movable).map(\.id)
    let i = blocks.prefix(from).filter(\.movable).count
    let j = blocks.prefix(max(0, to)).filter(\.movable).count
    var result = ids
    result.move(fromOffsets: IndexSet(integer: i), toOffset: j)
    return result == ids ? nil : result
  }
}

struct FormRows: View {
  @EnvironmentObject var host: Host
  let group: Node
  @State private var local: [String]?
  var body: some View {
    let rows = host.children(group)
    let order = group["order"].split(separator: "\n").map(String.init)
    let blocks = FormBlock.arrange(rows, order: local ?? order)
    let movable = blocks.filter(\.movable).count > 1
    let move: (Int, Int) -> Void = { index, destination in
      guard let ids = FormBlock.move(blocks, from: index, to: destination) else { return }
      let slots = Set(ids)
      var next = ids.makeIterator()
      local = blocks.map { slots.contains($0.id) ? next.next() ?? $0.id : $0.id }
      host.event(
        group, "reorder", ["item": blocks[index].id, "order": ids.joined(separator: "\n")])
    }
    ForEach(blocks) { block in
      VStack(alignment: .leading) {
        Widget(n: block.row)
        ForEach(block.attached) { field in Widget(n: field) }
      }
      .moveDisabled(!block.movable)
      .contextMenu {
        if movable, block.movable, let i = blocks.firstIndex(where: { $0.id == block.id }) {
          Button("Move Up", systemImage: "arrow.up") { move(i, i - 1) }
            .disabled(!blocks.prefix(i).contains(where: \.movable))
          Button("Move Down", systemImage: "arrow.down") { move(i, i + 2) }
            .disabled(!blocks.dropFirst(i + 1).contains(where: \.movable))
        }
      }
    }.onMove(
      perform: movable
        ? { offsets, destination in
          if offsets.count == 1, let index = offsets.first { move(index, destination) }
        } : nil
    )
    .onChange(of: group["order"]) { _, _ in local = nil }
  }
}

// Outside a Form there is no Section host to draw the title and footer.
struct StandaloneGroup: View {
  let group: Node
  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      if group.has("plain") {
        if !group.title.isEmpty { Text(verbatim: group.title).font(.headline) }
        FormRows(group: group)
      } else {
        GroupBox {
          VStack(alignment: .leading, spacing: 10) { FormRows(group: group) }
            .frame(maxWidth: .infinity, alignment: .leading)
        } label: {
          if !group.title.isEmpty { Text(verbatim: group.title) }
        }
      }
      GroupFooter(group: group).font(.footnote).foregroundStyle(.secondary)
    }
  }
}

struct GroupFooter: View {
  let group: Node
  var body: some View {
    if !group["note"].isEmpty { Text(verbatim: group["note"]) }
    if !group["footer"].isEmpty { Text(verbatim: group["footer"]) }
  }
}
