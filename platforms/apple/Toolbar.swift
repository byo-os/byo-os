import SwiftUI

extension Host {
  // Find the active pane's search field. Hidden tabs and inactive
  // navigation columns must not receive edits from native search.
  private func searchField(_ root: Node, paths: Set<String>) -> Node? {
    if root.kind == "text-field" && root["purpose"] == "search" { return root }
    guard paths.contains(root.id) else { return nil }
    var inner = root.children.filter(paths.contains).compactMap { nodes[$0] }.filter(visible)
    if let nav = root.record["navigation"] as? Object, let side = nav["sidebar"] as? String,
      let panes = activePanes(root)
    {
      inner = inner.filter { panes[$0.id == side ? "sidebar" : "content"] == true }
    }
    if root.kind == "tab-view" {
      inner = inner.filter { $0.id == activeTab(root)?.id || $0.kind != "tab" }
    }
    for child in inner where child.kind == "text-field" || !child.children.isEmpty {
      if let field = searchField(child, paths: paths) { return field }
    }
    return nil
  }
  var search: Node? { window.flatMap { searchField($0, paths: nodes.paths(to: "text-field")) } }
  func visible(_ n: Node) -> Bool {
    !n.hidden && !n.classes.contains(phone ? "phone:hidden" : "desktop:hidden")
  }

  func onActivePage(_ node: Node) -> Bool {
    var child = node
    var seen = Set<String>()
    while let id = child.parent, let parent = nodes[id], seen.insert(id).inserted {
      if !visible(parent) { return false }
      if parent.kind == "tab-view", child.kind == "tab", activeTab(parent)?.id != child.id {
        return false
      }
      if let nav = parent.record["navigation"] as? Object, let side = nav["sidebar"] as? String,
        let panes = activePanes(parent),
        panes[child.id == side ? "sidebar" : "content"] != true
      {
        return false
      }
      child = parent
    }
    return true
  }

  // Project only the active window's top bar. Nested or explicitly
  // positioned toolbars must remain where the page put them.
  var titleBar: Node? {
    guard let window else { return nil }
    return nodes.matching("toolbar").filter { node in
      node["window"] == window.id && visible(node) && onActivePage(node)
        && !node.absolute && ["", "top"].contains(node["position"])
        && !node.classes.contains("desktop:hidden") && node.classes.contains("w-full")
    }.min { $0.id < $1.id }
  }

  // Follow only the selected branch, including nested split views.
  // One native stack carries their path on compact displays.
  func stack(_ node: Node) -> [String] {
    stack(node, paths: nodes.paths(to: "navigation-view"))
  }
  private func stack(_ node: Node, paths: Set<String>) -> [String] {
    guard paths.contains(node.id) else { return [] }
    var inner = children(node, restrictedTo: paths)
    var result: [String] = []
    if let nav = node.record["navigation"] as? Object,
      let panes = nav["compact"] as? [String: Bool], let side = nav["sidebar"] as? String
    {
      if panes["back"] == true { result.append(node.id) }
      inner = inner.filter { panes[$0.id == side ? "sidebar" : "content"] == true }
    }
    if node.kind == "tab-view" {
      inner = inner.filter { $0.id == activeTab(node)?.id || $0.kind != "tab" }
    }
    for child in inner where !child.children.isEmpty {
      let path = stack(child, paths: paths)
      if !path.isEmpty {
        result += path
        break
      }
    }
    return result
  }

  var document: Node? {
    guard let window else { return nil }
    return nodes.matching("document-title").first {
      $0["window"] == window.id && visible($0) && onActivePage($0)
    }
  }
  var toolbarHeading: String? {
    guard let bar = titleBar else { return nil }
    for item in toolbarItems(bar) where item.kind == "toolbar-item" && item.has("flexible") {
      let parts = children(item)
      if parts.count == 1, let text = parts.first, text.kind == "text", !text.title.isEmpty {
        return text.title
      }
    }
    return nil
  }
  @ViewBuilder func menuEntry(_ button: Node) -> some View {
    let host = self
    let action = {
      if button.has("toggles") { host.toggle(button["toggles"]) } else { host.control(button, 0) }
    }
    let label = Group {
      if let icon = button.symbol {
        Label(button.title, systemImage: icon)
      } else {
        Text(verbatim: button.title)
      }
    }
    Group {
      if let menu = host.nodes[button["menu"]] {
        Menu {
          MenuItems(n: menu).environmentObject(host)
        } label: {
          label
        }
      } else if button.has("selected") || button.has("pressed") {
        Toggle(isOn: Binding(get: { true }, set: { _ in action() })) { label }
      } else {
        Button(action: action) { label }
      }
    }.disabled(button.has("disabled")).accessibilityIdentifier(button.id)
  }
  func toolbarItems(_ bar: Node) -> [Node] {
    children(bar).filter { $0.kind != "toolbar-space" }
  }
}

struct WindowBar: ToolbarContent {
  @ObservedObject private var activities = Activities.shared
  @ObservedObject var host: Host
  let library: Library
  var inTabs = false
  var backAction: Node? {
    #if os(iOS)
      guard host.phone, let bar = host.titleBar, let window = host.window,
        host.stack(window).isEmpty
      else { return nil }
      return host.toolbarItems(bar).first(where: isBack)
    #else
      return nil
    #endif
  }
  func isBack(_ item: Node) -> Bool {
    item.kind == "button" && ["return", "back"].contains(item["name"])
      && item.symbol == "chevron.left"
  }
  /// iOS shows this field by itself, see `searchable`.
  func holdsSearch(_ node: Node) -> Bool {
    #if os(iOS)
      if let search = host.search, node.id == search.id { return true }
      let inner = host.nodes[node.id]?.children ?? []
      guard node.kind == "view", inner.count == 1, let child = host.nodes[inner[0]] else {
        return false
      }
      return holdsSearch(child)
    #else
      return false
    #endif
  }
  var items: [Node] {
    let all = host.titleBar.map(host.toolbarItems) ?? []
    let available = all.filter { item in
      if item.has("toggles"), let node = host.nodes[item["toggles"]],
        node["panes"] == "sidebar" || node["panes"] == "content"
      {
        return false
      }
      #if os(iOS)
        // Either the stack or the leading toolbar item supplies Back.
        if host.phone && isBack(item) { return false }
      #endif
      // A leading NavigationSplitView already supplies this action.
      // Trailing inspectors still need the controller's own toggle.
      if let split = host.nodes[item["toggles"]],
        split.kind == "navigation-view", split["side"] != "right",
        split.record["navigation"] is Object
      {
        return false
      }
      guard item.kind == "toolbar-item" || item.kind == "button-group" else { return true }
      let visible = host.children(item)
      guard !visible.isEmpty else { return false }
      // Window chrome owns a document title. Empty conditional groups
      // must disappear entirely or AppKit measures a zero-size toolbar item.
      // The same goes for a field that is the search of the window.
      return !visible.allSatisfy {
        $0.kind == "document-title" || holdsSearch($0)
          || (item.has("flexible") && $0.kind == "text")
      }
    }
    #if os(iOS)
      // The software keyboard hides the bottom toolbar during editing.
      // Keep menu triggers in the navigation bar while their anchor is needed.
      if !host.phone, available.count > 3,
        let trigger = available.firstIndex(where: { $0.has("opens-menu") }), trigger >= 2
      {
        var ordered = available
        ordered.insert(ordered.remove(at: trigger), at: 1)
        return ordered
      }
    #endif
    return available
  }
  #if os(iOS)
    // Always-visible editors must stay reachable when selection adds actions.
    // A view around the field can own key events. Keep that wrapper mounted.
    var location: Node? {
      guard !inTabs else { return nil }
      return items.first { item in
        guard item.has("field"), item.has("always") || (host.phone && item.has("flexible"))
        else { return false }
        var inner = host.children(item)
        while inner.count == 1, let wrapper = inner.first, wrapper.kind == "view" {
          inner = host.children(wrapper)
        }
        return inner.count == 1 && inner[0].kind == "text-field" && inner[0]["purpose"] != "search"
      }
    }
    var locationActions: [Node] {
      let field = location?.id
      return items.filter { $0.id != field }
    }
    // A button group can expand into several separate system items. Give
    // the compact navigation title space before assigning bottom actions.
    var topCount: Int {
      let actions = items
      if compactGroup { return 0 }
      let limit = actions.count > 3 ? 2 : 3
      guard host.phone else { return limit }
      var remaining = backAction == nil ? 2 : 1
      for (index, item) in actions.prefix(limit).enumerated() {
        let width =
          item.kind == "button-group" || item.kind == "toolbar-item"
          ? max(1, host.children(item).count) : 1
        if width > remaining { return index }
        remaining -= width
      }
      return min(actions.count, limit)
    }
    var overflowItems: [Node] {
      if inTabs { return Array(items.dropFirst(topCount)) }
      return location == nil
        ? Array(items.dropFirst(topCount + 4)) : Array(locationActions.dropFirst(4))
    }
  #endif

  // A picker can occupy most of a compact navigation bar, truncating
  // even short titles. Keep the whole group together in the bottom bar.
  var compactGroup: Bool {
    guard !inTabs, host.phone, items.count <= 3 else { return false }
    if host.search != nil && items.count <= 2 { return true }
    return items.contains { item in
      item.kind == "select" || host.children(item).contains { $0.kind == "select" }
    }
  }
  var body: some ToolbarContent {
    if let sampler = host.pixelSampler {
      ToolbarItem(placement: .primaryAction) {
        PixelTool(sampler: sampler)
      }
    }
    if let item = activities.items.first {
      ToolbarItem(placement: .primaryAction) {
        Button {
          host.showActivities.toggle()
        } label: {
          if item.running {
            #if os(iOS)
              Image(systemName: "chart.bar.xaxis")
            #else
              ProgressView(value: item.fraction).progressViewStyle(.circular).controlSize(.small)
            #endif
          } else {
            Image(
              systemName: item.state == "failed"
                ? "exclamationmark.triangle"
                : item.state == "done" ? "checkmark.circle" : "pause.circle")
          }
        }.accessibilityLabel("Background Tasks").help("Background Tasks")
          .popover(isPresented: $host.showActivities) { ActivityPanel(compact: host.phone) }
      }
    }
    if let back = backAction {
      ToolbarItem(placement: .navigation) { Tool(n: back).environmentObject(host) }
    }
    ToolbarItem(placement: backAction == nil ? .navigation : .primaryAction) {
      Menu {
        Button("Notifications", systemImage: host.notices.isEmpty ? "bell" : "bell.badge") {
          host.showNotices = true
        }
        if host.windows.count > 1 {
          Section("Windows") {
            ForEach(host.windows) { window in Button(window.title) { host.active = window.id } }
          }
        }
        if let group = host.windowTabs {
          Section {
            if group.has("new") {
              Button("New Tab", systemImage: "plus") { host.event(group, "new") }
            }
            if group.has("overview") {
              Button("Show All Tabs", systemImage: "square.on.square") {
                host.presentTabs(group, true)
              }
            }
            if let tab = host.activeTab(group) {
              TabActions(group: group, tab: tab).environmentObject(host)
            }
          }
        }
        if let menu = host.menu {
          Divider()
          MenuItems(n: menu).environmentObject(host)
        }
        if let bar = host.titleBar {
          Button("Customize Toolbar…", systemImage: "slider.horizontal.3") {
            host.customize = bar.id
          }
        }
      } label: {
        Label("Actions", systemImage: "ellipsis.circle")
          .onChange(of: activities.items.isEmpty) {
            if activities.items.isEmpty { host.showActivities = false }
          }
      }
    }
    #if os(iOS)
      if let window = host.window, host.windows.first?.id != window.id, host.titleBar == nil,
        !window.has("parent")
      {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { host.event(window, "close") }
        }
      }
    #endif
    if let media = host.nodes.matching("media-view").first(where: {
      $0["window"] == host.window?.id && host.visible($0)
        && $0.has("controls") && !$0["buttons"].isEmpty && !$0["path"].isEmpty
    }) {
      #if os(iOS)
        ToolbarItemGroup(placement: .bottomBar) {
          PlaybackActions(n: media).environmentObject(host)
        }
      #else
        ToolbarItemGroup(placement: .primaryAction) {
          PlaybackActions(n: media).environmentObject(host)
        }
      #endif
    }
    if host.titleBar == nil, let group = host.windowTabs, group["bar"] != "always",
      group["bar"] != "never", host.tabs(group).count == 1
    {
      if group.has("new") {
        ToolbarItem(placement: .primaryAction) {
          Button("New Tab", systemImage: "plus") { host.event(group, "new") }
        }
      }
      if group.has("overview") {
        ToolbarItem(placement: .primaryAction) {
          Button("Show All Tabs", systemImage: "square.on.square") { host.presentTabs(group, true) }
        }
      }
    }
    #if os(macOS)
      if !items.isEmpty {
        ToolbarItemGroup(placement: .primaryAction) {
          ForEach(items) { item in Tool(n: item).environmentObject(host) }
        }
      }
    #else
      if let field = location {
        ToolbarItem(placement: .principal) {
          Tool(n: field).environmentObject(host).font(.body)
            .frame(idealWidth: 340, maxWidth: .infinity)
        }
        ToolbarItemGroup(placement: .bottomBar) {
          ForEach(locationActions.prefix(4)) { item in Tool(n: item).environmentObject(host) }
          if !overflowItems.isEmpty {
            Button("More", systemImage: "ellipsis") { host.overflow = true }
          }
        }
      } else if !items.isEmpty {
        if compactGroup {
          ToolbarItemGroup(placement: .bottomBar) {
            ForEach(items) { item in Tool(n: item).environmentObject(host) }
          }
        } else {
          ToolbarItemGroup(placement: .primaryAction) {
            ForEach(items.prefix(topCount)) { item in
              Tool(n: item).environmentObject(host)
            }
          }
        }
        if inTabs && !overflowItems.isEmpty {
          ToolbarItem(placement: .primaryAction) {
            TabBarCommands(host: host, items: overflowItems)
          }
        } else if !compactGroup && items.count > topCount {
          ToolbarItemGroup(placement: .bottomBar) {
            ForEach(items.dropFirst(topCount).prefix(4)) { item in
              Tool(n: item).environmentObject(host)
            }
            if !overflowItems.isEmpty {
              Button {
                host.overflow = true
              } label: {
                Label("More", systemImage: "ellipsis")
              }
            }
          }
        }
      }
    #endif
  }
}

#if os(iOS)
  private struct TabBarCommands: View {
    @ObservedObject var host: Host
    let items: [Node]
    func commands(_ item: Node) -> [Node] {
      if item.kind == "button" { return [item] }
      if item.kind == "button-group" || item.kind == "toolbar-item" { return host.children(item) }
      return []
    }
    var body: some View {
      // A second bottom toolbar would be behind the native tab bar. Keep
      // ordinary commands in a menu, and arbitrary controls in a sheet.
      if items.allSatisfy({ item in
        let group = commands(item)
        return !group.isEmpty
          && group.allSatisfy { $0.kind == "button" && !$0.has("opens-menu") && !$0.title.isEmpty }
      }) {
        Menu {
          ForEach(items) { item in
            if item.kind == "button" {
              host.menuEntry(item)
            } else {
              Section(item.title) {
                ForEach(commands(item)) { button in host.menuEntry(button) }
              }
            }
          }
        } label: {
          Label("More Actions", systemImage: "ellipsis")
        }
      } else {
        Button("More Actions", systemImage: "ellipsis") { host.overflow = true }
      }
    }
  }
#endif

struct Tool: View {
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    let children = host.children(n)
    let selected = children.filter { $0.has("selected") }
    if n.kind == "button-group", !n.has("separators"), selected.count == 1,
      children.count > 1,
      children.allSatisfy({ $0.kind == "button" && !$0.has("menu") && !$0.has("toggles") })
    {
      let choice = Binding(
        get: { selected[0].id },
        set: { id in
          if let button = host.nodes[id], !button.has("disabled") { host.control(button, 0) }
        })
      let picker = Picker(n.title, selection: choice) {
        ForEach(children) { button in
          Group {
            if let icon = button.symbol {
              Image(systemName: icon).accessibilityLabel(button.title).help(button.title)
            } else {
              Text(button.title)
            }
          }.tag(button.id).disabled(button.has("disabled")).accessibilityIdentifier(button.id)
        }
      }.labelsHidden()
      ViewThatFits(in: .horizontal) {
        picker.pickerStyle(.segmented).fixedSize()
        picker.pickerStyle(.menu)
      }
    } else if n.kind == "toolbar-item" || n.kind == "button-group" {
      ForEach(children) { child in
        #if os(iOS)
          Widget(n: child).environment(\.isInBar, true)
        #else
          Widget(n: child)
        #endif
      }
    } else {
      Widget(n: n)
    }
  }
}

struct InlineBar: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var widths: [String: CGFloat] = [:]
  @State private var available: CGFloat = 0
  @State private var menuWidth: CGFloat = 48
  @Environment(\.dynamicTypeSize) private var textSize

  // Keep controls such as color wells in place. Only commands can move to
  // the system menu. Equal-priority groups leave from the trailing edge.
  func commands(_ item: Node) -> [Node] {
    let actions = item.kind == "button" ? [item] : host.children(item)
    guard ["button", "button-group", "toolbar-item"].contains(item.kind),
      actions.allSatisfy({ $0.kind == "button" && !$0.has("opens-menu") && !$0.title.isEmpty })
    else { return [] }
    return actions
  }
  static func overflow(
    _ items: [Node], widths: [String: CGFloat], available: CGFloat, menuWidth: CGFloat,
    eligible: Set<String>
  ) -> Set<String> {
    guard available > 0, items.allSatisfy({ widths[$0.id] != nil }) else { return [] }
    var used = items.reduce(CGFloat(12)) { $0 + (widths[$1.id] ?? 0) + 8 }
    guard used > available else { return [] }
    used += menuWidth + 8
    let order = items.indices.sorted { a, b in
      let left = items[a].number("priority")
      let right = items[b].number("priority")
      return left == right ? a > b : left < right
    }
    var hidden = Set<String>()
    for index in order where used > available && eligible.contains(items[index].id) {
      let id = items[index].id
      hidden.insert(id)
      used -= (widths[id] ?? 0) + 8
    }
    return hidden
  }
  func selection(_ item: Node) -> Node? {
    guard item.kind == "button-group", !item.has("separators") else { return nil }
    let buttons = commands(item)
    let chosen = buttons.filter { $0.has("selected") }
    guard buttons.count > 1, chosen.count == 1,
      buttons.allSatisfy({ !$0.has("toggles") && !$0.has("menu") })
    else { return nil }
    return chosen[0]
  }
  @ViewBuilder func compactPicker(_ item: Node, selected: Node) -> some View {
    let choice = Binding(
      get: { selected.id },
      set: { id in
        if let action = host.nodes[id], !action.has("disabled") { host.control(action, 0) }
      })
    Menu {
      Picker(item.title, selection: choice) {
        ForEach(commands(item)) { button in
          Group {
            if let symbol = button.symbol {
              Label(button.title, systemImage: symbol)
            } else {
              Text(verbatim: button.title)
            }
          }.tag(button.id).disabled(button.has("disabled"))
        }
      }
    } label: {
      Label(selected.title, systemImage: selected.symbol ?? "checkmark.circle").labelStyle(
        .iconOnly)
    }.accessibilityLabel(item.title).accessibilityValue(selected.title)
  }
  var contents: some View {
    let items = host.children(n)
    var measured = widths
    for item in items where item.kind == "toolbar-space" && item.has("flexible") {
      measured[item.id] = 0
    }
    let eligible = Set(items.filter { !commands($0).isEmpty }.map(\.id))
    var hidden = Self.overflow(
      items, widths: measured, available: available, menuWidth: menuWidth, eligible: eligible)
    // A segmented control may otherwise hide the currently active tool.
    // Reserve a single menu-sized control for it when the segments don't fit.
    var compact: Set<String> = []
    for item in items where hidden.contains(item.id) && selection(item) != nil {
      measured[item.id] = max(54, menuWidth)
      let remaining = Self.overflow(
        items, widths: measured, available: available, menuWidth: menuWidth, eligible: eligible)
      if !remaining.contains(item.id) {
        compact.insert(item.id)
        hidden = remaining
      } else {
        measured[item.id] = widths[item.id]
      }
    }
    let overflowIDs = hidden
    return ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: 8) {
        ForEach(items.filter { !overflowIDs.contains($0.id) }) { child in
          if child.kind == "toolbar-space" && child.has("flexible") {
            Spacer(minLength: 0)
          } else if compact.contains(child.id), let selected = selection(child) {
            compactPicker(child, selected: selected)
          } else {
            HStack(spacing: 8) { Tool(n: child) }.fixedSize()
              .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { width in
                widths[child.id] = width.rounded(.up)
              }
          }
        }
        if !hidden.isEmpty {
          Menu {
            ForEach(items.filter { overflowIDs.contains($0.id) }) { group in
              if group.kind == "button" {
                host.menuEntry(group)
              } else {
                Section(group.title) {
                  ForEach(commands(group)) { command in host.menuEntry(command) }
                }
              }
            }
          } label: {
            Label("More", systemImage: "ellipsis").labelStyle(.iconOnly)
          }
          .menuIndicator(.hidden)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { width in
            menuWidth = width.rounded(.up)
          }
        }
      }.padding(.horizontal, 10).padding(.vertical, 6)
        .frame(minWidth: available, alignment: .center)
    }.fixedSize(horizontal: false, vertical: true)
      .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { available = $0 }
      .onChange(of: textSize) { widths = widths.filter { !overflowIDs.contains($0.key) } }
  }
  var body: some View {
    if #available(macOS 26, iOS 26, *) {
      GlassEffectContainer(spacing: 8) { contents.buttonStyle(.glass).glassEffect() }
    } else {
      contents.background(.bar)
    }
  }
}

struct WindowChrome<Content: View>: View {
  @EnvironmentObject var host: Host
  @EnvironmentObject var library: Library
  @Environment(\.horizontalSizeClass) var sizeClass
  @State var query = ""
  var inColumn = false
  @ViewBuilder let content: () -> Content
  var title: String {
    if let document = host.document, !document.documentName.isEmpty { return document.documentName }
    if let heading = host.toolbarHeading { return heading }
    guard let title = host.window?.title, !title.isEmpty else { return applicationTitle(host.name) }
    return title
  }
  #if os(iOS)
    @ViewBuilder func page(_ path: [String]?, tabs: PhoneTabs? = nil, sidebar: Bool = false)
      -> some View
    {
      let root =
        (path ?? []).isEmpty && host.phone
        // A title that only turns large later often stays collapsed.
        && (host.window == nil
          || host.nodes.matching("source-list").contains { host.visible($0) })
      let hideTabs = tabs?.split["can-go-back"] == "false" || host.document != nil
      let heading = hideTabs ? nil : (sidebar ? tabs?.split["sidebar-title"] : tabs?.title)
      let page = content()
        .modifier(PageBackground(root: host.window, enabled: !inColumn || !host.phone))
        .environment(\.shownPanes, path)
        .environment(\.phoneTabPane, tabs.map { ($0.split.id, sidebar) })
        .overlay(alignment: .topTrailing) { if inColumn { NoticeBanner(host: host) } }
        .navigationTitle(
          heading?.isEmpty == false && (path?.last == nil || path?.last == tabs?.split.id)
            ? (heading ?? title) : title
        ).navigationBarTitleDisplayMode(root && (tabs == nil || sidebar) ? .large : .inline)
        .toolbar { WindowBar(host: host, library: library, inTabs: tabs != nil && !hideTabs) }
        .toolbar(hideTabs ? .hidden : .automatic, for: .tabBar)
        .toolbar(host.fullScreen ? .hidden : .automatic, for: .navigationBar, .bottomBar)
        .statusBarHidden(host.fullScreen)
        .overlay(alignment: .topLeading) {
          if host.fullScreen {
            Button("Exit Full Screen", systemImage: "arrow.down.right.and.arrow.up.left") {
              host.fullScreen = false
            }.labelStyle(.iconOnly).buttonStyle(.borderedProminent).padding()
          }
        }
      if let field = host.search {
        page.searchable(
          text: Binding(
            get: { query },
            set: {
              guard query != $0, host.search?.id == field.id else { return }
              query = $0
              host.control(field, 2, $0)
            }), prompt: field["placeholder"]
        )
        .onChange(of: field.id, initial: true) { _, _ in query = field.initialText }
        .onChange(of: field["value"]) { _, v in query = v }
        .onSubmit(of: .search) { host.control(field, 4, query) }
      } else {
        page
      }
    }
  #endif
  var body: some View {
    #if os(macOS)
      content().navigationTitle(title).toolbar { WindowBar(host: host, library: library) }
    #else
      let compact = sizeClass == .compact
      let path = compact ? host.window.map(host.stack) ?? [] : []
      let history = Binding(
        get: { path },
        set: { next in
          if next.count < path.count, let id = path.last, let node = host.nodes[id] {
            host.control(node, 5)
          }
        })
      if inColumn {
        page(nil)
      } else {
        Group {
          if compact, let tabs = host.phoneTabs {
            PhoneTabBar(host: host, tabs: tabs, path: path) { path, side in
              page(path, tabs: tabs, sidebar: side)
            }
          } else if !compact, let split = host.toolbarSplit {
            content().environment(\.toolbarSplitID, split.id)
          } else {
            NavigationStack(path: history) {
              page(compact ? [] : nil)
                .navigationDestination(for: String.self) { id in
                  if let index = path.firstIndex(of: id) { page(Array(path.prefix(index + 1))) }
                }
            }
          }
        }
        .sheet(isPresented: $host.overflow) {
          if host.titleBar != nil {
            List(
              WindowBar(
                host: host, library: library,
                inTabs: compact && host.phoneTabs != nil
                  && host.phoneTabs?.split["can-go-back"] != "false" && host.document == nil
              ).overflowItems
            ) { item in Tool(n: item) }
            .presentationDetents([.medium, .large])
          }
        }
      }
    #endif
  }
}

#if os(iOS)
  extension EnvironmentValues {
    @Entry var toolbarSplitID: String? = nil
  }

  extension Host {
    // NavigationSplitView supplies its own navigation bars. Project the
    // window's actions into the detail bar, keeping the system sidebar toggle.
    var toolbarSplit: Node? {
      guard let window else { return nil }
      let paths = nodes.paths(to: "navigation-view")
      func find(_ root: Node) -> Node? {
        if root.kind == "navigation-view" {
          guard root["side"] != "right", wideSplits[root.id] ?? true,
            let nav = root.record["navigation"] as? Object,
            let wide = nav["wide"] as? [String: Bool]
          else { return nil }
          if wide["sidebar"] == true && wide["content"] == true { return root }
          // A single, non-navigable pane can contain the active split.
          // Never skip a route whose parent still owns the Back gesture.
          guard wide["back"] != true, let side = nav["sidebar"] as? String else { return nil }
          for id in root.children where wide[id == side ? "sidebar" : "content"] == true {
            if let child = nodes[id], visible(child), let owner = find(child) { return owner }
          }
          return nil
        }
        for id in root.children where paths.contains(id) {
          guard let child = nodes[id], !child.children.isEmpty, visible(child),
            !child.absolute,
            ["view", "tab-view", "tab", "slot", "navigation-view"].contains(child.kind)
          else { continue }
          if root.kind == "tab-view", child.kind == "tab", activeTab(root)?.id != id { continue }
          if let result = find(child) { return result }
        }
        return nil
      }
      return find(window)
    }
  }
#endif

struct ColumnChrome: ViewModifier {
  let id: String
  #if os(iOS)
    @Environment(\.toolbarSplitID) private var split
  #endif
  func body(content: Content) -> some View {
    #if os(iOS)
      if split == id {
        WindowChrome(inColumn: true) { content }
      } else {
        content
      }
    #else
      content
    #endif
  }
}
