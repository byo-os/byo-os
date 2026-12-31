import SwiftUI

extension Host {
  var windowTabs: Node? {
    guard let window else { return nil }
    return nodes.matching("tab-view").first { $0["window"] == window.id && visible($0) }
  }
  func tabs(_ group: Node) -> [Node] {
    let order =
      group.has("order")
      ? group["order"].split(separator: " ").map(String.init) : tabOrder[group.id] ?? []
    let items = group.children.compactMap { nodes[$0] }.filter { $0.kind == "tab" && visible($0) }
    let ids = Set(items.map(\.id))
    var seen = Set<String>()
    let all = (order + items.map(\.id)).filter { ids.contains($0) && seen.insert($0).inserted }
      .compactMap { nodes[$0] }
    return all.filter { $0.has("pinned") } + all.filter { !$0.has("pinned") }
  }
  func activeTab(_ group: Node) -> Node? {
    let selected = group.has("active") ? group["active"] : tabSelection[group.id]
    let items = tabs(group)
    return items.first { $0.id == selected } ?? items.first
  }
  func selectTab(_ group: Node, _ page: Node) {
    if !group.has("active") { tabSelection[group.id] = page.id }
    event(page, "select")
    if tabOverview == group.id { presentTabs(group, false) }
  }
  func stepTab(_ group: Node, to: String?, by: Int) {
    let items = tabs(group)
    guard !items.isEmpty else { return }
    if let to {
      if let page = items.first(where: { $0.id == to }) { selectTab(group, page) }
      return
    }
    let index = items.firstIndex(where: { $0.id == activeTab(group)?.id }) ?? 0
    selectTab(group, items[(index + by % items.count + items.count) % items.count])
  }
  func presentTabs(_ group: Node, _ open: Bool) {
    guard (tabOverview == group.id) != open else { return }
    tabOverview = open ? group.id : nil
    event(group, "overview", open ? ["open": true] : [:])
  }
  func moveTab(_ group: Node, _ page: Node, to index: Int) {
    var ids = tabs(group).map(\.id)
    guard let old = ids.firstIndex(of: page.id), ids.indices.contains(index), old != index else {
      return
    }
    ids.remove(at: old)
    ids.insert(page.id, at: index)
    if !group.has("order") { tabOrder[group.id] = ids }
    event(page, "move", ["index": String(index), "order": ids.joined(separator: " ")])
  }
}

struct PageTabs: View {
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    let choices = (n.record["options"] as? [[String]] ?? []).filter { $0.count >= 2 }
    let selection = host.choiceBinding(n)
    let value = selection.wrappedValue
    let picker = Picker(n.title, selection: selection) {
      ForEach(choices.indices, id: \.self) { i in Text(choices[i][1]).tag(choices[i][0]) }
    }.labelsHidden()
    VStack {
      ViewThatFits(in: .horizontal) {
        picker.pickerStyle(.segmented).fixedSize()
        picker.pickerStyle(.menu)
      }
      if let page = host.nodes["/slot/" + n.id + "/" + value] { Widget(n: page).id(page.id) }
    }
  }
}

struct TabActions: View {
  @EnvironmentObject var host: Host
  let group: Node
  let tab: Node
  var body: some View {
    if group.has("pinnable") {
      Button(
        tab.has("pinned") ? "Unpin Tab" : "Pin Tab",
        systemImage: tab.has("pinned") ? "pin.slash" : "pin"
      ) {
        host.event(tab, "pin", tab.has("pinned") ? [:] : ["pinned": true])
      }
    }
    if tab.has("sound") {
      Button(tab["sound"] == "muted" ? "Unmute" : "Mute", systemImage: "speaker.wave.2") {
        host.event(tab, "mute", tab["sound"] == "muted" ? [:] : ["muted": true])
      }
    }
    if group.has("detachable") && host.tabs(group).count > 1 {
      Button("Move Tab to New Window", systemImage: "macwindow.badge.plus") {
        host.presentTabs(group, false)
        host.event(tab, "detach")
      }
    }
    if !tab.has("fixed") && !tab.has("pinned") {
      Button("Close Tab", systemImage: "xmark") {
        host.presentTabs(group, false)
        host.event(tab, "close")
      }
    }
  }
}

struct Tabs: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State var query = ""
  @ViewBuilder func label(_ tab: Node) -> some View {
    HStack {
      if tab.has("loading") {
        ProgressView().controlSize(.small)
      } else if let icon = tab.symbol {
        Image(systemName: icon)
      }
      Text(tab.title).lineLimit(1).truncationMode(.middle)
      if tab.has("edited") { Image(systemName: "circle.fill").font(.caption2) }
    }
  }
  func list(_ pages: [Node]) -> some View {
    List {
      ForEach(pages) { tab in
        Button {
          host.selectTab(n, tab)
        } label: {
          HStack {
            label(tab)
            Spacer()
            if host.activeTab(n)?.id == tab.id {
              Image(systemName: "checkmark").foregroundStyle(.tint)
            }
          }.contentShape(Rectangle())
        }.buttonStyle(.plain)
          .contextMenu { TabActions(group: n, tab: tab) }
          .swipeActions {
            if !tab.has("fixed") && !tab.has("pinned") {
              Button("Close", role: .destructive) { host.event(tab, "close") }
            }
          }
      }.onMove { source, destination in
        if query.isEmpty, let index = source.first {
          host.moveTab(n, pages[index], to: destination > index ? destination - 1 : destination)
        }
      }
    }
  }
  @ViewBuilder var buttons: some View {
    if n.has("new") { Button("New Tab", systemImage: "plus") { host.event(n, "new") } }
    if n.has("overview") {
      Button("Show All Tabs", systemImage: "square.on.square") { host.presentTabs(n, true) }
    }
  }
  var body: some View {
    let pages = host.tabs(n)
    let active = host.activeTab(n)
    let binding = Binding(
      get: { active?.id ?? "" },
      set: { id in
        if let tab = pages.first(where: { $0.id == id }), id != active?.id {
          host.selectTab(n, tab)
        }
      })
    let show = n["bar"] == "always" || (pages.count > 1 && n["bar"] != "never")
    let vertical = n["orientation"] == "vertical"
    let layout =
      vertical ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
    layout {
      if show {
        if vertical {
          VStack {
            list(pages).listStyle(.sidebar)
            HStack { buttons }.labelStyle(.iconOnly)
          }.frame(width: n.number("sidebar-width", 200))
        } else {
          HStack {
            let picker = Picker("Tabs", selection: binding) {
              ForEach(pages) { tab in Text(tab.title).tag(tab.id) }
            }.labelsHidden()
            ViewThatFits(in: .horizontal) {
              picker.pickerStyle(.segmented).fixedSize()
              picker.pickerStyle(.menu)
            }
            Spacer(minLength: 0)
            if let active {
              Menu("Tab Actions", systemImage: "ellipsis.circle") {
                TabActions(group: n, tab: active)
              }
            }
            buttons
          }.labelStyle(.iconOnly).padding(.horizontal, 8).padding(.vertical, 4)
        }
      }
      if n.has("shared"), let slot = host.nodes["/slot/" + n.id + "/content"] {
        Widget(n: slot)
      } else if let active {
        Widget(n: active).id(active.id)
      }
    }
    .sheet(
      isPresented: Binding(get: { host.tabOverview == n.id }, set: { host.presentTabs(n, $0) })
    ) {
      let filtered = pages.filter {
        query.isEmpty || $0.title.localizedCaseInsensitiveContains(query)
      }
      NavigationStack {
        list(filtered).searchable(text: $query)
          .onSubmit(of: .search) { if let tab = filtered.first { host.selectTab(n, tab) } }
          .navigationTitle("Tabs")
          .toolbar {
            ToolbarItem(placement: .cancellationAction) {
              Button("Done") { host.presentTabs(n, false) }
            }
            if n.has("new") {
              ToolbarItem(placement: .primaryAction) {
                Button("New Tab", systemImage: "plus") { host.event(n, "new") }
              }
            }
          }
      }.frame(minWidth: 300, minHeight: 280).onDisappear { query = "" }
    }
  }
}
