// The toolbars at the top of a window, which are one of AppKit. Each pane can have its own: they are next to each other in it, with
// the line between the panes between them. All others stay where our layout has them.

import AppKit

@MainActor final class WindowBar: NSObject, NSToolbarDelegate {
  private let id: NodeID
  private let stage: Stage
  private weak var window: NSWindow?
  private weak var session: Session?
  private var toolbar: NSToolbar?
  /// Those that are in it now
  private var taken: [Item] = []
  private var pieces: [NSToolbarItem.Identifier: BarPiece] = [:]
  private var wanted: [NSToolbarItem.Identifier] = []
  /// That of the page, while there is only space for one
  private(set) var title: String?

  init(id: NodeID, stage: Stage, window: NSWindow, session: Session) {
    self.id = id
    self.stage = stage
    self.window = window
    self.session = session
  }

  var isShown: Bool { toolbar != nil }

  /// What begins at some place from where lines begin
  private struct Section {
    let x: CGFloat
    let item: Item
    let split: NSSplitView?
  }

  private func sections() -> [Section] {
    var found: [Section] = []
    let containers: [Item] = session.map { Array($0.containers.values) } ?? []
    let isTurned: Bool = NSApp.userInterfaceLayoutDirection == .rightToLeft
    let width: CGFloat = stage.bounds.width
    for item in containers {
      let place: CGRect = item.place
      let isInside: Bool = place.minX > -1 && place.maxX < width + 1
      guard isInside, abs(place.minY - item.reach) < 1, place.width > 0, item.root.id == id else { continue }
      if item.look.widget?.name == "toolbar" {
        found.append(Section(x: isTurned ? width - place.maxX : place.minX, item: item, split: nil))
      } else if let split = item.keeper as? SplitController, let edge = split.edge {
        found.append(Section(x: isTurned ? width - edge : edge, item: item, split: split.splitView))
      }
    }
    // The edge of a pane comes before what is in the next one.
    return found.sorted { (a: Section, b: Section) -> Bool in
      abs(a.x - b.x) < 0.5 ? a.split != nil && b.split == nil : a.x < b.x
    }
  }

  /// As in all apps of a Mac, a sidebar goes up to the top, below a toolbar that is above both panes. Our layout has it
  /// below that, and doesn't have to know.
  private func settleReach() {
    guard let all = session?.containers.values else { return }
    for item in all where item.root.id == id && item.keeper is SplitController {
      let place: CGRect = item.place
      let isBelow: Bool = taken.contains { (bar: Item) -> Bool in
        let above: CGRect = bar.place
        return abs(above.minY) < 1 && abs(above.maxY - place.minY) < 2
          && above.minX < place.minX + 1 && above.maxX > place.maxX - 1
      }
      let reach: CGFloat = isBelow && item.shownPage == "both" ? place.minY : 0
      if item.reach != reach { item.reach = reach }
    }
  }

  /// After each frame
  func update(isAllowed: Bool) {
    let all: [Section] = isAllowed ? sections() : []
    let bars: [Item] = all.filter { $0.split == nil }.map { $0.item }
    for old in taken where !bars.contains(where: { $0 === old }) {
      old.bar = .here
      for part in old.children { part.giveBack() }
    }
    taken.removeAll { (old: Item) in !bars.contains { $0 === old } }
    defer { settleReach() }
    guard !bars.isEmpty else {
      remove()
      return
    }
    for bar in bars {
      if bar.bar != .top { bar.bar = .top }
      makeRoom(in: bar)
    }
    taken = bars
    var next: [NSToolbarItem.Identifier] = []
    var kept: [NSToolbarItem.Identifier: BarPiece] = [:]
    func add(_ name: String, _ make: (NSToolbarItem.Identifier) -> BarPiece) {
      let id = NSToolbarItem.Identifier(name)
      let piece: BarPiece = pieces[id] ?? make(id)
      piece.update()
      kept[id] = piece
      next.append(id)
    }
    var hasCaptions = false
    var title: String?
    /// The edge of a sidebar that is below a toolbar above both panes
    var below: [Section] = all.filter { (section: Section) -> Bool in
      guard let split = section.item.keeper as? SplitController else { return false }
      return section.item.reach > 0 && !split.isRight
    }
    func addEdge(_ section: Section) {
      guard let split = section.split else { return }
      add("edge-\(section.item.id)") { EdgePiece($0, split: split) }
    }
    for section in all {
      let item: Item = section.item
      if section.split != nil {
        if item.reach == 0 { addEdge(section) }
        continue
      }
      // It is known soon what takes the space that is left. Until then, all stays as it is.
      guard let widget = item.look.widget, let parts = BarPart.all(in: item) else { return }
      if widget.has("back") { add("back-\(item.id)") { BackPiece($0, toolbar: item) } }
      if let own = widget.props["title"], !own.isEmpty { title = own }
      // If a sidebar has two panes itself, the first of those is the sidebar that one sees.
      let edge: Section? = below.isEmpty ? nil : below.removeFirst()
      // Only what shows and hides the sidebar belongs to that, and is at its end.
      let hasToggle: Bool = parts.first?.item.look.widget?.has("toggles") == true
      if let edge = edge {
        if hasToggle { next.append(.flexibleSpace) } else { addEdge(edge) }
      }
      for (index, part) in parts.enumerated() {
        if index == 1, hasToggle, let edge = edge { addEdge(edge) }
        if part.item.look.widget?.has("caption") == true { hasCaptions = true }
        switch part {
        case .button(let button):
          add("button-\(button.id)") { ButtonPiece($0, item: button, stage: stage) }
        case .group(let group):
          add("group-\(group.id)") { GroupPiece($0, item: group, stage: stage) }
        case .view(let view, _) where view.onlySelect != nil:
          guard let select = view.onlySelect else { continue }
          add("select-\(select.id)") { PopUpPiece($0, item: select, stage: stage) }
        case .view(let view, let isFlexible):
          add("view-\(view.id)") {
            ViewPiece($0, item: view, isFlexible: isFlexible, stage: stage)
          }
        case .space: next.append(.space)
        case .flexibleSpace: next.append(.flexibleSpace)
        }
      }
    }
    pieces = kept
    wanted = next
    self.title = title
    if toolbar == nil { make() }
    let mode: NSToolbar.DisplayMode = hasCaptions ? .iconAndLabel : .iconOnly
    if toolbar?.displayMode != mode { toolbar?.displayMode = mode }
    arrange()
  }

  /// AppKit has a menu of its own for what there is no space for. The daemon goes by the width of the row, so for that, there is
  /// always enough.
  private func makeRoom(in bar: Item) {
    guard let row = bar.children.first else { return }
    let place: CGRect = bar.place
    row.put(CGRect(x: place.minX, y: place.minY, width: WindowBar.plenty, height: place.height))
  }

  private static let plenty: CGFloat = 10_000

  /// What is at the top of the content is glass since macOS 26, and has no line below it.
  private func showLine() {
    guard #available(macOS 26, *), let window = window else { return }
    let wanted: NSTitlebarSeparatorStyle = toolbar == nil ? .automatic : .none
    if window.titlebarSeparatorStyle != wanted { window.titlebarSeparatorStyle = wanted }
  }

  private func make() {
    let new = NSToolbar(identifier: "window-\(id)")
    new.delegate = self
    new.allowsUserCustomization = false
    new.autosavesConfiguration = false
    if #available(macOS 15, *) { new.allowsDisplayModeCustomization = false }
    toolbar = new
    set(new)
  }

  private func remove() {
    pieces = [:]
    wanted = []
    title = nil
    guard toolbar != nil else { return }
    toolbar = nil
    set(nil)
  }

  /// The window stays as large as it is.
  private func set(_ toolbar: NSToolbar?) {
    guard let window = window else { return }
    let frame: NSRect = window.frame
    window.toolbarStyle = .unified
    window.toolbar = toolbar
    showLine()
    if window.frame != frame { window.setFrame(frame, display: true) }
  }

  /// Only what is different comes or goes.
  private func arrange() {
    guard let toolbar = toolbar else { return }
    for (index, id) in wanted.enumerated() {
      let now: [NSToolbarItem] = toolbar.items
      if index < now.count, now[index].itemIdentifier == id { continue }
      let later: Int? = now.indices.first { $0 > index && now[$0].itemIdentifier == id }
      if let later = later { toolbar.removeItem(at: later) }
      toolbar.insertItem(withItemIdentifier: id, at: min(index, toolbar.items.count))
    }
    for index in toolbar.items.indices.reversed() where index >= wanted.count {
      toolbar.removeItem(at: index)
    }
  }

  func tell() {
    for piece in pieces.values { piece.tell() }
  }

  func toolbar(
    _ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier,
    willBeInsertedIntoToolbar isInserted: Bool
  ) -> NSToolbarItem? {
    pieces[id]?.bar
  }

  func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { wanted }

  func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
    wanted
  }
}
