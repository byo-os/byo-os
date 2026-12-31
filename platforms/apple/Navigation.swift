import SwiftUI

#if os(iOS)
  /// What is behind a whole page, also below its bars
  struct PageBackground: ViewModifier {
    @EnvironmentObject var host: Host
    let root: Node?
    var enabled = true
    func body(content: Content) -> some View {
      let isGrouped = enabled && root.map(host.isGrouped) == true
      content.background {
        if enabled { (isGrouped ? Color.canvas : Color.surface).ignoresSafeArea() }
      }
    }
  }

  /// Whether a list is scrolled to its top. Before iOS 18, nothing says so, and
  /// it counts as being there only until it is first scrolled to a row.
  struct TopTracker: ViewModifier {
    @Binding var isAtTop: Bool
    func body(content: Content) -> some View {
      if #available(iOS 18, *) {
        content.onScrollGeometryChange(
          for: Bool.self, of: { $0.contentOffset.y + $0.contentInsets.top < 1 },
          action: { isAtTop = $1 })
      } else {
        content.onDisappear { isAtTop = true }
      }
    }
  }
#endif

extension Host {
  /// The view that a sidebar consists of. The system draws what is behind it.
  func fillsSidebar(_ node: Node) -> Bool {
    guard node.kind == "view", node.classes.contains("h-full"),
      let slot = node.parent.flatMap({ nodes[$0] }), slot.children.count == 1,
      let split = slot.parent.flatMap({ nodes[$0] }), split.kind == "navigation-view",
      let nav = split.record["navigation"] as? Object
    else { return false }
    return nav["sidebar"] as? String == slot.id
  }

  /// Whether a page shows its content in groups, as Settings does. Such pages
  /// have another background than those with plain text and lists.
  func isGrouped(_ root: Node) -> Bool {
    func search(_ node: Node) -> Bool {
      if !visible(node) || node.absolute { return false }
      switch node.kind {
      // On an iPad, lists look like sidebars instead.
      case "source-list": return phone
      case "form-group": return !node.has("plain")
      case "list-view": return phone && sidebarList(node)
      default: break
      }
      if let nav = node.record["navigation"] as? Object, let side = nav["sidebar"] as? String,
        let panes = activePanes(node)
      {
        // Next to the content, a sidebar has a background of its own.
        let isBeside = panes["sidebar"] == true && panes["content"] == true
        return children(node).contains {
          $0.id == side
            ? !isBeside && panes["sidebar"] == true && search($0)
            : panes["content"] == true && search($0)
        }
      }
      if node.kind == "tab-view", let tab = activeTab(node) { return search(tab) }
      return children(node).contains(where: search)
    }
    return search(root)
  }

  // Each split can have a different available width, including two splits
  // inside one window. Use the rendered branch for command and search routing.
  func activePanes(_ node: Node) -> [String: Bool]? {
    let wide = wideSplits[node.id] ?? !phone
    guard let nav = node.record["navigation"] as? Object,
      var panes = nav[wide ? "wide" : "compact"] as? [String: Bool]
    else { return nil }
    if panes["content"] == true && collapsed.contains(node.id) { panes["sidebar"] = false }
    return panes
  }

  // A fixed two-pane app can filter its content without changing panes.
  // In a collapsed split, reveal that content after a sidebar selection.
  func revealDetail(from source: Node) {
    var child = source
    while let id = child.parent, let parent = nodes[id] {
      if parent.kind == "navigation-view" {
        if parent["panes"] == "both", parent["side"] != "right",
          let nav = parent.record["navigation"] as? Object, nav["sidebar"] as? String == child.id,
          !(wideSplits[id] ?? !phone)
        {
          compactDetails.insert(id)
        }
        return
      }
      child = parent
    }
  }

  func toggle(_ id: String) {
    if !collapsed.insert(id).inserted { collapsed.remove(id) }
  }
}

/// A split view owns the divider, sidebar and compact-column preference.
/// Explicit single-pane routes use a native stack, including interactive Back.
struct Split: View {
  @EnvironmentObject var host: Host
  @Environment(\.horizontalSizeClass) var sizeClass
  @Environment(\.shownPanes) var shownPanes
  #if os(iOS)
    @Environment(\.phoneTabPane) private var phoneTabPane
    @Environment(\.toolbarSplitID) private var columnOwner
  #else
    private var phoneTabPane: (id: String, sidebar: Bool)? { nil }
    private var columnOwner: String? { nil }
  #endif
  let n: Node
  var nav: Object { n.record["navigation"] as? Object ?? [:] }
  var side: String { nav["sidebar"] as? String ?? "" }
  var reverse: Bool { nav["reverse"] as? Bool ?? false }
  var visibility: Binding<NavigationSplitViewVisibility> {
    Binding(
      get: { host.collapsed.contains(n.id) ? .detailOnly : .all },
      set: { value in
        if value == .detailOnly { host.collapsed.insert(n.id) } else { host.collapsed.remove(n.id) }
      })
  }
  var preferredColumn: Binding<NavigationSplitViewColumn> {
    Binding(
      get: { host.compactDetails.contains(n.id) ? .detail : .sidebar },
      set: { column in
        if column == .detail {
          host.compactDetails.insert(n.id)
        } else {
          host.compactDetails.remove(n.id)
        }
      })
  }
  // A sidebar followed by a second sidebar/detail pair is one native
  // three-column split. Two nested NSSplitViews negotiate their safe
  // areas independently and can repeatedly invalidate each other's size.
  private var detailColumns: (Node, Node)? {
    let children = host.children(n).filter { $0.id != side }
    guard children.count == 1, let inner = children.first,
      inner.kind == "navigation-view", inner["side"] != "right", inner["panes"] == "both",
      let data = inner.record["navigation"] as? Object,
      let id = data["sidebar"] as? String, let middle = host.nodes[id]
    else { return nil }
    return (inner, middle)
  }

  private func columns(_ inner: Node) -> Binding<NavigationSplitViewVisibility> {
    Binding(
      get: {
        if host.collapsed.contains(inner.id) { return .detailOnly }
        return host.collapsed.contains(n.id) ? .doubleColumn : .all
      },
      set: { value in
        if value == .detailOnly {
          host.collapsed.insert(inner.id)
        } else {
          host.collapsed.remove(inner.id)
        }
        if value == .doubleColumn {
          host.collapsed.insert(n.id)
        } else if value == .all {
          host.collapsed.remove(n.id)
        }
      })
  }

  @ViewBuilder func pane(sidebar: Bool) -> some View {
    if sidebar {
      if let slot = host.nodes[side] {
        VStack(spacing: 0) { ForEach(host.children(slot)) { child in Widget(n: child) } }
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .modifier(PaneClearance())
          #if os(iOS)
            .modifier(PageBackground(root: slot, enabled: host.phone))
          #endif
      }
    } else {
      VStack(spacing: 0) {
        ForEach(host.children(n).filter { $0.id != side }) { child in Widget(n: child) }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
        .modifier(PaneClearance())
        .modifier(ColumnChrome(id: n.id))
    }
  }
  var body: some View {
    let threshold = nav["split"] as? CGFloat ?? 640
    let compact = sizeClass == .compact
    GeometryReader { geo in
      let wide = geo.size.width >= threshold && !compact
      let panes = nav[wide ? "wide" : "compact"] as? [String: Bool] ?? [:]
      let sidebar = panes["sidebar"] == true
      let content = panes["content"] == true
      let canBack = panes["back"] == true
      let width = max(1, min(n.number("sidebar-width", 240), geo.size.width * 0.56))
      if let tab = phoneTabPane, tab.id == n.id {
        pane(sidebar: tab.sidebar)
      } else if sidebar && content {
        if n["side"] == "right" {
          pane(sidebar: false).inspector(
            isPresented: Binding(
              get: { !host.collapsed.contains(n.id) },
              set: { shown in
                if !shown { host.collapsed.insert(n.id) }
              })
          ) {
            pane(sidebar: true).inspectorColumnWidth(ideal: width)
          }
        } else {
          if wide, let (inner, middle) = detailColumns {
            NavigationSplitView(columnVisibility: columns(inner)) {
              pane(sidebar: true).navigationSplitViewColumnWidth(min: min(160, width), ideal: width)
            } content: {
              VStack(spacing: 0) {
                ForEach(host.children(middle)) { Widget(n: $0) }
              }.frame(maxWidth: .infinity, maxHeight: .infinity)
                .modifier(PaneClearance())
                .navigationSplitViewColumnWidth(ideal: inner.number("sidebar-width", 240))
            } detail: {
              VStack(spacing: 0) {
                ForEach(host.children(inner).filter { $0.id != middle.id }) { Widget(n: $0) }
              }.frame(maxWidth: .infinity, maxHeight: .infinity)
                .modifier(PaneClearance())
                .modifier(ColumnChrome(id: n.id))
            }
            .navigationSplitViewStyle(.balanced)
            .onAppear {
              if host.wideSplits[inner.id] != true { host.wideSplits[inner.id] = true }
            }
          } else if let slot = host.nodes[side], let inner = host.children(slot).first,
            inner.kind == "navigation-view", host.children(slot).count == 1,
            let data = inner.record["navigation"] as? Object,
            let column = data["sidebar"] as? String, let first = host.nodes[column],
            inner["panes"] == "both"
          {
            NavigationSplitView(columnVisibility: visibility) {
              VStack(spacing: 0) { ForEach(host.children(first)) { Widget(n: $0) } }
                .modifier(PaneClearance())
                .navigationSplitViewColumnWidth(ideal: inner.number("sidebar-width", 200))
            } content: {
              VStack(spacing: 0) {
                ForEach(host.children(inner).filter { $0.id != column }) { Widget(n: $0) }
              }.modifier(PaneClearance())
            } detail: {
              pane(sidebar: false)
            }
          } else {
            NavigationSplitView(
              columnVisibility: visibility, preferredCompactColumn: preferredColumn
            ) {
              pane(sidebar: true).navigationSplitViewColumnWidth(
                min: min(160, width), ideal: width)
            } detail: {
              pane(sidebar: false)
            }.navigationSplitViewStyle(.balanced)
          }
        }
      } else {
        if columnOwner != nil && !canBack {
          pane(sidebar: sidebar)
        } else if let shownPanes {
          pane(sidebar: canBack && !shownPanes.contains(n.id) ? !reverse : sidebar)
        } else {
          let history = Binding<[String]>(
            get: { canBack ? [n.id] : [] },
            set: { path in
              if path.isEmpty && canBack { host.control(n, 5) }
            })
          NavigationStack(path: history) {
            pane(sidebar: canBack ? !reverse : sidebar)
              .navigationDestination(for: String.self) { _ in
                pane(sidebar: sidebar)
              }
          }
        }
      }
    }
    .onGeometryChange(
      for: Bool.self, of: { $0.size.width >= threshold && !compact },
      action: { wide in
        if host.wideSplits[n.id] != wide { host.wideSplits[n.id] = wide }
      })
  }
}

extension EnvironmentValues {
  @Entry var shownPanes: [String]? = nil
}

// The same destination can arrive again after a resize. A prior native
// callback must not consume a newer request for the same coordinates.
struct ScrollTarget: Equatable {
  let point: CGPoint
  private let token = UUID()
  init(_ point: CGPoint) { self.point = point }
}

private struct ScrollRequest: Equatable {
  let target: ScrollTarget?
  let viewport, extent: CGSize
}

@available(iOS 18, macOS 15, *)
private struct NativePosition: ViewModifier {
  @EnvironmentObject var host: Host
  let id: String
  let request: ScrollRequest
  @State private var position = ScrollPosition()
  func body(content: Content) -> some View {
    content.scrollPosition($position)
      .task(id: request) {
        guard let target = request.target, request.viewport.width > 0, request.viewport.height > 0,
          request.extent != .zero
        else { return }
        // A controller can patch content size and request a scroll in one
        // frame. Wait for the new geometry before bounding the destination.
        let point = target.point
        let maxX = max(0, request.extent.width - request.viewport.width)
        let maxY = max(0, request.extent.height - request.viewport.height)
        if point.x > maxX || point.y > maxY {
          try? await Task.sleep(for: .milliseconds(16))
        } else {
          await Task.yield()
        }
        guard !Task.isCancelled, host.pendingScroll[id] == target else { return }
        position.scrollTo(point: CGPoint(x: min(point.x, maxX), y: min(point.y, maxY)))
        host.pendingScroll[id] = nil
      }
  }
}

extension Node {
  var overflowAxis: Axis.Set {
    var axes: Axis.Set = []
    if classes.contains("overflow-scroll") || classes.contains("overflow-x-scroll") {
      axes.insert(.horizontal)
    }
    if classes.contains("overflow-scroll") || classes.contains("overflow-y-scroll") {
      axes.insert(.vertical)
    }
    return axes
  }
}

extension Host {
  // A form can have intermediate stacks for spacing. Preserve custom
  // headers, interactive containers and horizontal layouts as whole views.
  func formSections(_ root: Node) -> [Node] {
    var sections: [Node] = []
    func append(_ child: Node) {
      // A column of form groups can reserve a maximum width and declare a
      // query container. Each form row measures its own available width.
      if child.kind == "view", !child.has("events"), !child.absolute,
        child.classes.allSatisfy({ token in
          ["@container", "w-full", "flex-1", "flex", "flex-col", "shrink-0"].contains(token)
            || token.hasPrefix("max-w-") || token.hasPrefix("gap-")
        })
      {
        let groups = children(child)
        if !groups.isEmpty && groups.allSatisfy({ $0.kind == "form-group" && !$0.has("plain") }) {
          sections.append(contentsOf: groups)
          return
        }
      }
      guard child.kind == "view", !child.row, child.overflowAxis.isEmpty,
        !child.has("events"), !child.absolute,
        child.classes.allSatisfy({
          ["w-full", "flex", "flex-col", "shrink-0", "gap-stack"].contains($0)
        })
      else {
        sections.append(child)
        return
      }
      for item in children(child) { append(item) }
    }
    let content = children(root)
    if root.kind == "scroll-view", content.count == 1, content[0].kind == "view" {
      for row in children(content[0]) { append(row) }
    } else {
      for row in content { append(row) }
    }
    return sections
  }
}

struct Scroller: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State var viewport = CGSize.zero
  @State var extent = CGSize.zero
  func report() {
    #if targetEnvironment(simulator)
      if requestedCheck != nil {
        host.testScroll[n.id] = CGSize(
          width: extent.width - viewport.width, height: extent.height - viewport.height)
      }
    #endif
    host.control(
      n, 18, json([viewport.width, viewport.height, extent.width, extent.height].map { Int($0) }))
  }
  var body: some View {
    let direction = n.has("direction") ? n["direction"] : n["axis"]
    let axis: Axis.Set =
      !n.overflowAxis.isEmpty
      ? n.overflowAxis
      : direction == "horizontal"
        ? .horizontal : direction == "both" ? [.horizontal, .vertical] : .vertical
    let rows = axis == .vertical ? host.formSections(n) : []
    if rows.contains(where: { $0.kind == "form-group" && !$0.has("plain") }) {
      Form {
        ForEach(rows) { row in
          if row.kind == "form-group" && !row.has("plain") {
            Section {
              FormRows(group: row)
            } header: {
              if !row.title.isEmpty { Text(row.title) }
            } footer: {
              GroupFooter(group: row)
            }
          } else {
            Widget(n: row)
          }
        }
      }.formStyle(.grouped)
    } else {
      let scroll = ScrollView(axis) {
        Box(node: n)
          #if os(iOS)
            .background {
              let children = host.children(n)
              if children.count == 1, children[0]["touch-action"] == "none",
                children[0].inputEvents.contains("pointerdown")
              {
                DrawingScrollPolicy().allowsHitTesting(false)
              }
            }
          #endif
          .background {
            if #available(iOS 18, macOS 15, *) {
              EmptyView()
            } else if let target = host.pendingScroll[n.id], viewport != .zero, extent != .zero {
              LegacyPosition(host: host, id: n.id, target: target).allowsHitTesting(false)
            }
          }
          .onGeometryChange(
            for: CGRect.self, of: { $0.frame(in: .named(n.id)) },
            action: { rect in
              if extent != rect.size {
                extent = rect.size
                report()
              }
              host.scrollOffsets[n.id] = CGPoint(x: -rect.minX, y: -rect.minY)
              host.control(n, 17, json([Int(-rect.minX), Int(-rect.minY)]))
            })
      }.coordinateSpace(name: n.id)
        .onGeometryChange(
          for: CGSize.self, of: { $0.size },
          action: { size in
            viewport = size
            report()
          })
      let request = ScrollRequest(
        target: host.pendingScroll[n.id], viewport: viewport, extent: extent)
      if #available(iOS 18, macOS 15, *) {
        scroll.modifier(NativePosition(id: n.id, request: request))
      } else {
        scroll
      }
    }
  }
}

// Earlier SwiftUI SDKs have no point-based scroll binding. Attach a
// transparent view inside the content to reach its native scrolling parent.
#if os(macOS)
  private struct LegacyPosition: NSViewRepresentable {
    let host: Host
    let id: String
    let target: ScrollTarget
    func makeNSView(context: Context) -> NSView { NSView() }
    func updateNSView(_ view: NSView, context: Context) {
      DispatchQueue.main.async { [weak view] in
        guard host.pendingScroll[id] == target, let scroll = view?.enclosingScrollView else {
          return
        }
        scroll.documentView?.scroll(target.point)
        host.pendingScroll[id] = nil
      }
    }
  }
#else
  private struct LegacyPosition: UIViewRepresentable {
    let host: Host
    let id: String
    let target: ScrollTarget
    func makeUIView(context: Context) -> UIView { UIView() }
    func updateUIView(_ view: UIView, context: Context) {
      DispatchQueue.main.async { [weak view] in
        guard host.pendingScroll[id] == target else { return }
        var parent = view?.superview
        while let current = parent, !(current is UIScrollView) { parent = current.superview }
        guard let scroll = parent as? UIScrollView else { return }
        let point = target.point
        let inset = scroll.adjustedContentInset
        let x = min(
          point.x - inset.left, scroll.contentSize.width - scroll.bounds.width + inset.right)
        let y = min(
          point.y - inset.top, scroll.contentSize.height - scroll.bounds.height + inset.bottom)
        scroll.setContentOffset(
          CGPoint(x: max(-inset.left, x), y: max(-inset.top, y)), animated: false)
        host.pendingScroll[id] = nil
      }
    }
  }
#endif

// Each request has its own identity. A second reveal of the same row
// is meaningful after a manual scroll.
struct ListJump: Equatable {
  let index: Int
  let top: Bool
  let token = UUID()
  init(index: Int, top: Bool = false) {
    self.index = index
    self.top = top
  }
}

extension Host {
  func applyListMessage(_ id: String, kind: String?, value: String) {
    let index: Int?
    switch kind {
    case "select":
      selections[id] = value
      let count = nodes[id].map { Int($0["count"]) ?? $0.children.count } ?? 0
      index = ListSelection.indices(value, count: min(1_000_000, count)).last
    case "reveal": index = Int(value)
    default: return
    }
    guard let index, index >= 0 else {
      reveal[id] = nil
      return
    }
    reveal[id] = ListJump(index: index)
  }
}

extension Host {
  // A navigation column can host a fully custom list item. Keep the
  // controller's item subtree but let the column own selection and insets.
  func sidebarList(_ node: Node) -> Bool {
    guard node.kind == "list-view", node["columns"].isEmpty else { return false }
    if node.classes.contains("px-sidebar") { return true }
    var child = node
    var visited = Set<String>()
    while let id = child.parent, visited.insert(id).inserted, let parent = nodes[id] {
      if parent.kind == "navigation-view" {
        return parent["side"] != "right"
          && (parent.record["navigation"] as? Object)?["sidebar"] as? String == child.id
      }
      if ["list-item", "form-group", "scroll-view"].contains(parent.kind) { return false }
      child = parent
    }
    return false
  }
}

private struct ColumnListStyle: ViewModifier {
  let sidebar: Bool
  let phone: Bool
  func body(content: Content) -> some View {
    if sidebar {
      #if os(iOS)
        if phone {
          // An empty list would be white on the background of the page.
          content.listStyle(.insetGrouped).scrollContentBackground(.hidden)
        } else {
          content.listStyle(.sidebar)
        }
      #else
        content.listStyle(.sidebar)
      #endif
    } else {
      content.listStyle(.plain)
    }
  }
}

struct CollectionView: View {
  @EnvironmentObject var host: Host
  let n: Node
  @Environment(\.defaultMinListRowHeight) private var minimumRowHeight
  @FocusState private var gridFocused: Bool
  #if os(iOS)
    @State private var sectionViewport = SectionViewport()
  #endif
  @State private var cursor = GridCursor()
  @State private var dragRange: GridRange?
  @State var visible = Set<Int>()
  #if os(iOS)
    @State private var isAtTop = true
  #endif
  var rowHeight: CGFloat {
    max(1, n.number("item-height", n.kind == "grid-view" ? 112 : (host.phone ? 44 : 32)))
  }
  var tileWidth: CGFloat { max(1, n.number("item-width", 112)) }
  func gridTap(_ index: Int) {
    guard !n.has("disabled"), index < count else { return }
    gridFocused = true
    var held: EventModifiers = []
    #if os(macOS)
      let flags = NSEvent.modifierFlags
      if flags.contains(.command) { held.insert(.command) }
      if flags.contains(.shift) { held.insert(.shift) }
    #endif
    cursor.sync(ListSelection.indices(selectionValue, count: count), count: count)
    var blocked = IndexSet()
    if held.contains(.shift) {
      blocked = IndexSet(
        LetterIndex(n["sections"], count: count, headings: n.has("headings")).headings)
      for item in host.children(n)
      where item.has("disabled") || item.has("editing") || item.has("heading") {
        if let i = Int(item["index"]), (0..<count).contains(i) { blocked.insert(i) }
      }
    }
    cursor.select(index, modifiers: held, host: host, node: n, count: count, blocked: blocked)
    if host.phone && n["tap"] == "open" {
      host.event(n, "open", ["index": String(index)])
    }
  }
  @State private var viewport: CGSize = .zero
  @State var requested: ClosedRange<Int>?
  var selectionValue: String { host.selections[n.id] ?? n["selected"] }
  var count: Int { min(1_000_000, max(0, Int(n["count"]) ?? n.children.count)) }
  func request() {
    guard count > 0, n.kind != "source-list" else { return }
    // A restored selection can precede the first cell's appearance. Seed
    // the first page so the native list can measure its rows in that case.
    let low = visible.min() ?? 0
    let high = visible.max() ?? low
    guard low < count else { return }
    if let requested, requested.contains(low), requested.contains(high) { return }
    let range = max(0, low - 20)...min(count - 1, high + 30)
    requested = range
    host.event(n, "range", ["first": String(range.lowerBound), "last": String(range.upperBound)])
  }
  func cell(_ index: Int, _ item: Node?, selected: Bool, heading: Bool) -> some View {
    return HStack(spacing: 6) {
      if let item {
        if item.has("label") {
          if let icon = item.symbol { Image(systemName: icon).foregroundStyle(Color.accentColor) }
          Text(item.title).lineLimit(1)
          Spacer()
          if item.has("count") { Text(item["count"]).foregroundStyle(.secondary) }
        } else {
          Widget(n: item)
        }
      } else {
        Color.clear
      }
    }
    .padding(.horizontal, n.kind == "grid-view" ? 0 : 6)
    .frame(maxWidth: .infinity, alignment: n.kind == "grid-view" ? .center : .leading)
    .frame(height: rowHeight)
    .background(
      n.kind == "grid-view" && selected && item?.has("editing") != true
        ? Color.accentColor.opacity(0.2) : .clear,
      in: RoundedRectangle(cornerRadius: 6)
    )
    .overlay(alignment: .topTrailing) {
      if selected && n["selection"] == "multiple" && item?.has("editing") != true {
        Image(systemName: "checkmark.circle.fill").font(.title3)
          .symbolRenderingMode(.palette).foregroundStyle(.white, Color.accentColor)
          .padding(5).allowsHitTesting(false).accessibilityHidden(true)
      }
    }
    .contentShape(Rectangle())
    .modifier(ListActions(list: n, item: item, index: index))
    .modifier(RowActivation(list: n, item: heading ? nil : item, index: index) { gridTap(index) })
    .accessibilityAddTraits(selected ? .isSelected : [])
    .selectionDisabled(
      heading || n["selection"] == "none" || item?.has("heading") == true
        || item?.has("disabled") == true
        || item?.has("editing") == true
    )
    #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
      .background {
        if RowProbe.indexTest {
          RowProbe(host: host, key: n.id + "/" + String(index)).allowsHitTesting(false)
        }
      }
    #endif
    .tag(index)
    .id(index)
    // AppKit can still be diffing its outline during these callbacks.
    // Do not trigger a second list update from the same delegate call.
    .onAppear { DispatchQueue.main.async { visible.insert(index) } }
    .onDisappear { DispatchQueue.main.async { visible.remove(index) } }
  }
  var body: some View {
    let appearance = ColumnListStyle(sidebar: host.sidebarList(n), phone: host.phone)
    let pairs = host.children(n).enumerated().map { offset, node in
      (Int(node["index"]) ?? offset, node)
    }
    let items = Dictionary(pairs, uniquingKeysWith: { _, last in last })
    let columns = n["columns"].split(separator: "\n").compactMap(ColumnSpec.init)
    let indexed = columns.isEmpty && (n.kind == "list-view" || n.kind == "grid-view")
    let letters = LetterIndex(
      indexed ? n["sections"] : "", count: count, headings: n.has("headings"))
    let grid = n.kind == "grid-view"
    let across = grid ? max(1, Int(viewport.width / tileWidth)) : 1
    let overflows =
      viewport.height > 0
      && CGFloat((count + across - 1) / across)
        * rowHeight > viewport.height
    #if os(iOS)
      let wanted = n["letters"] != "never"
      let native = if #available(iOS 26, *) { !grid } else { false }
    #else
      let wanted = n["letters"] == "always"
      let native = false
    #endif
    let showIndex = wanted && overflows && letters.parts.count > 1
    let rail = showIndex && !native
    let gridSelection =
      grid ? ListSelection.indices(selectionValue, count: count) : IndexSet()
    let rows = ForEach(0..<count, id: \.self) { i in
      cell(i, items[i], selected: gridSelection.contains(i), heading: letters.headings.contains(i))
    }
    let selection = Binding<Int?>(
      get: { Int(selectionValue) },
      set: { value in
        guard n["selection"] != "none" else { return }
        if let value,
          letters.headings.contains(value) || items[value]?.has("heading") == true
            || items[value]?.has("disabled") == true
        {
          return
        }
        ListSelection.binding(host, n, count).wrappedValue = Set([value].compactMap { $0 })
      })
    // Source lists receive their rows asynchronously after !range. Other
    // collections already contain placeholders for unloaded cells.
    let ready = host.reveal[n.id].flatMap { jump -> ListJump? in
      guard jump.index < count, n.kind != "source-list" || items[jump.index] != nil else {
        return nil
      }
      return jump
    }
    ScrollViewReader { proxy in
      Group {
        if n.kind == "list-view" && !columns.isEmpty {
          ColumnList(host: host, node: n, columns: columns, count: count, items: items) {
            index, shown in
            // NSTableView may still be constructing its rows here. Let the
            // delegate return before publishing a new visible range.
            DispatchQueue.main.async {
              if shown {
                visible.insert(index)
                request()
              } else {
                visible.remove(index)
              }
            }
          }
        } else if n.kind == "grid-view" {
          let blocked = items.reduce(into: IndexSet(letters.headings)) { set, pair in
            if pair.key >= 0
              && (pair.value.has("disabled") || pair.value.has("editing")
                || pair.value.has("heading"))
            {
              set.insert(pair.key)
            }
          }
          let columns = max(1, Int((viewport.width - (rail ? 20 : 0)) / tileWidth))
          ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: tileWidth), spacing: 0)], spacing: 0) {
              rows
            }
            #if os(iOS)
              .background {
                if n["selection"] == "multiple", !n.has("disabled") {
                  GridPan(columns: columns, rowHeight: rowHeight, count: count) {
                    start, end, state in
                    if state == .began {
                      guard !blocked.contains(start) else { return }
                      cursor.sync(gridSelection, count: count)
                      dragRange = GridRange(start: start, original: gridSelection)
                    }
                    guard let range = dragRange else { return }
                    if state == .cancelled || state == .failed {
                      cursor.drag(
                        range, to: nil, blocked: blocked, host: host, node: n, count: count)
                    } else if let end, state != .ended {
                      cursor.drag(
                        range, to: end, blocked: blocked, host: host, node: n, count: count)
                    }
                    if state != .began && state != .changed { dragRange = nil }
                  }
                }
              }
            #endif
          }
          .focusable()
          .focused($gridFocused)
          .onAppear {
            if host.focused == n.id || n.has("autofocus") { gridFocused = true }
          }
          .onChange(of: host.focused) { _, id in if id == n.id { gridFocused = true } }
          .onChange(of: gridFocused) { _, active in
            if active { host.focused = n.id } else if host.focused == n.id { host.focused = nil }
            let event = active ? "focus" : "blur"
            if n.inputEvents.contains(event) { host.event(n, event) }
          }
          .onKeyPress(phases: [.down, .repeat]) { press in
            return cursor.key(
              press.key, modifiers: press.modifiers, host: host, node: n, count: count,
              columns: columns, rows: max(1, Int(viewport.height / rowHeight)),
              blocked: blocked) ? .handled : .ignored
          }
        } else if n.kind == "source-list" {
          SourceList(host: host, node: n, count: count, items: items)
        } else if native && wanted && letters.parts.count > 1 {
          #if os(iOS)
            if #available(iOS 26, *) {
              let groups = IndexedRows(letters: letters) { i in
                cell(i, items[i], selected: false, heading: letters.headings.contains(i))
                  .background { SectionMarker(viewport: sectionViewport) }
                  .listRowInsets(EdgeInsets())
              }
              if n["selection"] == "multiple" {
                List(selection: ListSelection.binding(host, n, count)) { groups }
                  .modifier(appearance).listSectionSpacing(0)
                  .listSectionIndexVisibility(showIndex ? .visible : .hidden)
              } else {
                List(selection: selection) { groups }
                  .modifier(appearance).listSectionSpacing(0)
                  .listSectionIndexVisibility(showIndex ? .visible : .hidden)
              }
            }
          #endif
        } else if n["selection"] == "multiple" {
          List(selection: ListSelection.binding(host, n, count)) {
            rows.listRowInsets(EdgeInsets())
          }.modifier(appearance)
        } else {
          let list = List(selection: selection) {
            rows.listRowInsets(EdgeInsets())
          }
          list.modifier(appearance)
        }
      }
      // Supply the native list's estimated minimum before virtual rows load.
      .environment(
        \.defaultMinListRowHeight,
        indexed && !grid ? max(1, n.number("item-height", host.phone ? 44 : 32)) : minimumRowHeight
      )
      .onChange(of: visible) { _, indices in
        if !indices.isEmpty { request() }
      }
      .padding(.trailing, rail ? 20 : 0)
      .overlay(alignment: .trailing) {
        if rail {
          LetterRail(letters: letters) { index in
            if count > 0 { proxy.scrollTo(min(count - 1, index), anchor: .top) }
          }
        }
      }
      #if os(iOS)
        .modifier(TopTracker(isAtTop: $isAtTop))
      #endif
      .onGeometryChange(
        for: CGSize.self, of: { !grid && letters.parts.isEmpty ? .zero : $0.size },
        action: { viewport = $0 }
      )
      .onKeyPress(keys: [.upArrow, .downArrow], phases: [.down, .repeat]) { press in
        guard press.modifiers.intersection([.option, .command, .control, .shift]) == .option,
          !letters.parts.isEmpty
        else { return .ignored }
        let current = ListSelection.decode(selectionValue, count: count).min() ?? visible.min() ?? 0
        return letters.navigate(host, list: n, from: current, down: press.key == .downArrow)
          ? .handled : .ignored
      }
      .task(id: ready) {
        guard let ready else { return }
        // Let the native list commit inserts before it looks up the row.
        await Task.yield()
        guard !Task.isCancelled, host.reveal[n.id] == ready else { return }
        let anchor: UnitPoint? =
          ready.top || ready.index == 0
          ? .top : (ready.index == count - 1 ? .bottom : nil)
        #if os(macOS)
          // A recreated sidebar can lose height when the toolbar settles.
          // Keep its restored selection away from the changing bottom edge.
          let restored = n.kind == "source-list" && Int(selectionValue) == ready.index
          proxy.scrollTo(ready.index, anchor: restored && anchor == nil ? .center : anchor)
        #else
          // Scrolling to the top from there would only hide the large title.
          var handled = ready.index == 0 && !ready.top && isAtTop
          if !handled && native && wanted && letters.parts.count > 1 {
            handled = await sectionViewport.reveal(ready, count: count)
          }
          guard !Task.isCancelled, host.reveal[n.id] == ready else { return }
          if !handled { proxy.scrollTo(ready.index, anchor: anchor) }
          if #unavailable(iOS 18) { isAtTop = false }
        #endif
        host.reveal[n.id] = nil
      }
    }.onChange(of: count, initial: true) { _, _ in
      requested = nil
      request()
    }
  }
}

// A split view can extend beneath a unified toolbar even when its enclosing
// layout clips at the content boundary. Measure the pane before padding it.
private struct PaneClearance: ViewModifier {
  #if os(macOS)
    @State private var overlap: CGFloat = 0
  #endif
  func body(content: Content) -> some View {
    #if os(macOS)
      content.padding(.top, overlap)
        .background { PaneBounds(overlap: $overlap).allowsHitTesting(false) }
    #else
      content
    #endif
  }
}

#if os(macOS)
  private struct PaneBounds: NSViewRepresentable {
    @Binding var overlap: CGFloat
    final class Probe: NSView {
      var report: ((CGFloat) -> Void)?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        needsLayout = true
      }
      override func layout() {
        super.layout()
        guard let window, !bounds.isEmpty else { return }
        let top = convert(bounds, to: nil).maxY
        let amount = max(0, top - window.contentLayoutRect.maxY)
        DispatchQueue.main.async { [weak self] in self?.report?(amount) }
      }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {
      view.report = { value in if overlap != value { overlap = value } }
      view.needsLayout = true
    }
  }
#endif
