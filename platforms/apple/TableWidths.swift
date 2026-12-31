import SwiftUI

// Mirror the portable list's logical widths. Only the first column gives
// up space when the viewport is too small. Its saved width stays intact.
struct TableWidths {
  let columns: [ColumnSpec]
  private var changed: [String: CGFloat] = [:]
  init(_ columns: [ColumnSpec]) { self.columns = columns }
  func preferred(_ column: ColumnSpec) -> CGFloat { changed[column.id] ?? column.width }
  func fitted(_ column: ColumnSpec, in available: CGFloat) -> CGFloat {
    guard column.id == columns.first?.id, available > 0 else { return preferred(column) }
    let others = columns.dropFirst().reduce(CGFloat.zero) { $0 + preferred($1) }
    return min(preferred(column), max(100, available - others))
  }
  mutating func resize(_ index: Int, to width: CGFloat) -> Bool {
    guard columns.indices.contains(index), width.isFinite else { return false }
    let column = columns[index]
    let next = min(4000, max(40, width.rounded()))
    guard next != preferred(column) else { return false }
    changed[column.id] = next
    return true
  }
  var encoded: String {
    columns.map { $0.id + "=" + String(Int(preferred($0).rounded())) }.joined(separator: " ")
  }
}

#if os(macOS)
  // A marker lives inside the native table cell, so multiple windows
  // cannot consume each other's resize notifications.
  @MainActor final class ColumnTracker: NSObject, ObservableObject {
    weak var table: NSTableView?
    weak var host: Host?
    private var observations: [NSKeyValueObservation] = []
    private var queued = false
    var list = ""
    var widths = TableWidths([])
    func attach(_ view: NSView, host: Host, list: String, columns: [ColumnSpec]) {
      var ancestor = view.superview
      while let parent = ancestor, !(parent is NSTableView) { ancestor = parent.superview }
      guard let native = ancestor as? NSTableView else { return }
      if native === table, self.host === host, self.list == list, widths.columns == columns {
        return
      }
      NotificationCenter.default.removeObserver(self)
      queued = false
      observations.removeAll()
      self.host = host
      self.list = list
      widths = TableWidths(columns)
      table = native
      if let clip = native.enclosingScrollView?.contentView {
        clip.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(
          self, selector: #selector(scheduleFit),
          name: NSView.frameDidChangeNotification, object: clip)
      }
      DispatchQueue.main.async { [weak self, weak native] in
        guard let self, let native, native === self.table else { return }
        native.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        self.fit()
      }
      observations = native.tableColumns.map { column in
        column.observe(\.width, options: [.old, .new]) { [weak self] column, change in
          guard change.oldValue != change.newValue else { return }
          MainActor.assumeIsolated { self?.changed(column) }
        }
      }
    }
    private var fitScheduled = false
    private var fitting = false
    @objc private func scheduleFit() {
      // Tiling the table can synchronously emit both frame and column
      // notifications. Coalesce external changes and ignore our own.
      guard !fitScheduled, !fitting else { return }
      fitScheduled = true
      DispatchQueue.main.async { [weak self] in
        guard let self else { return }
        self.fitScheduled = false
        self.fit()
      }
    }
    private func fit() {
      guard !fitting else { return }
      fitting = true
      defer { fitting = false }
      guard let table, let first = table.tableColumns.first,
        table.tableColumns.count == widths.columns.count,
        let viewport = table.enclosingScrollView?.contentView.bounds.width, viewport > 0,
        let spec = widths.columns.first, table.headerView?.resizedColumn == -1
      else { return }
      // Use AppKit's actual column rectangles, including style-dependent
      // edge insets and spacing. The clip view excludes legacy scrollbars.
      let last = table.rect(ofColumn: table.tableColumns.count - 1)
      let edges = table.rect(ofColumn: 0).minX
      let available = first.width + viewport - last.maxX - edges
      let fitted = min(widths.preferred(spec), max(100, available.rounded(.down)))
      if abs(first.width - fitted) > 0.5 { first.width = fitted }
    }
    private func changed(_ column: NSTableColumn) {
      guard let table, let index = table.tableColumns.firstIndex(where: { $0 === column }),
        let header = table.headerView
      else { return }
      // SwiftUI may apply ideal widths after the clip view has already
      // resized. Reconcile on the next turn outside AppKit's delegate.
      if header.resizedColumn == -1 {
        scheduleFit()
        return
      }
      guard header.resizedColumn == index, widths.resize(index, to: column.width) else { return }
      // AppKit reports intermediate widths while tracking. Publish just
      // the settled result once, never a window's automatic resize.
      guard !queued, let host, let id = host.nodes[list]?.id else { return }
      queued = true
      // Capture the original list. The next layout may rebind a cell or
      // detach its marker before we leave the header's tracking loop.
      let pending = widths.columns
      RunLoop.main.perform(inModes: [.default]) { [self, weak host] in
        MainActor.assumeIsolated {
          guard let host, queued, id == list, widths.columns == pending else { return }
          queued = false
          guard let node = host.nodes[id] else { return }
          host.event(node, "columns", ["widths": widths.encoded])
          fit()
        }
      }
    }
  }
  struct ColumnMarker: NSViewRepresentable {
    let tracker: ColumnTracker
    let host: Host
    let list: String
    let columns: [ColumnSpec]
    final class Marker: NSView {
      weak var tracker: ColumnTracker?
      var mounted: ((NSView) -> Void)?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { mounted?(self) }
      }
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
    func makeNSView(context: Context) -> Marker { Marker() }
    func updateNSView(_ view: Marker, context: Context) {
      view.tracker = tracker
      view.mounted = { [weak host, weak tracker] marker in
        guard let host, let tracker else { return }
        tracker.attach(marker, host: host, list: list, columns: columns)
      }
      if view.window != nil { view.mounted?(view) }
    }
  }
#endif
