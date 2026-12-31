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
    func checkExternalDocument() async {
      if environment["BYO_PROSE_TEST"] == "1" {
        if let issue = await checkLinks() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Help links")
        exit(0)
      }
      if environment["BYO_FONT_TEST"] == "1" {
        if let issue = await checkFontBook() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed font specimen")
        exit(0)
      }
      if environment["BYO_PREVIEW_TEST"] == "1" {
        if let issue = await checkDocumentPreview() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed document preview")
        exit(0)
      }
      if environment["BYO_REACTION_TEST"] == "1" {
        if let issue = await checkReaction() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed reaction panel")
        exit(0)
      }
      if environment["BYO_DRAFT_TEST"] == "1" {
        if let issue = await checkDraft() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Mail draft")
        exit(0)
      }
      if environment["BYO_MAIL_TEST"] == "1" {
        if let issue = await checkMail() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Mail sheet")
        exit(0)
      }
      if environment["BYO_CHARACTER_TEST"] == "1" {
        if let issue = await checkCharacters() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Character Map")
        exit(0)
      }
      if environment["BYO_GRID_TEST"] == "1" {
        if let issue = await checkGrid() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed grid selection and opening")
        exit(0)
      }
      if environment["BYO_TASK_TEST"] == "1" {
        if let issue = await checkTasks() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed background tasks")
        exit(0)
      }
      if environment["BYO_NOTICE_TEST"] == "1" {
        if let issue = await checkNotices() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed notifications")
        exit(0)
      }
      if environment["BYO_DEVICE_TEST"] == "1" {
        if let issue = await checkDevices() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed device data")
        exit(0)
      }
      if environment["BYO_AUDIO_TEST"] == "1" {
        if let issue = await checkAudioDevices() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed audio devices")
        exit(0)
      }
      if environment["BYO_PIXEL_TEST"] == "1" {
        if let issue = await checkPixels() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed pixel sampling")
        exit(0)
      }
      if environment["BYO_NUMERIC_TEST"] == "1" {
        if let issue = await checkNumbers() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed numeric controls")
        exit(0)
      }
      if environment["BYO_ALERT_TEST"] == "1" {
        if let issue = await checkAlerts() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed native alerts")
        exit(0)
      }
      if environment["BYO_PDF_TEST"] == "1" {
        if let issue = await checkPDFMarks() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed PDF annotations")
        exit(0)
      }
      if environment["BYO_CROP_TEST"] == "1" {
        if let issue = await checkCrop() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed image cropping")
        exit(0)
      }
      if environment["BYO_PRINT_TEST"] == "1" {
        if let issue = await checkPrint() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Print preview")
        exit(0)
      }
      if environment["BYO_WRAP_TEST"] == "1" {
        if let issue = await checkWrap() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Editor wrapping")
        exit(0)
      }
      if environment["BYO_FIELD_TEST"] == "1" {
        if let issue = await checkFields() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Multiline fields")
        exit(0)
      }
      if environment["BYO_BROWSER_TEST"] == "1" {
        if let issue = await checkBrowser() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Browser sessions")
        exit(0)
      }
      if environment["BYO_CLIP_TEST"] == "1" {
        if let issue = await checkClipboard() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Clipboard History")
        exit(0)
      }
      if environment["BYO_PAINT_TEST"] == "1" {
        if let issue = await checkPaint() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Paint pencil, undo, redo and PNG export")
        exit(0)
      }
      if environment["BYO_INDEX_TEST"] == "1" {
        if let issue = await checkLetters() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed section index and keyboard selection")
        exit(0)
      }
      if let phase = environment["BYO_READER_PHASE"] {
        if let issue = await checkReader(phase) {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Reader", phase)
        exit(0)
      }
      if let phase = environment["BYO_REMINDER_PHASE"] {
        if let issue = await checkReminders(phase) {
          print("Failed", issue)
          exit(1)
        }
        print("Passed reminders", phase)
        exit(0)
      }
      if let phase = environment["BYO_SETTINGS_PHASE"] {
        if let issue = await checkPreferences(phase) {
          print("Failed", issue)
          exit(1)
        }
        print("Passed settings", phase)
        exit(0)
      }
      if environment["BYO_TABLE_TEST"] == "1" {
        if let issue = await checkTable() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed native table sizing and sorting")
        exit(0)
      }
      if environment["BYO_TERMINAL_TEST"] == "1" {
        if let issue = await checkTerminalKeys() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed Terminal composition, keys, multiple file URLs and plain text drops")
        exit(0)
      }
      if environment["BYO_POINTER_TEST"] == "1" {
        if let issue = await checkPointer() {
          print("Failed", issue)
          exit(1)
        }
        print("Passed pointer flag, reveal, cancellation and restart")
        exit(0)
      }
      for _ in 0..<100 {
        if let editor = controller(named: "editor"), editor.desktopWindow?.isVisible == true,
          editor.nodes.values.contains(where: {
            $0.kind == "text-field" && $0["value"] == "Orchard 🍐"
          })
        {
          guard
            let menu = editor.nodes.values.first(where: {
              $0.kind == "menu-item" && $0.id.hasSuffix("-fonts-m")
            })
          else {
            print("Missing Fonts menu item")
            exit(1)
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
            print("Missing nonmodal font panel")
            exit(1)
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
            print("Font change missing")
            exit(1)
          }
          panel.performClose(nil)
          for _ in 0..<80 {
            if editor.nodes[dialog.id] == nil { break }
            try? await Task.sleep(for: .milliseconds(50))
          }
          guard editor.nodes[dialog.id] == nil, !(manager.target is FontPanel) else {
            print("Font panel not released")
            exit(1)
          }
          print("Passed AppKit font panel, document size change and close")
          if let issue = await checkContacts() {
            print("Failed", issue)
            exit(1)
          }
          print(
            "Passed Contacts import, controller termination, draft recovery, save and vCard export")
          if environment["BYO_CONTACT_TEST"] == "1" { exit(0) }
          if let issue = await checkFiles() {
            print("Failed", issue)
            exit(1)
          }
          print(
            "Passed Explorer navigation, rename, search, refresh, transfers, clipboard formats and history"
          )
          fflush(stdout)
          if environment["BYO_FILE_TEST"] == "1" { exit(0) }
          if let issue = await checkPopups() {
            print("Failed", issue)
            exit(1)
          }
          print("Passed Notes menu, formatting and dismissal")
          if let issue = await checkCalendar() {
            print("Failed", issue)
            exit(1)
          }
          print("Passed calendar create, edit, reload, search and reopen")
          fflush(stdout)
          if let issue = await checkPointer() {
            print("Failed", issue)
            exit(1)
          }
          print("Passed pointer flag, reveal, cancellation and restart")
          if let issue = await checkTerminalKeys() {
            print("Failed", issue)
            exit(1)
          }
          print("Passed Terminal composition, keys, multiple file URLs and plain text drops")
          if let issue = await checkTable() {
            print("Failed", issue)
            exit(1)
          }
          print("Passed native table sizing and sorting")
          print("Passed Launch Services document delivery")
          exit(0)
        }
        try? await Task.sleep(for: .milliseconds(100))
      }
      print("Failed Launch Services document delivery", current.name, current.issue)
      exit(1)
    }

    func checkWindows() async {
      func windows() -> [NSWindow] {
        NSApp.windows.filter { $0.isVisible && $0.canBecomeMain && !($0 is NSPanel) }
      }
      func expect(_ stage: String, _ check: () -> Bool) async {
        for _ in 0..<80 {
          if check() { return }
          try? await Task.sleep(for: .milliseconds(100))
        }
        print(
          "Failed at", stage, "visible", visible, "current", current.name,
          "windows", windows().map { ($0.title, $0.isKeyWindow) })
        exit(1)
      }
      await expect("launch") {
        self.visible == ["calculator"] && windows().count == 1 && self.current.window != nil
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
          print("Failed window configuration acknowledgment")
          exit(1)
        }
        sizing.nodes["win"] = update
      }
      let original = current
      let first = windows()[0]
      try? await Task.sleep(for: .milliseconds(450))
      if let issue = await KeyboardChecks.calculator(original) {
        print(issue)
        exit(1)
      }
      print("Passed keyboard calculation, mode changes and focus routing")
      open("character-map")
      await expect("separate windows") {
        self.visible.count == 2 && windows().count == 2 && self.current.name == "character-map"
          && self.current.window != nil
      }
      let second = windows().first { $0 !== first }!
      await expect("independent sizing") { second.contentMinSize != second.contentMaxSize }
      try? await Task.sleep(for: .milliseconds(800))
      if let path = environment["BYO_WINDOW_CAPTURES"] {
        for (name, window) in [("calculator", first), ("character-map", second)] {
          let url = URL(fileURLWithPath: path).appendingPathComponent("window-" + name + ".png")
          do {
            let bitmap = try windowImage(window)
            guard let png = bitmap.representation(using: .png, properties: [:]) else {
              throw CocoaError(.fileWriteUnknown)
            }
            try png.write(to: url, options: .atomic)
          } catch {
            print(error)
            exit(1)
          }
        }
      }
      let otherSize = second.frame.size
      for (mode, width, height) in [
        ("regular", 244, 391), ("scientific", 500, 300), ("programmer", 400, 540),
        ("regular", 244, 391),
      ] {
        guard let control = original.nodes["mode"] else { exit(1) }
        original.control(control, 3, mode)
        await expect("fixed dimensions for " + mode) {
          first.contentMinSize == first.contentMaxSize
            && first.contentLayoutRect.size == CGSize(width: width, height: height)
            && second.frame.size == otherSize
        }
        print(mode, first.contentLayoutRect.size)
      }
      open("calculator")
      try? await Task.sleep(for: .milliseconds(450))
      await expect("reuse") {
        windows().count == 2 && first.isVisible && second.isVisible && self.current === original
      }
      if NSApp.isActive {
        await expect("key window") { first.isKeyWindow }
        second.makeKeyAndOrderFront(nil)
        await expect("focus") { self.current.name == "character-map" }
        print("Passed key window focus")
      } else {
        print("Skipped key window focus because AppKit is inactive")
      }
      first.performClose(nil)
      await expect("close") { !self.visible.contains("calculator") && windows().count == 1 }
      open("calculator")
      await expect("reopen") {
        self.current === original && self.visible.count == 2 && windows().count == 2
      }
      open("")
      await expect("launcher") { self.visible.contains("") && windows().count == 3 }
      open("")
      try? await Task.sleep(for: .milliseconds(450))
      await expect("reuse launcher") { windows().count == 3 }
      open("trails")
      await expect("guide launch") {
        self.current.name == "trails" && self.current.desktopWindow?.isVisible == true
      }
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
      await expect("native split") { sidebar() > 0 }
      try? await Task.sleep(for: .milliseconds(500))
      await expect("initial sidebar width") { abs(sidebar() - 240) <= 1 }
      print("Guide sidebar", sidebar())
      guide.toggle("trails")
      await expect("collapse sidebar") { sidebar() == 0 }
      guide.toggle("trails")
      await expect("restore sidebar") { abs(sidebar() - 240) <= 1 }
      print("Passed native sidebar collapse and restoration")
      if let failure = await checkColors() {
        print("Failed at", failure)
        exit(1)
      }
      print("Passed native AppKit color panel, change and close")
      print("Passed independent windows, sizing, reuse, close, reopen and launcher")
      exit(0)
    }
  }
#endif
