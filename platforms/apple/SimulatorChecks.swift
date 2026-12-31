#if targetEnvironment(simulator)
  import SwiftUI
  import WebKit
  import Combine

  // Only the test launcher opts in. Run several live controllers in the
  // same iOS process to check that their wires and state remain independent.
  @MainActor extension Library {
    func smokeTest() async {
      let result = FileManager.default.temporaryDirectory.appendingPathComponent("byo-smoke.txt")
      func log(_ line: String) {
        try? line.write(to: result, atomically: true, encoding: .utf8)
      }
      func waitFor(_ predicate: () -> Bool) async -> Bool {
        for _ in 0..<150 {
          if predicate() { return true }
          try? await Task.sleep(for: .milliseconds(100))
        }
        return false
      }
      func viewerNavigation(_ temp: URL) async throws -> Bool {
        let png = temp.appendingPathComponent("Orchard #1.png")
        try PictureFile.encode(DocumentChecks.sample(), format: "png")?.write(to: png)
        guard receiveDocument(png), current.name == "viewer",
          await waitFor({
            self.current.document?["note"].contains("320 × 160") == true
          }), let turn = current.nodes["do1-right"]
        else {
          log("image load " + (current.document?["note"] ?? current.issue))
          return false
        }
        current.control(turn, 0)
        guard
          await waitFor({
            self.current.nodes.values.contains { $0.kind == "file-preview" && $0["turn"] == "90" }
          })
        else {
          log("image rotate")
          return false
        }
        let pdf = temp.appendingPathComponent("Two pages.pdf")
        try DocumentChecks.pdf(pdf)
        guard receiveDocument(pdf), current.name == "viewer",
          await waitFor({
            self.current.document?["note"].contains("Page 1 of 2") == true
          })
        else {
          log("PDF load " + (current.document?["note"] ?? current.issue))
          return false
        }
        // The title is published before the sidebar narrows the viewport.
        // Wait for the scroll view to finish applying that resize.
        var previous: CGSize?
        var stableSamples = 0
        guard
          await waitFor({
            let stage = self.current.testScroll["stage2"]
            defer { previous = stage }
            guard let stage, stage.height > 0, stage == previous,
              self.current.scrollOffsets["stage2"] != nil,
              self.current.pendingScroll["stage2"] == nil,
              self.current.nodes["pic2-1-1"] != nil
            else {
              stableSamples = 0
              return false
            }
            stableSamples += 1
            return stableSamples >= 5
          }), let next = current.nodes["do2-next"]
        else {
          let state = current
          let range = String(describing: state.testScroll["stage2"])
          let offset = String(describing: state.scrollOffsets["stage2"])
          let pending = String(describing: state.pendingScroll["stage2"])
          let page = state.nodes["pic2-1-1"] != nil
          let next = state.nodes["do2-next"] != nil
          log(
            "PDF stage range=\(range) offset=\(offset) pending=\(pending) stable=\(stableSamples) page=\(page) next=\(next)"
          )
          return false
        }
        // A second resize can ask for the same origin before SwiftUI
        // observes the first request being cleared. Both must finish.
        let viewer = current
        let origin: Object = [
          "target": "stage2", "kind": "scroll-to", "props": ["x": "0", "y": "0"],
        ]
        var repeated = false
        let observer = viewer.$pendingScroll.dropFirst().filter { $0["stage2"] == nil }.first().sink
        { _ in
          DispatchQueue.main.async {
            repeated = true
            viewer.message(origin)
          }
        }
        viewer.message(origin)
        let firstJump = viewer.pendingScroll["stage2"]
        viewer.message(origin)
        guard let firstJump, let secondJump = viewer.pendingScroll["stage2"],
          firstJump.point == secondJump.point, firstJump != secondJump
        else {
          log("PDF scroll request identity")
          return false
        }
        let drained = await waitFor({ repeated && viewer.pendingScroll["stage2"] == nil })
        observer.cancel()
        guard drained else {
          log("PDF duplicate origin pending, repeated=\(repeated)")
          return false
        }
        current.control(next, 0)
        guard await waitFor({ self.current.document?["note"].contains("Page 2 of 2") == true })
        else {
          log(
            "PDF scroll " + (current.document?["note"] ?? "") + " "
              + String(describing: current.scrollOffsets["stage2"])
              + String(describing: current.testScroll["stage2"]))
          return false
        }
        if let window = sceneWindow {
          try? await Task.sleep(for: .milliseconds(450))
          let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
          }
          try? picture.pngData()?.write(
            to: result.deletingLastPathComponent().appendingPathComponent("byo-viewer.png"))
        }
        return true
      }
      log("running")
      if environment["BYO_VIEWER_TEST"] == "1" {
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: temp) }
        do {
          try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
          if try await viewerNavigation(temp) { log("viewer-passed") }
        } catch { log("viewer fixture failed") }
        return
      }
      if environment["BYO_PROSE_TEST"] == "1" {
        log(await checkLinks() ?? "prose-passed")
        return
      }
      if environment["BYO_FONT_TEST"] == "1" {
        log(await checkFontBook() ?? "font-passed")
        return
      }
      if environment["BYO_PREVIEW_TEST"] == "1" {
        log(await checkDocumentPreview() ?? "preview-passed")
        return
      }
      if environment["BYO_REACTION_TEST"] == "1" {
        log(await checkReaction() ?? "reaction-passed")
        return
      }
      if environment["BYO_DRAFT_TEST"] == "1" {
        log(await checkDraft() ?? "draft-passed")
        return
      }
      if environment["BYO_MAIL_TEST"] == "1" {
        log(await checkMail() ?? "mail-passed")
        return
      }
      if environment["BYO_CHARACTER_TEST"] == "1" {
        log(await checkCharacters() ?? "character-passed")
        return
      }
      if environment["BYO_GRID_TEST"] == "1" {
        log(await checkGrid() ?? "grid-passed")
        return
      }
      if environment["BYO_TASK_TEST"] == "1" {
        log(await checkTasks() ?? "tasks-passed")
        return
      }
      if environment["BYO_NOTICE_TEST"] == "1" {
        log(await checkNotices() ?? "notices-passed")
        return
      }
      if environment["BYO_DEVICE_TEST"] == "1" {
        log(await checkDevices() ?? "devices-passed")
        return
      }
      if environment["BYO_AUDIO_TEST"] == "1" {
        log(await checkAudioDevices() ?? "audio-passed")
        return
      }
      if environment["BYO_SHOT_TEST"] == "1" {
        log(await checkScreenshot() ?? "shot-passed")
        return
      }
      if environment["BYO_PIXEL_TEST"] == "1" {
        log(await checkPixels() ?? "pixel-passed")
        return
      }
      if environment["BYO_NUMERIC_TEST"] == "1" {
        log(await checkNumbers() ?? "numeric-passed")
        return
      }
      if environment["BYO_ALERT_TEST"] == "1" {
        log(await checkAlerts() ?? "alerts-passed")
        return
      }
      if environment["BYO_PDF_TEST"] == "1" {
        log(await checkPDFMarks() ?? "pdf-passed")
        return
      }
      if environment["BYO_CROP_TEST"] == "1" {
        log(await checkCrop() ?? "crop-passed")
        return
      }
      if environment["BYO_PRINT_TEST"] == "1" {
        log(await checkPrint() ?? "printing-passed")
        return
      }
      if environment["BYO_WRAP_TEST"] == "1" {
        log(await checkWrap() ?? "wrap-passed")
        return
      }
      if environment["BYO_FIELD_TEST"] == "1" {
        log(await checkFields() ?? "fields-passed")
        return
      }
      if environment["BYO_BROWSER_TEST"] == "1" {
        log(await checkBrowser() ?? "browser-passed")
        return
      }
      if environment["BYO_CLIP_TEST"] == "1" {
        log(await checkClipboard() ?? "clip-passed")
        return
      }
      if environment["BYO_PAINT_TEST"] == "1" {
        log(await checkPaint() ?? "paint-passed")
        return
      }
      if environment["BYO_INDEX_TEST"] == "1" {
        log(await checkLetters() ?? "index-passed")
        return
      }
      if let phase = environment["BYO_READER_PHASE"] {
        log(await checkReader(phase) ?? "reader-" + phase)
        return
      }
      if let phase = environment["BYO_REMINDER_PHASE"] {
        log(await checkReminders(phase) ?? "reminders-" + phase)
        return
      }
      if let phase = environment["BYO_SETTINGS_PHASE"] {
        log(await checkPreferences(phase) ?? "preferences-" + phase)
        return
      }
      if environment["BYO_TABLE_TEST"] == "1" {
        log(await checkTable() ?? "table-passed")
        return
      }
      if environment["BYO_TERMINAL_TEST"] == "1" {
        log(await checkTerminalKeys() ?? "terminal-passed")
        return
      }
      if environment["BYO_MENU_TEST"] == "1" {
        log(await checkPopups() ?? "menus-passed")
        return
      }
      if let issue = await checkContacts() {
        log(issue)
        return
      }
      if environment["BYO_CONTACT_TEST"] == "1" {
        log("contacts-passed")
        return
      }
      if let issue = await checkFiles() {
        log(issue)
        return
      }
      if environment["BYO_FILE_TEST"] == "1" {
        log("files-passed")
        return
      }
      if let issue = await checkCalendar() {
        log(issue)
        return
      }
      if let issue = await checkPointer() {
        log(issue)
        return
      }
      if environment["BYO_POINTER_TEST"] == "1" {
        log("pointer-passed")
        return
      }
      if let failure = await PlaybackChecks.check() {
        log(failure)
        return
      }
      if let failure = await PlaybackChecks.controller(self) {
        log(failure)
        return
      }
      if let failure = await RecordingChecks.check(self) {
        log(failure)
        return
      }
      if let failure = TextChecks.run() ?? DocumentChecks.routes() ?? DocumentChecks.orientation() {
        log(failure)
        return
      }
      let ranges = ListSelection.decode("0-3 8 10-200", count: 13)
      guard ListSelection.encode(ranges) == "0-3 8 10-12",
        ListSelection.decode("all", count: 3) == [0, 1, 2]
      else {
        log("table selection")
        return
      }
      let layout = Host()
      layout.nodes["size"] = Node([
        "id": "size", "kind": "view", "props": ["class": "h-4 phone:h-9 w-14 phone:w-16"],
      ])
      layout.phone = true
      guard layout.nodes["size"]?.length("height") == 36,
        layout.nodes["size"]?.length("width") == 64
      else {
        log("compact class overrides")
        return
      }
      layout.phone = false
      guard layout.nodes["size"]?.length("height") == 16,
        layout.nodes["size"]?.length("width") == 56
      else {
        log("regular class restoration")
        return
      }
      open("calculator")
      guard await waitFor({ self.current.nodes["key-6"] != nil }) else {
        log("calculator did not start")
        return
      }
      if let issue = await KeyboardChecks.calculator(
        current,
        scientific: {
          if let window = self.sceneWindow {
            let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
              window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }
            try? picture.pngData()?.write(
              to: result.deletingLastPathComponent().appendingPathComponent("byo-keyboard.png"))
          }
        })
      {
        log(issue)
        return
      }
      for key in ["clear", "6", "multiply", "7", "equals"] {
        guard let button = current.nodes["key-" + key] else {
          log("missing key " + key)
          return
        }
        current.control(button, 0)
      }
      guard await waitFor({ self.current.nodes["result"]?["content"] == "42" }) else {
        log("calculator result")
        return
      }
      guard let mode = current.nodes["mode"] else {
        log("calculator mode")
        return
      }
      current.control(mode, 3, "programmer")
      guard await waitFor({ self.current.nodes["bit-0"] != nil }),
        let base = current.nodes["base-hex"], let bit = current.nodes["bit-0"]
      else {
        log("calculator programmer")
        return
      }
      current.event(base, "pointerdown", ["button": "0"])
      current.event(bit, "pointerdown", ["button": "0"])
      guard await waitFor({ self.current.nodes["result"]?["content"] == "2B" }) else {
        log("calculator bit " + (current.nodes["result"]?["content"] ?? ""))
        return
      }
      current.control(mode, 3, "regular")
      guard await waitFor({ self.current.nodes["mode"]?["value"] == "regular" }),
        let history = current.nodes["do-tape"]
      else {
        log("calculator regular")
        return
      }
      current.control(history, 0)
      guard
        await waitFor({
          self.current.nodes.values.contains {
            $0.id.hasPrefix("item-") && $0.id.hasSuffix("-r") && $0["content"] == "42"
          }
        }), let tape = current.nodes["tape"]
      else {
        log("calculator history")
        return
      }
      current.event(tape, "open", ["index": "0"])
      guard await waitFor({ self.current.nodes["result"]?["content"] == "42" }) else {
        log("calculator history reuse " + (current.nodes["result"]?["content"] ?? ""))
        return
      }
      log("calculated")
      open("trails")
      guard await waitFor({ self.current.nodes["cove"] != nil }), let cove = current.nodes["cove"]
      else {
        log("missing trail")
        return
      }
      current.control(cove, 0)
      guard await waitFor({ self.current.nodes["trails"]?["route"] == "/cove" }),
        let nav = current.nodes["trails"]
      else {
        log("navigate")
        return
      }
      current.control(nav, 5)
      guard await waitFor({ self.current.nodes["trails"]?["route"] == "/" }) else {
        log("back")
        return
      }
      log("navigated")
      if let issue = await checkPopups() {
        log(issue)
        return
      }
      open("preferences")
      if let failure = await SourceChecks.preferences(current) {
        log(failure)
        return
      }
      try? await Task.sleep(for: .milliseconds(650))
      if let window = sceneWindow {
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
          window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        try? image.pngData()?.write(
          to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-sidebar.png"))
      }
      open("reminders")
      if let failure = await SourceChecks.reminders(current) {
        log(failure)
        return
      }
      open("paint")
      guard await waitFor({ self.current.images.buffers["pixels1"] != nil }),
        let paper = current.nodes["paper1"], let initial = current.images.buffers["pixels1"]
      else {
        log("canvas missing")
        return
      }
      for (phase, x, y) in [
        ("pointerdown", 82, 72), ("pointermove", 140, 100), ("pointerup", 140, 100),
      ] {
        current.event(
          paper, phase,
          [
            "x": String(x), "y": String(y), "client-x": String(x), "client-y": String(y),
            "button": "0",
          ])
      }
      guard await waitFor({ self.current.images.buffers["pixels1"] !== initial }) else {
        log("canvas frame")
        return
      }
      log("painted")
      try? await Task.sleep(for: .milliseconds(400))
      if let window = sceneWindow {
        let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
          window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        try? picture.pngData()?.write(
          to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-wells.png"))
      }
      if current.phone {
        guard let width = current.testScroll["colors1"]?.width, width > 0 else {
          log("horizontal palette " + String(describing: current.testScroll["colors1"]))
          return
        }
        current.message([
          "target": "colors1", "kind": "scroll-to", "props": ["x": String(Int(width))],
        ])
        guard await waitFor({ (self.current.scrollOffsets["colors1"]?.x ?? 0) > 0 }) else {
          log("scroll palette")
          return
        }
      }
      if let failure = await checkColors() {
        log(failure)
        return
      }
      open("character-map")
      guard await waitFor({ self.current.nodes["find"] != nil }), let field = current.nodes["find"]
      else {
        log("missing search")
        return
      }
      current.control(field, 2, "euro")
      guard
        await waitFor({
          self.current.nodes.values.contains {
            $0["content"].contains("euro") || $0["label"].contains("Euro Sign")
          }
        })
      else {
        log("character search")
        return
      }
      open("calculator")
      guard current.nodes["result"]?["content"] == "42" else {
        log("state lost")
        return
      }
      open("screenshot")
      guard await waitFor({ self.current.captureMode == "window" && self.current.issue.isEmpty })
      else {
        log("capture service")
        return
      }
      let tool = current
      capture("calculator", from: tool, delay: 1)
      guard await waitFor({ self.current === tool && self.screenshot?.cgImage != nil }) else {
        log("capture image")
        return
      }
      capture("calculator", from: tool, delay: 1)
      open("explorer")
      try? await Task.sleep(for: .milliseconds(1200))
      guard current.name == "explorer" && screenshot == nil else {
        log("capture cancellation")
        return
      }
      let temp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: temp) }
      do {
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        let first = temp.appendingPathComponent("Orchard 🍐.txt")
        let second = temp.appendingPathComponent("More fruit.txt")
        try "Pears and plums\n🍏 Pears and apples".write(
          to: first, atomically: true, encoding: .utf8)
        try "Apricots".write(to: second, atomically: true, encoding: .utf8)
        open("explorer")
        guard await waitFor({ self.current.nodes.values.contains { $0.kind == "file-browser" } }),
          let files = current.nodes.values.first(where: { $0.kind == "file-browser" })
        else {
          log("explorer startup")
          return
        }
        let explorer = current
        for (url, text) in [(first, "Pears and plums\n🍏 Pears and apples"), (second, "Apricots")] {
          open("explorer")
          explorer.offer(url, within: temp.path)
          explorer.event(files, "open", ["path": url.path])
          guard
            await waitFor({
              self.current.name == "editor"
                && self.current.nodes.values.contains {
                  $0.kind == "text-field" && $0["value"] == text
                }
            })
          else {
            log("document " + text + " in " + current.name + " " + current.issue)
            return
          }
          if url == first {
            let host = current
            guard
              let doc = host.nodes.values.first(where: {
                $0.kind == "text-field" && $0["value"] == text
              }),
              await waitFor({ host.editors[doc.id]?.storage?.string == text }),
              let editor = host.editors[doc.id],
              let index = doc.id.dropFirst(4).split(separator: "-").first
            else {
              log("editor surface")
              return
            }
            func action(_ verb: String) -> Node? { host.nodes["do\(index)-\(verb)"] }
            try? await Task.sleep(for: .milliseconds(500))
            editor.command("select", ["from": "0", "to": "5"])
            editor.selectionChanged()
            try? await Task.sleep(for: .milliseconds(250))
            guard let show = action("replace-m") else {
              log("replace menu")
              return
            }
            host.control(show, 0)
            guard
              await waitFor({
                host.nodes["with\(index)"] != nil && host.editors[doc.id]?.marked.count == 2
              }),
              let field = host.nodes["with\(index)"]
            else {
              log(
                "find results " + String(describing: editor.marked) + " "
                  + (host.nodes["find\(index)"]?.initialText ?? "missing"))
              return
            }
            if let window = sceneWindow {
              try? await Task.sleep(for: .milliseconds(550))
              let capture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
                window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
              }
              try? capture.pngData()?.write(
                to: result.deletingLastPathComponent().appendingPathComponent("byo-find.png"))
            }
            guard let active = host.editors[doc.id], active === editor else {
              log("editor recreated")
              return
            }
            host.control(field, 2, "Figs")
            try? await Task.sleep(for: .milliseconds(200))
            guard let all = action("replace-all") else {
              log("replace button")
              return
            }
            host.control(all, 0)
            guard
              await waitFor({
                editor.storage?.string == text.replacingOccurrences(of: "Pears", with: "Figs")
                  && editor.marked.isEmpty
              })
            else {
              log(
                "replace results " + (editor.storage?.string ?? "missing") + " "
                  + String(describing: editor.marked) + " "
                  + (host.nodes["found\(index)"]?.title ?? "missing") + " "
                  + String(all.has("disabled")))
              return
            }
            if let undo = action("undo") {
              host.control(undo, 0)
            } else {
              host.message(["kind": "undo", "target": doc.id])
            }
            guard await waitFor({ editor.storage?.string == text && editor.marked.count == 2 }),
              let done = action("find-end")
            else {
              log("undo search " + (editor.storage?.string ?? "missing"))
              return
            }
            host.control(done, 0)
            guard await waitFor({ editor.marked.isEmpty }) else {
              log("clear marks")
              return
            }
          }
          if url == second {
            let host = current
            guard
              let doc = host.nodes.values.first(where: {
                $0.kind == "text-field" && $0["value"] == text
              }),
              let index = doc.id.dropFirst(4).split(separator: "-").first,
              let fonts = host.nodes["do\(index)-fonts-m"]
            else {
              log("font menu")
              return
            }
            host.control(fonts, 0)
            let target = "fonts\(index)"
            guard await waitFor({ host.modal?.id == target }), let dialog = host.nodes[target]
            else {
              log("font dialog")
              return
            }
            var choice = FontChoice(dialog)
            choice.family = "Georgia"
            choice.size = 18
            choice.send(to: dialog, via: host)
            guard
              await waitFor({
                host.nodes[doc.id]?["font-family"].contains("Georgia") == true
                  && host.nodes[doc.id]?["text-class"].contains("18px") == true
              })
            else {
              log("font change " + (host.nodes[doc.id]?["font-family"] ?? ""))
              return
            }
            host.event(dialog, "close")
            guard await waitFor({ host.modal == nil }),
              let settings = host.nodes["do\(index)-settings-m"]
            else {
              log("close font dialog")
              return
            }
            try? await Task.sleep(for: .milliseconds(450))
            host.control(settings, 0)
            guard await waitFor({ host.nodes["preference-in-font-family"] != nil }),
              let well = host.nodes["preference-in-font-family"],
              let prefs = host.nodes["preferences"]
            else {
              log("font well")
              return
            }
            try? await Task.sleep(for: .milliseconds(650))
            if let window = sceneWindow {
              let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
                window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
              }
              try? picture.pngData()?.write(
                to: result.deletingLastPathComponent().appendingPathComponent("byo-fonts.png"))
            }
            choice.family = "monospace"
            choice.size = 16
            choice.send(to: well, via: host)
            guard
              await waitFor({
                host.nodes[doc.id]?["text-class"].contains("font-mono text-[16px]") == true
              })
            else {
              log("font well update")
              return
            }
            host.event(prefs, "close")
            guard await waitFor({ host.nodes["preferences"] == nil }) else {
              log("close settings")
              return
            }
          }
          guard explorer.handleOpen(url.path)["error"] != nil else {
            log("reused grant")
            return
          }
        }
        let imported = temp.appendingPathComponent("File #3 🍏.txt")
        try "Green Apple".write(to: imported, atomically: true, encoding: .utf8)
        guard !receiveDocument(temp),
          !receiveDocument(URL(string: "https://example.invalid/sample.txt")!),
          Handlers.registered["public.plain-text"]?.contains("text/plain") == true,
          receiveDocument(imported), current.documentError == nil,
          await waitFor({
            self.current.nodes.values.contains {
              $0.kind == "text-field" && $0["value"] == "Green Apple"
            }
          })
        else {
          log("system document \(current.name) \(current.issue) \(current.documentError ?? "")")
          return
        }
        let dropped = temp.appendingPathComponent("Red #3 🍎.txt")
        try "Apple".write(to: dropped, atomically: true, encoding: .utf8)
        var target = current.nodes.values.first {
          $0.kind == "text-field" && $0["value"] == "Green Apple"
        }
        while let node = target, !node["events"].contains("dragover") {
          target = node.parent.flatMap { current.nodes[$0] }
        }
        guard let body = target else {
          log("no drop target")
          return
        }
        guard current.receiveDrop([.text("not a file")], at: .zero, on: body),
          await waitFor({ self.current.files.drops.isEmpty }),
          self.current.nodes.values.contains(where: {
            $0.kind == "text-field" && $0["value"] == "Green Apple"
          })
        else {
          log("Editor refused text drop incorrectly")
          return
        }
        guard current.dropFiles([dropped], at: .zero, on: body) else {
          log("drop grant")
          return
        }
        guard
          await waitFor({
            self.current.files.drops.isEmpty
              && self.current.nodes.values.contains {
                $0.kind == "text-field" && $0["value"] == "Apple"
              }
          })
        else {
          let fields = current.nodes.values.filter { $0.kind == "text-field" }.map { $0.id }
          log(
            "drop on " + body.id + " pending " + String(current.files.drops.count) + " fields "
              + fields.joined(separator: ",") + " issue " + current.issue)
          return
        }
        // Editor opens files in separate windows by default. Request a tab
        // explicitly, and wait for the controller to return its new order.
        guard await waitFor({ self.current.window?.title == dropped.lastPathComponent }),
          let original = current.windowTabs, let first = current.activeTab(original)
        else {
          log("document window " + (current.window?.title ?? "missing"))
          return
        }
        let before = current.tabs(original).count
        current.event(original, "new")
        guard
          await waitFor({
            guard let group = self.current.windowTabs else { return false }
            return self.current.tabs(group).count == before + 1
              && self.current.activeTab(group)?.id != first.id
          }), let group = current.windowTabs
        else {
          log("document tabs")
          return
        }
        current.selectTab(group, first)
        guard await waitFor({ self.current.windowTabs?["active"] == first.id }),
          let live = current.windowTabs
        else {
          log("select tab")
          return
        }
        current.moveTab(live, first, to: 1)
        guard
          await waitFor({
            guard let group = self.current.windowTabs else { return false }
            return self.current.tabs(group).firstIndex(where: { $0.id == first.id }) == 1
          })
        else {
          log("reorder tabs")
          return
        }
        guard try await viewerNavigation(temp) else { return }
        open("calculator")
      } catch {
        log("document fixture failed")
        return
      }
      let pane = Host()
      pane.channel = Channel()
      pane.name = "scroll-check"
      pane.apply(
        Data(
          "\u{1b}_B+app-window w { +scroll-view pane class=\"w-full h-full\" direction=both events=scroll { +view paper width=2500 height=2500 } }\n\u{1b}\\"
            .utf8))
      current = pane
      guard await waitFor({ pane.scrollOffsets["pane"] != nil }) else {
        log("scroll startup")
        return
      }
      for (message, y) in [
        ("@scroll-view pane scroll-x=100 scroll-y=150", 150.0),
        (".scroll-to pane x=100 y=320", 320.0), (".scroll-by pane dy=-40", 280.0),
      ] {
        pane.apply(Data("\u{1b}_B\(message)\n\u{1b}\\".utf8))
        guard
          await waitFor({
            let actual = pane.scrollOffsets["pane"] ?? .zero
            return abs(actual.x - 100) < 1 && abs(actual.y - y) < 1
          })
        else {
          log("scroll position " + message + " " + String(describing: pane.scrollOffsets))
          return
        }
      }
      if let issue = await checkTable() {
        log(issue)
        return
      }
      current.message(["target": "host:window-calculator", "kind": "activate"])
      guard current.name == "calculator", current.nodes["result"]?["content"] == "42" else {
        log("window activation")
        return
      }
      // Launch the controller offscreen, without attaching the WKWebView
      // that would load the sample URL.
      guard environment["XDG_DATA_HOME"] != nil else {
        log("missing test profile")
        return
      }
      let sites = SiteLibrary()
      let sampleURL = "https://example.invalid/start"
      guard let siteID = try? sites.install(sampleURL, name: "Sample"),
        SiteLibrary().sites.contains(where: { $0.id == siteID })
      else {
        log("site installation")
        return
      }
      let installed = Host()
      installed.start("web-app", arguments: [siteID])
      guard
        await waitFor({
          installed.nodes.values.contains(where: {
            $0.kind == "web-view" && $0["url"] == sampleURL
              && $0["scope"] == "https://example.invalid/"
          })
        })
      else {
        log("site controller " + installed.issue)
        return
      }
      let document = WebDocument(restricted: true, ephemeral: false)
      let sample = Node([
        "id": "sample", "kind": "web-view",
        "props": [
          "untrusted": true,
          "html":
            "<p>café 界</p><img src='https://example.invalid/pixel'><script>document.title='unexpected'</script>",
        ],
      ])
      document.load(sample, host: current)
      guard await waitFor({ document.finished }), document.blocked == 1,
        !document.web.configuration.websiteDataStore.isPersistent,
        !document.web.configuration.defaultWebpagePreferences.allowsContentJavaScript,
        let body = try? await document.web.evaluateJavaScript("document.body.innerText") as? String,
        body.contains("café 界")
      else {
        log("web document finished=\(document.finished) blocked=\(document.blocked)")
        return
      }
      let local = FileManager.default.temporaryDirectory.appendingPathComponent(
        "browser sample.html")
      do {
        try
          "<title>Local sample</title><p>café</p><a download='sample.bin' href='data:application/octet-stream;base64,QllP'>Save</a>"
          .write(
            to: local, atomically: true, encoding: .utf8)
      } catch {
        log("local browser fixture")
        return
      }
      defer { try? FileManager.default.removeItem(at: local) }
      open("browser", document: local)
      guard let browser = current.browser, await waitFor({ browser.web.title == "Local sample" }),
        browser.web.url?.isFileURL == true, browser.recent.isEmpty
      else {
        log("browser file")
        return
      }
      do {
        _ = try await browser.web.evaluateJavaScript("document.querySelector('a').click()")
        guard await waitFor({ browser.transfers.items.first?.name == "sample.bin" }),
          let transfer = browser.transfers.items.first
        else {
          log("download offer")
          return
        }
        transfer.accept()
        guard await waitFor({ transfer.ready != nil }), let file = transfer.ready,
          try Data(contentsOf: file) == Data("BYO".utf8)
        else {
          log("download payload")
          return
        }
        transfer.clear()
        guard !FileManager.default.fileExists(atPath: file.path) else {
          log("download cleanup")
          return
        }
      } catch {
        log("download fixture")
        return
      }
      let original = browser.web
      browser.add(privateTab: true)
      guard browser.isPrivate else {
        log("private browsing")
        return
      }
      browser.close()
      browser.places("bookmark", url: "https://example.invalid/", title: "Example")
      open("calculator")
      open("browser")
      guard current.browser?.web === original, browser.marks.first?.last == "Example" else {
        log("browser session")
        return
      }
      browser.places("bookmark", url: "https://example.invalid/")
      if let issue = await checkTerminalKeys() {
        log(issue)
        return
      }
      guard let tty = current.nodes.values.first(where: { $0.kind == "tty" }),
        let input = terminalInput(in: current.presenter()?.view.window, for: tty.id)
      else {
        log("terminal responder")
        return
      }
      current.testClipboard = "iOS"
      input.insertText("hello from x")
      input.deleteBackward()
      input.paste(nil)
      guard
        await waitFor({ self.current.terminal[tty.id]?.plain.contains("hello from iOS") == true })
      else {
        log("terminal paste " + (current.terminal[tty.id]?.plain ?? ""))
        return
      }
      input.insertText("\n")
      input.resignFirstResponder()
      guard
        await waitFor({
          self.current.terminal[tty.id]?.plain.contains("Received  hello from iOS") == true
        })
      else {
        log("terminal input")
        return
      }
      current.updateTerminal(tty, "select", ["by": "all"])
      guard let selected = current.terminalRequest(tty.id, "selection")["text"] as? String,
        selected.contains("café 界") && selected.contains("hello from iOS")
      else {
        log("terminal selection")
        return
      }
      input.copy(nil)
      guard await waitFor({ self.current.testClipboard == selected })
      else {
        log("terminal copy")
        return
      }
      current.updateTerminal(tty, "select", ["by": "none"])
      current.ttyInput(tty, "keydown", ["key": "\\", "mod-meta": true, "mod-shift": true])
      guard await waitFor({ self.current.tabOverview != nil }), let group = current.windowTabs
      else {
        log("terminal overview")
        return
      }
      try? await Task.sleep(for: .milliseconds(500))
      current.presentTabs(group, false)
      if UIDevice.current.userInterfaceIdiom == .pad {
        guard UIApplication.shared.supportsMultipleScenes, let main = sceneWindow,
          let firstScene = main.windowScene
        else {
          log("multiple scenes unsupported")
          return
        }
        let terminal = current
        log("opening-window")
        separate("calculator")
        guard await waitFor({ self.owner(of: "calculator") != nil }),
          let other = owner(of: "calculator"), other !== self, let second = other.sceneWindow,
          let secondScene = second.windowScene, firstScene !== secondScene,
          other.current.nodes["result"]?["content"] == "42", current === terminal
        else {
          log("iPad independent windows")
          return
        }
        guard
          await waitFor({
            other.current.presenter()?.view.window === second
              && self.current.presenter()?.view.window === main
              && secondScene.activationState == .foregroundActive
          })
        else {
          log("iPad scene presenters")
          return
        }
        log("checking-window")
        let calculator = other.current
        try? await Task.sleep(for: .milliseconds(750))
        let image = UIGraphicsImageRenderer(bounds: second.bounds).image { _ in
          second.drawHierarchy(in: second.bounds, afterScreenUpdates: true)
        }
        try? image.pngData()?.write(
          to: result.deletingLastPathComponent().appendingPathComponent("byo-second-window.png"))
        calculator.choose([:]) { _ in }
        guard await waitFor({ calculator.presenter() is UIDocumentPickerViewController }),
          let picker = calculator.presenter() as? UIDocumentPickerViewController,
          picker.view.window === second, current.presenter()?.view.window === main
        else {
          log("iPad document picker")
          return
        }
        try? await Task.sleep(for: .milliseconds(500))
        picker.dismiss(animated: false)
        calculator.files.documentPickerWasCancelled(picker)
        guard await waitFor({ calculator.presenter() === second.rootViewController }) else {
          log("iPad dismiss picker")
          return
        }

        other.open("character-map")
        guard
          await waitFor({
            other.current.name == "character-map"
              && other.current.presenter()?.view.window === second
          }),
          current === terminal, calculator.presenter() == nil
        else {
          log("iPad selection isolation")
          return
        }
        other.open("calculator")
        guard other.current === calculator, current === terminal else {
          log("iPad reuse")
          return
        }
        try? await Task.sleep(for: .milliseconds(700))
        log("reactivating")
        let firstID = firstScene.session.persistentIdentifier
        let found = other.owner(of: "terminal") === self
        other.open("terminal")
        guard
          await waitFor({ firstScene.activationState == .foregroundActive && main.isKeyWindow }),
          current === terminal, other.current === calculator
        else {
          log(
            "iPad reactivation found=\(found) state=\(firstScene.activationState.rawValue) key=\(main.isKeyWindow) app=\(other.current.name) sessions=\(UIApplication.shared.openSessions.count) matches=\(self.sceneWindow?.windowScene?.session.persistentIdentifier == firstID) error=\(other.current.issue)"
          )
          return
        }
        log("closing-window")
        // A background session may stay registered until the OS reclaims it.
        // Close the foreground window, as the user would from its menu.
        open("calculator")
        guard
          await waitFor({ secondScene.activationState == .foregroundActive && second.isKeyWindow }),
          current === terminal, other.current === calculator, let close = other.closeWindow
        else {
          log("iPad second activation")
          return
        }
        try? await Task.sleep(for: .milliseconds(800))
        let closingID = secondScene.session.persistentIdentifier
        let background = UIApplication.shared.beginBackgroundTask(withName: "Window lifecycle test")
        defer { if background != .invalid { UIApplication.shared.endBackgroundTask(background) } }
        close()
        guard
          await waitFor({
            !UIApplication.shared.openSessions.contains(where: {
              $0.persistentIdentifier == closingID
            }) && self.owner(of: "calculator") == nil
          })
        else {
          log(
            "iPad closing window: state \(secondScene.activationState.rawValue) sessions \(UIApplication.shared.openSessions.count)"
          )
          return
        }
        activate(self)
        guard await waitFor({ firstScene.activationState == .foregroundActive }) else {
          log("iPad return to first window")
          return
        }
        open("calculator")
        guard current === calculator, current.nodes["result"]?["content"] == "42" else {
          log("iPad moving controller")
          return
        }
        open("terminal")
      }
      log("passed")
    }
  }
#endif
