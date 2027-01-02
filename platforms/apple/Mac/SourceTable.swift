// A list in a sidebar as AppKit has it. It only draws and scrolls: the engine gets all pointers and keys, so choosing, dragging and
// menus are the same as in our own lists.

import AppKit
import SwiftUI

struct SourceList: NSViewRepresentable {
  let item: Item
  let widget: Widget
  let rows: [SourceRow]

  func makeCoordinator() -> SourceTable { SourceTable(item: item) }
  func makeNSView(context: Context) -> NSScrollView { context.coordinator.scroll }

  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.show(widget, rows)
  }

  func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context)
    -> CGSize?
  {
    proposal.replacingUnspecifiedDimensions()
  }
}

@MainActor final class SourceTable: NSObject, Keeper, NSTableViewDataSource, NSTableViewDelegate {
  let scroll = NSScrollView()
  private let table = NSTableView()
  private let item: Item
  private var widget = Widget(name: "source-list", props: [:])
  private var rows: [SourceRow] = []
  /// We change what is selected, and not someone who uses a screen reader.
  private var isOurs = false

  init(item: Item) {
    self.item = item
    super.init()
    let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("row"))
    column.resizingMask = .autoresizingMask
    table.addTableColumn(column)
    table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
    table.headerView = nil
    table.style = .sourceList
    table.rowSizeStyle = .default
    table.floatsGroupRows = false
    table.allowsMultipleSelection = true
    // The engine has the focus.
    table.refusesFirstResponder = true
    table.focusRingType = .none
    table.dataSource = self
    table.delegate = self
    scroll.documentView = table
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    // Our layout knows what is above it.
    scroll.automaticallyAdjustsContentInsets = false
    scroll.contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      self, selector: #selector(hasScrolled(_:)), name: NSView.boundsDidChangeNotification,
      object: scroll.contentView)
    item.keeper = self
  }

  func show(_ new: Widget, _ next: [SourceRow]) {
    let (old, before): (Widget, [SourceRow]) = (widget, rows)
    widget = new
    rows = next
    isOurs = true
    let isSame: Bool =
      before.count == next.count && zip(before, next).allSatisfy { $0.item === $1.item }
    if isSame {
      let changed = IndexSet(next.indices.filter { before[$0] != next[$0] })
      if !changed.isEmpty {
        NSAnimationContext.runAnimationGroup { (context: NSAnimationContext) in
          context.duration = 0
          table.noteHeightOfRows(withIndexesChanged: changed)
        }
      }
      for index in changed { fill(index) }
    } else {
      table.reloadData()
    }
    let selected = IndexSet(next.indices.filter { next[$0].isSelected })
    if table.selectedRowIndexes != selected {
      table.selectRowIndexes(selected, byExtendingSelection: false)
    }
    isOurs = false
    table.setAccessibilityLabel(item.aria["aria-label"] ?? "")
    table.enumerateAvailableRowViews { (view: NSTableRowView, index: Int) in
      (view as? SourceRowView)?.hasKeys = new.hasFocus
      if next.indices.contains(index) {
        view.isTargetForDropOperation = next[index].widget.has("highlighted")
      }
    }
    if old.text("selected") != new.text("selected"), let first = selected.first {
      table.scrollRowToVisible(first)
    }
    tell()
  }

  private func fill(_ index: Int) {
    let view: NSView? = table.view(atColumn: 0, row: index, makeIfNecessary: false)
    if let cell = view as? SourceCell {
      cell.show(rows[index])
    } else if view != nil {
      table.reloadData(forRowIndexes: IndexSet(integer: index), columnIndexes: IndexSet(integer: 0))
    }
  }

  @objc private func hasScrolled(_ notification: Notification) { tell() }

  /// Also those that one can't see now, as they mustn't be where others are
  func tell() {
    guard let stage = scroll.stageAround else { return }
    for (index, row) in rows.enumerated() where index < table.numberOfRows {
      guard let place = stage.place(table.rect(ofRow: index), of: table) else { continue }
      row.item.put(place)
      let view: NSView? = table.view(atColumn: 0, row: index, makeIfNecessary: false)
      (view as? SourceCell)?.tell()
    }
  }

  func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

  func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
    guard rows.indices.contains(row), !rows[row].isGap else { return nil }
    let id = NSUserInterfaceItemIdentifier("cell")
    let old = tableView.makeView(withIdentifier: id, owner: nil) as? SourceCell
    let cell: SourceCell = old ?? SourceCell(id)
    cell.show(rows[row])
    return cell
  }

  func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
    let view = SourceRowView()
    view.hasKeys = widget.hasFocus
    return view
  }

  func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
    let usual: CGFloat = tableView.rowHeight
    guard rows.indices.contains(row) else { return usual }
    if rows[row].isGap { return (usual / 2).rounded() }
    return rows[row].widget.text("detail").isEmpty ? usual : usual + SourceCell.detailHeight
  }

  func tableView(_ tableView: NSTableView, isGroupRow row: Int) -> Bool {
    rows.indices.contains(row) && rows[row].isHeading
  }

  func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
    guard rows.indices.contains(row) else { return false }
    return !rows[row].isHeading && !rows[row].widget.has("disabled")
  }

  /// A screen reader has chosen something. The app says whether that is so.
  func tableViewSelectionDidChange(_ notification: Notification) {
    guard !isOurs, let index = table.selectedRowIndexes.first, rows.indices.contains(index) else {
      return
    }
    Act(item: item).select(rows[index].widget.text("index"))
    isOurs = true
    let selected = IndexSet(rows.indices.filter { rows[$0].isSelected })
    table.selectRowIndexes(selected, byExtendingSelection: false)
    isOurs = false
  }
}

/// What is selected has the color of the system only while the list has the keys.
@MainActor final class SourceRowView: NSTableRowView {
  var hasKeys = false {
    didSet { if hasKeys != oldValue { needsDisplay = true } }
  }

  override var isEmphasized: Bool {
    get { hasKeys && (window?.isKeyWindow ?? false) }
    set {}
  }
}

@MainActor final class SourceCell: NSTableCellView {
  private let icon = NSImageView()
  private let name = NSTextField(labelWithString: "")
  private let detail = NSTextField(labelWithString: "")
  private let count = NSTextField(labelWithString: "")
  private let arrow = NSImageView()
  private let badge = NSHostingView(rootView: BadgeView(text: ""))
  private let texts = NSStackView()
  private let line = NSStackView()
  private var start: NSLayoutConstraint?
  private var iconWidth: NSLayoutConstraint?
  /// What the app has in it
  private var islands: [Island] = []

  /// How far in each level of a list with levels is
  private static let indentation: CGFloat = NSOutlineView().indentationPerLevel
  /// For the widest of the usual symbols. People choose the size of sidebars in the settings of the system.
  private static func iconRoom(_ style: NSTableView.RowSizeStyle) -> CGFloat {
    switch style {
    case .small: return 18
    case .large: return 26
    default: return 20
    }
  }
  private static let detailFont: NSFont = NSFont.preferredFont(forTextStyle: .subheadline)
  static let detailHeight: CGFloat =
    (detailFont.ascender - detailFont.descender + detailFont.leading).rounded(.up)

  init(_ id: NSUserInterfaceItemIdentifier) {
    super.init(frame: .zero)
    identifier = id
    // The system gives these their sizes and colors, also if the row is selected.
    textField = name
    imageView = icon
    // Symbols are of different widths, but what is next to them is in line.
    iconWidth = icon.widthAnchor.constraint(equalToConstant: SourceCell.iconRoom(.medium))
    iconWidth?.isActive = true
    for text in [name, detail] {
      text.lineBreakMode = .byTruncatingTail
      text.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }
    detail.font = SourceCell.detailFont
    detail.textColor = .secondaryLabelColor
    count.textColor = .secondaryLabelColor
    arrow.contentTintColor = .secondaryLabelColor
    arrow.symbolConfiguration = NSImage.SymbolConfiguration(scale: .small)
    texts.orientation = .vertical
    texts.alignment = .leading
    texts.spacing = 0
    texts.setViews([name, detail], in: .center)
    texts.setHuggingPriority(NSLayoutConstraint.Priority(1), for: .horizontal)
    texts.setClippingResistancePriority(.defaultLow, for: .horizontal)
    line.orientation = .horizontal
    line.alignment = .centerY
    line.distribution = .fill
    line.translatesAutoresizingMaskIntoConstraints = false
    addSubview(line)
    let start: NSLayoutConstraint = line.leadingAnchor.constraint(equalTo: leadingAnchor)
    self.start = start
    NSLayoutConstraint.activate([
      start, line.trailingAnchor.constraint(equalTo: trailingAnchor),
      line.centerYAnchor.constraint(equalTo: centerYAnchor),
    ])
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override var rowSizeStyle: NSTableView.RowSizeStyle {
    didSet { iconWidth?.constant = SourceCell.iconRoom(rowSizeStyle) }
  }

  func show(_ row: SourceRow) {
    let widget: Widget = row.widget
    let isDisabled: Bool = widget.has("disabled")
    name.stringValue = widget.text("label")
    name.textColor = isDisabled ? .disabledControlTextColor : .labelColor
    if row.isHeading { name.textColor = .secondaryLabelColor }
    detail.stringValue = widget.text("detail")
    detail.isHidden = detail.stringValue.isEmpty
    count.stringValue = widget.text("count")
    count.font = NSFont.monospacedDigitSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)
    badge.rootView = BadgeView(text: widget.text("badge"))
    let symbolName: String? = symbol(widget.text("icon"))
    icon.image = symbolName.flatMap { NSImage(systemSymbolName: $0, accessibilityDescription: nil) }
    icon.isEnabled = !isDisabled
    if widget.has("collapsible") {
      let isClosed: Bool = widget.has("collapsed")
      arrow.image = NSImage(
        systemSymbolName: isClosed ? "chevron.forward" : "chevron.down",
        accessibilityDescription: isClosed ? Words.collapsed : Words.expanded)
    } else {
      arrow.image = nil
    }
    start?.constant = CGFloat(row.level) * SourceCell.indentation
    arrange(row)
  }

  private func island(_ item: Item, isFlexible: Bool) -> Island {
    islands.first { $0.item === item } ?? Island(item: item, isFlexible: isFlexible)
  }

  /// In the order in which our own rows have it
  private func arrange(_ row: SourceRow) {
    var all: [NSView] = []
    var used: [Island] = []
    func add(_ item: Item, isFlexible: Bool) {
      let own: Island = island(item, isFlexible: isFlexible)
      used.append(own)
      all.append(own)
    }
    if let start = row.start {
      add(start, isFlexible: false)
    } else if icon.image != nil {
      all.append(icon)
    }
    if let field = row.field {
      add(field, isFlexible: true)
    } else if !row.isEditing {
      all.append(texts)
    }
    if !row.widget.text("badge").isEmpty { all.append(badge) }
    if !count.stringValue.isEmpty { all.append(count) }
    if arrow.image != nil { all.append(arrow) }
    for item in row.more { add(item, isFlexible: false) }
    islands = used
    let isSame: Bool =
      all.count == line.arrangedSubviews.count
      && zip(all, line.arrangedSubviews).allSatisfy { $0 === $1 }
    if isSame { return }
    for old in line.arrangedSubviews { old.removeFromSuperview() }
    for view in all { line.addArrangedSubview(view) }
  }

  func tell() {
    for island in islands { island.tell() }
  }
}
