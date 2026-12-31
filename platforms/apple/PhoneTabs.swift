#if os(iOS)
  import SwiftUI

  @MainActor @Observable final class SidebarPreference {
    static let shared = SidebarPreference()
    var value = ""
    func mode(_ fallback: String, names: [String]) -> String {
      var common: String?
      for token in value.split(whereSeparator: { $0.isWhitespace || $0 == "," }) {
        let parts = token.split(separator: "=", maxSplits: 1)
        guard let end = parts.last, ["auto", "tabs", "pages"].contains(end) else { continue }
        if parts.count == 1 {
          common = common ?? String(end)
        } else if names.contains(where: {
          $0.caseInsensitiveCompare(String(parts[0])) == .orderedSame
        }) {
          return String(end)
        }
      }
      return common ?? fallback
    }
  }

  // A source list describes destinations for one live controller. Mount only
  // the selected page so hidden tabs never send layout, focus or range events.
  struct PhoneTabs {
    struct Entry: Identifiable {
      let id: Int
      let node: Node?
      var label: String { node?.title ?? "More" }
      var symbol: String { node?.symbol ?? (node == nil ? "ellipsis.circle" : "square") }
      var badge: Text? {
        guard let node else { return nil }
        let value = node["badge"].isEmpty ? node["count"] : node["badge"]
        return value.isEmpty ? nil : Text(verbatim: value)
      }
    }
    static let more = -1
    let split: Node
    let list: Node
    let entries: [Entry]
    let selected: Int
    let sidebar: Bool
    var usesPanes: Bool { ["content", "sidebar"].contains(split["panes"]) }
    var moreDetail: Bool { selected == Self.more && !sidebar }
    var title: String {
      let value = split[sidebar ? "sidebar-title" : "title"]
      return value.isEmpty ? entries.first(where: { $0.id == selected })?.label ?? "" : value
    }
    @MainActor init?(_ split: Node, list: Node, host: Host, mode: String) {
      let rows = host.children(list).filter { $0.kind == "source-item" }
      let count = Int(list["count"]) ?? rows.count
      guard count > 1, count == rows.count else { return nil }
      var own: [Entry] = []
      var others = false
      var seen = Set<Int>()
      for (offset, item) in rows.enumerated() {
        let index = Int(item["index"]) ?? offset
        guard (0..<count).contains(index), seen.insert(index).inserted else { return nil }
        if item.has("heading") { continue }
        if item.number("level") > 0 || item.has("disabled") {
          others = true
          continue
        }
        guard !item["label"].isEmpty else { return nil }
        own.append(Entry(id: index, node: item))
      }
      guard own.count > 1 else { return nil }
      let overflow = others || own.count > 5
      if mode == "auto" && (overflow || own.contains(where: { $0.node?["icon"].isEmpty == true })) {
        return nil
      }
      own.sort { $0.id < $1.id }
      var tabs = Array(own.prefix(overflow ? 4 : 5))
      if overflow { tabs.append(Entry(id: Self.more, node: nil)) }
      let current = Int(host.selections[list.id] ?? list["selected"])
      let manual = ["sidebar", "content"].contains(split["panes"])
      let show =
        overflow
        && (manual ? split["panes"] == "sidebar" : host.moreList == list.id || current == nil)
      self.split = split
      self.list = list
      entries = tabs
      sidebar = show
      selected =
        show
        ? Self.more
        : tabs.first(where: { $0.id == current })?.id ?? (overflow ? Self.more : tabs[0].id)
    }
    @MainActor func choose(_ index: Int, host: Host) {
      guard let tab = entries.first(where: { $0.id == index }) else { return }
      if let item = tab.node {
        host.chooseSource(list, item, index)
      } else if usesPanes {
        if split["panes"] != "sidebar" { host.control(split, 5) }
      } else {
        host.moreList = list.id
      }
    }
  }

  extension Host {
    var phoneTabs: PhoneTabs? {
      guard phone, let window, !fullScreen else { return nil }
      let splits = nodes.paths(to: "navigation-view")
      guard splits.contains(window.id) else { return nil }
      let lists = nodes.paths(to: "source-list")
      func first(_ node: Node, _ kind: String) -> Node? {
        let paths = kind == "navigation-view" ? splits : lists
        if node.kind == kind { return node }
        guard
          ["app-window", "view", "slot", "navigation-view", "tab", "tab-view"].contains(node.kind)
        else { return nil }
        for id in node.children where paths.contains(id) {
          guard let child = nodes[id], visible(child), !child.absolute else { continue }
          if node.kind == "tab-view", child.kind == "tab", activeTab(node)?.id != id { continue }
          if let hit = first(child, kind) { return hit }
        }
        return nil
      }
      guard var split = first(window, "navigation-view") else { return nil }
      func side(_ node: Node) -> Node? {
        guard let data = node.record["navigation"] as? Object, let id = data["sidebar"] as? String
        else { return nil }
        return nodes[id]
      }
      if let slot = side(split), let nested = first(slot, "navigation-view"),
        nested["inside"] == "sidebar"
      {
        split = nested
      }
      let mode = SidebarPreference.shared.mode(
        split["compact"],
        names: [
          name, window["app-id"],
          "org.byo." + applicationTitle(name).replacingOccurrences(of: " ", with: ""),
        ])
      guard mode == "tabs" || mode == "auto", split["side"] != "right" else { return nil }
      let list: Node?
      if !split["tabs"].isEmpty {
        list = nodes[split["tabs"]]
      } else if let slot = side(split), let found = first(slot, "source-list") {
        list = found
      } else {
        let candidates = nodes.matching("source-list")
        list = candidates.count == 1 ? candidates.first : nil
      }
      guard let list, list.kind == "source-list" else { return nil }
      return PhoneTabs(split, list: list, host: self, mode: mode)
    }
  }

  extension EnvironmentValues {
    @Entry var phoneTabPane: (id: String, sidebar: Bool)? = nil
  }

  struct PhoneTabBar<Page: View>: View {
    @ObservedObject var host: Host
    let tabs: PhoneTabs
    let path: [String]
    @ViewBuilder var page: ([String], Bool) -> Page
    var body: some View {
      let inner = path.filter { $0 != tabs.split.id }
      let route = tabs.sidebar ? [] : (tabs.moreDetail ? [tabs.split.id] : []) + inner
      let history = Binding(
        get: { route },
        set: { next in
          guard next.count < route.count, let id = route.last else { return }
          if id == tabs.split.id {
            tabs.choose(PhoneTabs.more, host: host)
          } else if let split = host.nodes[id] {
            host.control(split, 5)
          }
        })
      TabView(selection: Binding(get: { tabs.selected }, set: { tabs.choose($0, host: host) })) {
        ForEach(tabs.entries) { tab in
          Group {
            if tab.id == tabs.selected {
              NavigationStack(path: history) {
                page([], tab.id == PhoneTabs.more)
                  .navigationDestination(for: String.self) { id in
                    if let index = route.firstIndex(of: id) {
                      page(Array(route.prefix(index + 1)), false)
                    }
                  }
              }
            } else {
              Color.clear
            }
          }.tabItem { Label(tab.label, systemImage: tab.symbol) }.badge(tab.badge).tag(tab.id)
        }
      }
      .task(id: tabs.split.id) {
        if tabs.split["panes"] == "sidebar" || tabs.list["selected"].isEmpty {
          let current = Int(tabs.list["selected"]) ?? tabs.selected
          if current != PhoneTabs.more { tabs.choose(current, host: host) }
        }
      }
    }
  }
#endif
