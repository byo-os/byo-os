import SwiftUI

struct RowAction: Identifiable, Equatable {
  let edge: String
  let id: String
  let title: String
  let icon: String?
  let destructive: Bool

  static func actions(_ key: String, list: Node, item: Node?) -> [Self] {
    // A row can suppress inherited actions with an explicitly empty value.
    let raw = item?.property(key) as? String ?? list[key]
    return raw.split(whereSeparator: { $0.isNewline }).compactMap { line -> Self? in
      let pair = line.split(separator: "=", maxSplits: 1)
      guard pair.count == 2 else { return nil }
      let fields = pair[1].split(separator: ",", maxSplits: 2, omittingEmptySubsequences: false)
      guard let title = fields.first, !title.isEmpty else { return nil }
      let id = String(pair[0])
      let names = fields.count > 1 ? String(fields[1]) : ""
      let icon = Node(["kind": "icon", "id": id, "props": ["name": names]]).symbol
      return Self(
        edge: key, id: id, title: String(title), icon: icon,
        destructive: fields.count == 3 && fields[2] == "danger")
    }
  }

}

// A virtual list can reuse the same item ID and index for the next message.
// Capture only the active row’s content when making its action buttons. Store
// immutable strings because text nodes share mutable LiveProperties.
struct RowTarget {
  let list: Node
  let item: Node
  let index: Int
  private let content: [String]

  @MainActor init(_ host: Host, list: Node, item: Node, index: Int) {
    self.list = list
    self.item = item
    self.index = index
    content = Self.labels(item, in: host)
  }

  @MainActor private static func labels(_ item: Node, in host: Host) -> [String] {
    var result: [String] = []
    func append(_ node: Node) {
      result.append(node.id)
      if node.kind == "text" { result.append(node["content"]) }
      if node.has("label") { result.append(node["label"]) }
      for id in node.children {
        if let child = host.nodes[id], !child.hidden { append(child) }
      }
    }
    append(item)
    return result
  }

  @MainActor private func resolve(_ host: Host) -> (Node, Node)? {
    guard let live = host.nodes[list.id], live.kind == list.kind,
      live.baseRecord["handle"] as? Int == list.baseRecord["handle"] as? Int,
      !live.has("disabled"), host.visible(live),
      let row = host.nodes[item.id], row.kind == item.kind, row.parent == live.id,
      !row.has("disabled"), !row.has("heading"), !row.has("editing"), host.visible(row),
      row["key"] == item["key"], index >= 0,
      index < (Int(live["count"]) ?? live.children.count),
      (Int(row["index"]) ?? live.children.firstIndex(of: row.id)) == index,
      Self.labels(row, in: host) == content
    else { return nil }
    return (live, row)
  }

  @MainActor @discardableResult
  func perform(_ action: RowAction, in host: Host) -> Bool {
    guard let (live, row) = resolve(host),
      RowAction.actions(action.edge, list: live, item: row).prefix(3).contains(action)
    else { return false }
    host.event(live, "press", ["index": String(index), "action": action.id])
    return true
  }

  @MainActor func open(in host: Host) {
    guard let (live, _) = resolve(host) else { return }
    host.event(live, "open", ["index": String(index)])
  }
}

struct ListActions: ViewModifier {
  @EnvironmentObject var host: Host
  let list: Node
  let item: Node?
  let index: Int
  func buttons(_ actions: [RowAction], for target: RowTarget) -> some View {
    ForEach(actions.prefix(3)) { action in
      Button(role: action.destructive ? .destructive : nil) {
        target.perform(action, in: host)
      } label: {
        if let icon = action.icon {
          Label(action.title, systemImage: icon)
        } else {
          Text(verbatim: action.title)
        }
      }
    }
  }
  @ViewBuilder func body(content: Content) -> some View {
    if let item, !list.has("disabled"), !item.has("heading"), !item.has("disabled"),
      !item.has("editing")
    {
      let leading = RowAction.actions("swipe-start", list: list, item: item)
      let trailing = RowAction.actions("swipe", list: list, item: item)
      let customMenu = host.rowReceiver(item, in: list) != nil
      if leading.isEmpty && trailing.isEmpty {
        if customMenu {
          content.modifier(RowMenu(list: list, item: item, index: index))
        } else {
          content.contextMenu {
            let target = RowTarget(host, list: list, item: item, index: index)
            Button("Open") { target.open(in: host) }
          }
        }
      } else {
        let target = RowTarget(host, list: list, item: item, index: index)
        let row =
          content
          .swipeActions(edge: .leading) { buttons(leading, for: target) }
          .swipeActions(edge: .trailing) { buttons(trailing, for: target) }
        if customMenu {
          row.modifier(RowMenu(list: list, item: item, index: index))
        } else {
          row.contextMenu {
            Button("Open") { target.open(in: host) }
            buttons(leading, for: target)
            buttons(trailing, for: target)
          }
        }
      }
    } else {
      content
    }
  }
}

struct PullRefresh: ViewModifier {
  @EnvironmentObject var host: Host
  let node: Node
  @State private var pulling = false
  @MainActor func request() async {
    guard !pulling, host.nodes[node.id]?.has("refreshing") == false else { return }
    pulling = true
    defer { pulling = false }
    host.event(node, "refresh")
    // The application has one second to acknowledge the request.
    for _ in 0..<20 {
      guard !Task.isCancelled, let current = host.nodes[node.id] else { return }
      if current.has("refreshing") { break }
      try? await Task.sleep(for: .milliseconds(50))
    }
    while !Task.isCancelled && host.nodes[node.id]?.has("refreshing") == true {
      try? await Task.sleep(for: .milliseconds(100))
    }
  }
  @ViewBuilder func body(content: Content) -> some View {
    if node.has("refreshes") {
      content.refreshable { await request() }
        .overlay(alignment: .top) {
          if node.has("refreshing") && !pulling {
            ProgressView().padding(.top, 8).allowsHitTesting(false)
          }
        }
    } else {
      content
    }
  }
}

// Leave native List selection in charge of keyboard and modifier gestures.
// Grids have no selection binding and need explicit activation.
struct RowActivation: ViewModifier {
  @EnvironmentObject var host: Host
  let list: Node
  let item: Node?
  let index: Int
  let gridTap: () -> Void
  func tap() {
    if list.kind == "grid-view" {
      gridTap()
      return
    }
    let i = String(index)
    if list["selection"] != "none" {
      host.selections[list.id] = i
      host.event(list, "select", ["selected": i, "current": i])
    }
    if host.phone && list["tap"] == "open" { host.event(list, "open", ["index": i]) }
  }
  @ViewBuilder func body(content: Content) -> some View {
    if let item, !item.has("disabled"), !item.has("heading"), !item.has("editing") {
      if host.phone && list["tap"] == "open" {
        content.onTapGesture { tap() }
      } else if list.kind == "grid-view" {
        content.onTapGesture(count: 2) {
          gridTap()
          host.event(list, "open", ["index": String(index)])
        }.onTapGesture { tap() }
      } else {
        content.simultaneousGesture(
          TapGesture(count: 2).onEnded { host.event(list, "open", ["index": String(index)]) })
      }
    } else {
      content
    }
  }
}
