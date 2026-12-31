#if os(macOS) && !SNAPSHOT
  import AppKit
  import ScreenCaptureKit

  // Backdrop materials and window chrome are combined by WindowServer.
  // Request only the current process and only this test's own window.
  @MainActor func composedImage(_ window: NSWindow) async throws -> NSBitmapImageRep {
    if #available(macOS 14.4, *), CGPreflightScreenCaptureAccess() {
      do {
        let own = try await SCShareableContent.currentProcess
        if let source = own.windows.first(where: {
          $0.windowID == CGWindowID(window.windowNumber)
            && $0.owningApplication?.processID == ProcessInfo.processInfo.processIdentifier
        }) {
          let filter = SCContentFilter(desktopIndependentWindow: source)
          if #available(macOS 26, *) {
            let options = SCScreenshotConfiguration()
            options.ignoreShadows = true
            options.showsCursor = false
            let output = try await SCScreenshotManager.captureScreenshot(
              contentFilter: filter, configuration: options)
            if let image = output.sdrImage {
              print("WindowServer image")
              return NSBitmapImageRep(cgImage: image)
            }
          }
          let config = SCStreamConfiguration()
          config.width = Int(window.frame.width * window.backingScaleFactor)
          config.height = Int(window.frame.height * window.backingScaleFactor)
          config.showsCursor = false
          config.ignoreShadowsSingleWindow = true
          let image = try await SCScreenshotManager.captureImage(
            contentFilter: filter, configuration: config)
          print("WindowServer capture")
          return NSBitmapImageRep(cgImage: image)
        }
        print("Own window unavailable")
      } catch { print("Window capture failed", error) }
    }
    // Keep the actual window appearance when capturing a non-key
    // window and include the frame, which also contains sidebar chrome.
    if let frame = window.contentView?.superview {
      window.displayIfNeeded()
      frame.layoutSubtreeIfNeeded()
      if let bitmap = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) {
        window.effectiveAppearance.performAsCurrentDrawingAppearance {
          frame.cacheDisplay(in: frame.bounds, to: bitmap)
        }
        return bitmap
      }
    }
    return try windowImage(window, background: .windowBackgroundColor)
  }

  // cacheDisplay alone can omit entire layer-backed controls.
  @MainActor func windowImage(_ window: NSWindow, background: NSColor? = nil) throws
    -> NSBitmapImageRep
  {
    guard let view = window.contentView,
      let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
    else { throw CocoaError(.fileReadUnknown) }
    view.layoutSubtreeIfNeeded()
    if let layer = view.layer, let graphics = NSGraphicsContext(bitmapImageRep: bitmap) {
      let context = graphics.cgContext
      if let background {
        context.setFillColor(background.cgColor)
        context.fill(view.bounds)
      }
      // AppKit's layer tree uses a top-left origin. Leave the background
      // transparent because render(in:) cannot reproduce the glass backdrop.
      if view.isFlipped {
        context.translateBy(x: 0, y: view.bounds.height)
        context.scaleBy(x: 1, y: -1)
      }
      layer.render(in: context)
    } else {
      view.cacheDisplay(in: view.bounds, to: bitmap)
    }
    return bitmap
  }

  // Run inside the real SwiftUI scene lifecycle. Do not inspect other apps.
  extension Library {
    /// The bundle was opened with a document by Launch Services.
    func checkExternalDocument() async -> String? {
      func field(_ test: (Node) -> Bool) -> Bool {
        current.nodes.values.contains { $0.kind == "text-field" && test($0) }
      }
      for _ in 0..<100 where !field({ $0["value"] == "Orchard 🍐" }) {
        try? await Task.sleep(for: .milliseconds(100))
      }
      let editor = current
      guard editor.name == "editor", field({ $0["value"] == "Orchard 🍐" }) else {
        return "Launch Services document delivery " + editor.name + " " + editor.issue
      }
      guard
        let menu = editor.nodes.values.first(where: {
          $0.kind == "menu-item" && $0.id.hasSuffix("-fonts-m")
        })
      else {
        return "Missing Fonts menu item"
      }
      editor.control(menu, 0)
      let manager = NSFontManager.shared
      for _ in 0..<80 {
        if manager.target is FontPanel && manager.fontPanel(false)?.isVisible == true { break }
        try? await Task.sleep(for: .milliseconds(50))
      }
      guard let panel = manager.fontPanel(false), panel.isVisible, manager.target is FontPanel,
        let dialog = editor.nodes.values.first(where: { $0.kind == "font-dialog" }),
        editor.modal == nil
      else {
        return "Missing nonmodal font panel"
      }
      var choice = FontChoice(dialog)
      choice.family = "Georgia"
      choice.size = 18
      choice.send(to: dialog, via: editor)
      for _ in 0..<80 {
        if editor.nodes.values.contains(where: {
          $0.kind == "text-field" && $0["font-family"].contains("Georgia")
            && $0["text-class"].contains("18px")
        }) {
          break
        }
        try? await Task.sleep(for: .milliseconds(50))
      }
      guard
        editor.nodes.values.contains(where: {
          $0.kind == "text-field" && $0["font-family"].contains("Georgia")
            && $0["text-class"].contains("18px")
        })
      else {
        return "Font change missing"
      }
      panel.performClose(nil)
      for _ in 0..<80 {
        if editor.nodes[dialog.id] == nil { break }
        try? await Task.sleep(for: .milliseconds(50))
      }
      guard editor.nodes[dialog.id] == nil, !(manager.target is FontPanel) else {
        return "Font panel not released"
      }
      return nil
    }

    private func wait(_ check: () -> Bool) async -> Bool {
      for _ in 0..<80 {
        if check() { return true }
        try? await Task.sleep(for: .milliseconds(100))
      }
      return false
    }
    private var mainWindows: [NSWindow] {
      NSApp.windows.filter { $0.isVisible && $0.canBecomeMain && !($0 is NSPanel) }
    }

    /// Calculator: a window of a fixed size, its keyboard, closing and reopening
    func checkWindow() async -> String? {
      open("calculator")
      guard await wait({ mainWindows.count == 1 && current.window != nil }) else {
        return "launch, windows: " + mainWindows.map(\.title).joined(separator: ", ")
      }
      // Native layout can report a second size before the first wire
      // reply. Both replies acknowledge layout. A later app request wins.
      let sizing = Host()
      func sized(_ width: Int) -> Node {
        Node([
          "kind": "app-window", "id": "win", "props": ["width": String(width), "height": "400"],
        ])
      }
      sizing.nodes["win"] = sized(500)
      for width in [550, 620] { sizing.reportSize(CGSize(width: width, height: 400), for: "win") }
      for width in [550, 620, 500] {
        let update = sized(width)
        sizing.receivedSize(update)
        guard (sizing.acknowledgedSizes["win"] != nil) == (width != 500) else {
          return "window configuration acknowledgment"
        }
        sizing.nodes["win"] = update
      }
      let original = current
      let window = mainWindows[0]
      try? await Task.sleep(for: .milliseconds(450))
      if let issue = await KeyboardChecks.calculator(original) { return issue }
      for (mode, width, height) in [
        ("regular", 244, 391), ("scientific", 500, 300), ("programmer", 400, 540),
        ("regular", 244, 391),
      ] {
        guard let control = original.nodes["mode"] else { return "missing modes" }
        original.control(control, 3, mode)
        guard
          await wait({
            window.contentMinSize == window.contentMaxSize
              && window.contentLayoutRect.size == CGSize(width: width, height: height)
          })
        else { return "fixed dimensions for " + mode + " \(window.contentLayoutRect.size)" }
      }
      open("calculator")
      try? await Task.sleep(for: .milliseconds(450))
      guard mainWindows.count == 1, current === original else { return "second window" }
      window.performClose(nil)
      guard await wait({ !self.visible && mainWindows.isEmpty }) else { return "close" }
      open("calculator")
      guard await wait({ self.visible && mainWindows.count == 1 && self.current === original })
      else { return "reopen" }
      return nil
    }

    /// Trails: the sidebar is that of the system
    func checkSidebar() async -> String? {
      open("trails")
      guard await wait({ current.desktopWindow?.isVisible == true }) else { return "launch" }
      let guide = current
      func split(in view: NSView?) -> NSSplitView? {
        if let split = view as? NSSplitView, split.isVertical, split.arrangedSubviews.count == 2 {
          return split
        }
        for child in view?.subviews ?? [] {
          if let found = split(in: child) { return found }
        }
        return nil
      }
      func sidebar() -> CGFloat {
        guard let split = split(in: guide.desktopWindow?.contentView),
          let first = split.arrangedSubviews.first
        else { return -1 }
        return split.isSubviewCollapsed(first) ? 0 : first.frame.width
      }
      guard await wait({ sidebar() > 0 }) else { return "native split \(sidebar())" }
      try? await Task.sleep(for: .milliseconds(500))
      guard await wait({ abs(sidebar() - 240) <= 1 }) else {
        return "initial sidebar width \(sidebar())"
      }
      guide.toggle("trails")
      guard await wait({ sidebar() == 0 }) else { return "collapse sidebar \(sidebar())" }
      guide.toggle("trails")
      guard await wait({ abs(sidebar() - 240) <= 1 }) else { return "restore sidebar \(sidebar())" }
      return nil
    }
  }
#endif
