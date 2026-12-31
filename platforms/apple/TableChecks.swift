#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkTable() async -> String? {
      let specs = "name=Name 4000\nsize=File Size 80 right\nother".split(separator: "\n")
        .compactMap(ColumnSpec.init)
      var widths = TableWidths(specs)
      guard specs.count == 3, specs[1].label == "File Size", specs[1].right,
        widths.fitted(specs[0], in: 500) == 300, widths.fitted(specs[0], in: 250) == 100,
        widths.resize(1, to: 112.3), !widths.resize(1, to: 112),
        widths.encoded == "name=4000 size=112 other=120",
        widths.fitted(specs[0], in: 500) == 268
      else { return "column fitting" }
      open("task-manager")
      let manager = current
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<140 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(75))
        }
        return false
      }
      func list() -> Node? {
        manager.nodes.values.first { $0.kind == "list-view" && $0.has("columns") }
      }
      guard
        await wait({
          manager.nodes.values.contains { $0["content"] == applicationTitle("task-manager") }
            && list() != nil
        }
        ),
        let first = list()
      else { return "task manager process grouping " + manager.issue }
      manager.event(first, "sort", ["column": "memory", "descending": true])
      guard await wait({ list()?["sort"] == "memory" && list()?.has("descending") == true })
      else { return "table sorting" }
      #if os(macOS)
        func marker(_ view: NSView?) -> ColumnTracker? {
          guard let view else { return nil }
          if let marker = view as? ColumnMarker.Marker, let tracker = marker.tracker,
            tracker.list == list()?.id, tracker.table != nil
          {
            return tracker
          }
          for child in view.subviews {
            if let found = marker(child) { return found }
          }
          return nil
        }
        func tracker() -> ColumnTracker? { marker(manager.desktopWindow?.contentView) }
        guard await wait({ tracker()?.table?.tableColumns.count == 5 }),
          let live = tracker(), let table = live.table, table.allowsColumnResizing,
          let index = live.widths.columns.firstIndex(where: { $0.id == "cpu" }),
          let processes = manager.nodes["menu-processes"]
        else {
          return "native table missing " + (list()?["columns"] ?? "-")
            + " count=\(tracker()?.table?.tableColumns.count ?? -1)"
        }
        guard let header = table.headerView, let window = header.window else {
          return "missing headers"
        }
        let original = table.tableColumns[index].width
        let frame = header.headerRect(ofColumn: index)
        let time = ProcessInfo.processInfo.systemUptime
        func mouse(_ type: NSEvent.EventType, _ dx: CGFloat, _ elapsed: TimeInterval) -> NSEvent? {
          let point = NSPoint(x: frame.maxX - 1 + dx, y: frame.midY)
          return NSEvent.mouseEvent(
            with: type, location: header.convert(point, to: nil), modifierFlags: [],
            timestamp: time + elapsed, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0,
            clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)
        }
        // Feed only this test application's event queue. AppKit's header
        // enters its own tracking loop while mouseDown is running.
        let distance = 137 - original
        guard let down = mouse(.leftMouseDown, 0, 0), let start = mouse(.leftMouseDragged, 8, 0.03),
          let drag = mouse(.leftMouseDragged, distance, 0.08),
          let up = mouse(.leftMouseUp, distance, 0.1)
        else { return "table event fixture" }
        for event in [up, drag, start] { NSApp.postEvent(event, atStart: true) }
        header.mouseDown(with: down)
        // Wait for tracking to end and the flexible column to absorb
        // the drag before using its width as the resize baseline.
        func fillsViewport() -> Bool {
          guard let viewport = table.enclosingScrollView?.contentView.bounds.width,
            table.tableColumns.count == 5
          else { return false }
          let used = table.rect(ofColumn: 4).maxX + table.rect(ofColumn: 0).minX
          return abs(used - viewport) < 2
        }
        guard await wait({ fillsViewport() && header.resizedColumn == -1 }) else {
          return "unsettled header drag " + live.widths.encoded
        }
        let chosen = Int(table.tableColumns[index].width.rounded())
        guard abs(CGFloat(chosen) - original) > 5, live.widths.encoded.contains("cpu=\(chosen)")
        else {
          print("matching tracker", tracker() === live, live.table === table)
          return "native resize \(original) to \(chosen) " + live.widths.encoded
        }
        // A synthetic drag can finish in the same run-loop turn as
        // subsequent controls. Require the real controller to persist it.
        guard let home = environment["XDG_CONFIG_HOME"],
          await wait({
            let path = home + "/byo-os/settings/task-manager.toml"
            return (try? String(contentsOfFile: path, encoding: .utf8))?.contains("cpu=\(chosen)")
              == true
          })
        else { return "unpublished header drag " + live.widths.encoded }
        let originalSize = window.contentView?.bounds.size ?? .zero
        let originalViewport = table.enclosingScrollView?.contentView.bounds.width ?? 0
        let originalFirst = table.tableColumns[0].width
        let logical = live.widths.encoded
        window.setContentSize(NSSize(width: originalSize.width - 100, height: originalSize.height))
        guard await wait({ fillsViewport() && table.tableColumns[0].width < originalFirst - 65 }),
          abs(table.tableColumns[index].width - CGFloat(chosen)) < 1,
          live.widths.encoded == logical
        else {
          return "window resizing overwrote widths " + live.widths.encoded
        }
        window.setContentSize(originalSize)
        guard
          await wait({
            // A live process list can acquire a vertical scrollbar.
            let viewport = table.enclosingScrollView?.contentView.bounds.width ?? 0
            let delta = viewport - originalViewport
            return fillsViewport() && abs(delta) < 24
              && abs(table.tableColumns[0].width - originalFirst - delta) < 2
              && abs(table.tableColumns[index].width - CGFloat(chosen)) < 1
          }),
          live.widths.encoded == logical
        else {
          return "failed to expand table " + live.widths.encoded
            + " from \(originalFirst) to \(table.tableColumns.map { $0.width }) viewport \(originalViewport) -> \(table.enclosingScrollView?.contentView.bounds.width ?? 0) edge \(table.rect(ofColumn: 4).maxX)"
        }
        manager.control(processes, 0)
        guard
          await wait({
            list()?.id != first.id && list()?["columns"].contains("cpu=CPU \(chosen) right") == true
          }),
          let second = list(), let apps = manager.nodes["menu-apps"]
        else { return "process widths " + (list()?["columns"] ?? "-") }
        manager.control(apps, 0)
        guard
          await wait({
            list()?.id != second.id
              && list()?["columns"].contains("cpu=CPU \(chosen) right") == true
              && tracker()?.table != nil
          })
        else { return "restored widths " + (list()?["columns"] ?? "-") }
        try? await Task.sleep(for: .milliseconds(500))
        if let path = environment["BYO_CHECK_CAPTURE"],
          let view = manager.desktopWindow?.contentView,
          let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
        {
          view.cacheDisplay(in: view.bounds, to: bitmap)
          try? bitmap.representation(using: .png, properties: [:])?.write(
            to: URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(
              "mac-columns.png"))
        }
        guard let final = tracker()?.table, final.tableColumns.count == 5,
          let visible = final.enclosingScrollView?.contentView.bounds.width
        else { return "missing restored table" }
        let measured = final.tableColumns.map { $0.width }
        let edge = final.rect(ofColumn: 4).maxX
        print("Restored column sizes", measured, "edge", edge, "viewport", visible)
        guard edge <= visible + 1, abs(measured[index] - CGFloat(chosen)) <= 1 else {
          return "clipped restored table"
        }
      #endif
      return nil
    }
  }
#endif
