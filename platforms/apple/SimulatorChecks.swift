#if targetEnvironment(simulator)
  import SwiftUI
  import WebKit

  /// Checks for iPhone and iPad, each in the app that it is about
  @MainActor extension Library {
    fileprivate func waitFor(_ predicate: () -> Bool) async -> Bool {
      for _ in 0..<150 {
        if predicate() { return true }
        try? await Task.sleep(for: .milliseconds(100))
      }
      return false
    }
    fileprivate func save(_ name: String) {
      guard let window = sceneWindow else { return }
      let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
        window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
      }
      try? image.pngData()?.write(
        to: FileManager.default.temporaryDirectory.appendingPathComponent(name))
    }
    func checkUnits() async -> String? {
      if let failure = TextChecks.run() ?? DocumentChecks.routes() ?? DocumentChecks.orientation() {
        return failure
      }
      let ranges = ListSelection.decode("0-3 8 10-200", count: 13)
      guard ListSelection.encode(ranges) == "0-3 8 10-12",
        ListSelection.decode("all", count: 3) == [0, 1, 2]
      else {
        return "table selection"
      }
      let layout = Host()
      layout.nodes["size"] = Node([
        "id": "size", "kind": "view", "props": ["class": "h-4 phone:h-9 w-14 phone:w-16"],
      ])
      layout.phone = true
      guard layout.nodes["size"]?.length("height") == 36,
        layout.nodes["size"]?.length("width") == 64
      else {
        return "compact class overrides"
      }
      layout.phone = false
      guard layout.nodes["size"]?.length("height") == 16,
        layout.nodes["size"]?.length("width") == 56
      else {
        return "regular class restoration"
      }
      let pane = Host()
      pane.channel = Channel()
      pane.name = "scroll-check"
      pane.apply(
        Data(
          "\u{1b}_B+app-window w { +scroll-view pane class=\"w-full h-full\" direction=both events=scroll { +view paper width=2500 height=2500 } }\n\u{1b}\\"
            .utf8))
      let previous = current
      current = pane
      defer { current = previous }
      guard await waitFor({ pane.scrollOffsets["pane"] != nil }) else {
        return "scroll startup"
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
          return "scroll position " + message + " " + String(describing: pane.scrollOffsets)
        }
      }
      return nil
    }
    func checkCalculator() async -> String? {
      let result = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
      open("calculator")
      guard await waitFor({ self.current.nodes["key-6"] != nil }) else {
        return "calculator did not start"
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
        return issue
      }
      for key in ["clear", "6", "multiply", "7", "equals"] {
        guard let button = current.nodes["key-" + key] else {
          return "missing key " + key
        }
        current.control(button, 0)
      }
      guard await waitFor({ self.current.nodes["result"]?["content"] == "42" }) else {
        return "calculator result"
      }
      guard let mode = current.nodes["mode"] else {
        return "calculator mode"
      }
      current.control(mode, 3, "programmer")
      guard await waitFor({ self.current.nodes["bit-0"] != nil }),
        let base = current.nodes["base-hex"], let bit = current.nodes["bit-0"]
      else {
        return "calculator programmer"
      }
      current.event(base, "pointerdown", ["button": "0"])
      current.event(bit, "pointerdown", ["button": "0"])
      guard await waitFor({ self.current.nodes["result"]?["content"] == "2B" }) else {
        return "calculator bit " + (current.nodes["result"]?["content"] ?? "")
      }
      current.control(mode, 3, "regular")
      guard await waitFor({ self.current.nodes["mode"]?["value"] == "regular" }),
        let history = current.nodes["do-tape"]
      else {
        return "calculator regular"
      }
      current.control(history, 0)
      guard
        await waitFor({
          self.current.nodes.values.contains {
            $0.id.hasPrefix("item-") && $0.id.hasSuffix("-r") && $0["content"] == "42"
          }
        }), let tape = current.nodes["tape"]
      else {
        return "calculator history"
      }
      current.event(tape, "open", ["index": "0"])
      guard await waitFor({ self.current.nodes["result"]?["content"] == "42" }) else {
        return "calculator history reuse " + (current.nodes["result"]?["content"] ?? "")
      }
      return nil
    }
    func checkTrails() async -> String? {
      open("trails")
      guard await waitFor({ self.current.nodes["cove"] != nil }), let cove = current.nodes["cove"]
      else {
        return "missing trail"
      }
      current.control(cove, 0)
      guard await waitFor({ self.current.nodes["trails"]?["route"] == "/cove" }),
        let nav = current.nodes["trails"]
      else {
        return "navigate"
      }
      current.control(nav, 5)
      guard await waitFor({ self.current.nodes["trails"]?["route"] == "/" }) else {
        return "back"
      }
      return nil
    }
    func checkCharacterSearch() async -> String? {
      open("character-map")
      guard await waitFor({ self.current.nodes["find"] != nil }), let field = current.nodes["find"]
      else {
        return "missing search"
      }
      current.control(field, 2, "euro")
      guard
        await waitFor({
          self.current.nodes.values.contains {
            $0["content"].contains("euro") || $0["label"].contains("Euro Sign")
          }
        })
      else {
        return "character search"
      }
      return nil
    }
    func checkSidebars() async -> String? {
      open("preferences")
      if let failure = await SourceChecks.preferences(current) {
        return failure
      }
      try? await Task.sleep(for: .milliseconds(650))
      if let window = sceneWindow {
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
          window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        try? image.pngData()?.write(
          to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-sidebar.png"))
      }
      return nil
    }
    func checkCanvas() async -> String? {
      open("paint")
      guard await waitFor({ self.current.images.buffers["pixels1"] != nil }),
        let paper = current.nodes["paper1"], let initial = current.images.buffers["pixels1"]
      else {
        return "canvas missing"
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
        return "canvas frame"
      }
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
          return "horizontal palette " + String(describing: current.testScroll["colors1"])
        }
        current.message([
          "target": "colors1", "kind": "scroll-to", "props": ["x": String(Int(width))],
        ])
        guard await waitFor({ (self.current.scrollOffsets["colors1"]?.x ?? 0) > 0 }) else {
          return "scroll palette"
        }
      }
      return nil
    }
    func checkEditor() async -> String? {
      let result = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
      let temp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: temp) }
      do {
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        let first = temp.appendingPathComponent("Orchard 🍐.txt")
        let second = temp.appendingPathComponent("More fruit.txt")
        try "Pears and plums\n🍏 Pears and apples".write(
          to: first, atomically: true, encoding: .utf8)
        try "Apricots".write(to: second, atomically: true, encoding: .utf8)
        for (url, text) in [(first, "Pears and plums\n🍏 Pears and apples"), (second, "Apricots")] {
          open("editor", document: url)
          guard
            await waitFor({
              self.current.nodes.values.contains { $0.kind == "text-field" && $0["value"] == text }
            })
          else { return "document " + text + " " + current.issue }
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
              return "editor surface"
            }
            func action(_ verb: String) -> Node? { host.nodes["do\(index)-\(verb)"] }
            try? await Task.sleep(for: .milliseconds(500))
            editor.command("select", ["from": "0", "to": "5"])
            editor.selectionChanged()
            try? await Task.sleep(for: .milliseconds(250))
            guard let show = action("replace-m") else {
              return "replace menu"
            }
            host.control(show, 0)
            guard
              await waitFor({
                host.nodes["with\(index)"] != nil && host.editors[doc.id]?.marked.count == 2
              }),
              let field = host.nodes["with\(index)"]
            else {
              return "find results " + String(describing: editor.marked) + " "
                + (host.nodes["find\(index)"]?.initialText ?? "missing")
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
              return "editor recreated"
            }
            host.control(field, 2, "Figs")
            try? await Task.sleep(for: .milliseconds(200))
            guard let all = action("replace-all") else {
              return "replace button"
            }
            host.control(all, 0)
            guard
              await waitFor({
                editor.storage?.string == text.replacingOccurrences(of: "Pears", with: "Figs")
                  && editor.marked.isEmpty
              })
            else {
              return "replace results " + (editor.storage?.string ?? "missing") + " "
                + String(describing: editor.marked) + " "
                + (host.nodes["found\(index)"]?.title ?? "missing") + " "
                + String(all.has("disabled"))
            }
            if let undo = action("undo") {
              host.control(undo, 0)
            } else {
              host.message(["kind": "undo", "target": doc.id])
            }
            guard await waitFor({ editor.storage?.string == text && editor.marked.count == 2 }),
              let done = action("find-end")
            else {
              return "undo search " + (editor.storage?.string ?? "missing")
            }
            host.control(done, 0)
            guard await waitFor({ editor.marked.isEmpty }) else {
              return "clear marks"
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
              return "font menu"
            }
            host.control(fonts, 0)
            let target = "fonts\(index)"
            guard await waitFor({ host.modal?.id == target }), let dialog = host.nodes[target]
            else {
              return "font dialog"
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
              return "font change " + (host.nodes[doc.id]?["font-family"] ?? "")
            }
            host.event(dialog, "close")
            guard await waitFor({ host.modal == nil }),
              let settings = host.nodes["do\(index)-settings-m"]
            else {
              return "close font dialog"
            }
            try? await Task.sleep(for: .milliseconds(450))
            host.control(settings, 0)
            guard await waitFor({ host.nodes["preference-in-font-family"] != nil }),
              let well = host.nodes["preference-in-font-family"],
              let prefs = host.nodes["preferences"]
            else {
              return "font well"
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
              return "font well update"
            }
            host.event(prefs, "close")
            guard await waitFor({ host.nodes["preferences"] == nil }) else {
              return "close settings"
            }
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
          return "system document \(current.name) \(current.issue) \(current.documentError ?? "")"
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
          return "no drop target"
        }
        guard current.receiveDrop([.text("not a file")], at: .zero, on: body),
          await waitFor({ self.current.files.drops.isEmpty }),
          self.current.nodes.values.contains(where: {
            $0.kind == "text-field" && $0["value"] == "Green Apple"
          })
        else {
          return "Editor refused text drop incorrectly"
        }
        guard current.dropFiles([dropped], at: .zero, on: body) else {
          return "drop grant"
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
          return "drop on " + body.id + " pending " + String(current.files.drops.count) + " fields "
            + fields.joined(separator: ",") + " issue " + current.issue
        }
        // Editor opens files in separate windows by default. Request a tab
        // explicitly, and wait for the controller to return its new order.
        guard await waitFor({ self.current.window?.title == dropped.lastPathComponent }),
          let original = current.windowTabs, let first = current.activeTab(original)
        else {
          return "document window " + (current.window?.title ?? "missing")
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
          return "document tabs"
        }
        current.selectTab(group, first)
        guard await waitFor({ self.current.windowTabs?["active"] == first.id }),
          let live = current.windowTabs
        else {
          return "select tab"
        }
        current.moveTab(live, first, to: 1)
        guard
          await waitFor({
            guard let group = self.current.windowTabs else { return false }
            return self.current.tabs(group).firstIndex(where: { $0.id == first.id }) == 1
          })
        else {
          return "reorder tabs"
        }
      } catch { return "document fixture failed" }
      return nil
    }
    func checkViewer() async -> String? {
      let temp = FileManager.default.temporaryDirectory
      do {

        let png = temp.appendingPathComponent("Orchard #1.png")
        try PictureFile.encode(DocumentChecks.sample(), format: "png")?.write(to: png)
        guard receiveDocument(png), current.name == "viewer",
          await waitFor({
            self.current.document?["note"].contains("320 × 160") == true
          }), let turn = current.nodes["do1-right"]
        else {
          return "image load " + (current.document?["note"] ?? current.issue)
        }
        current.control(turn, 0)
        guard
          await waitFor({
            self.current.nodes.values.contains { $0.kind == "file-preview" && $0["turn"] == "90" }
          })
        else {
          return "image rotate"
        }
        let pdf = temp.appendingPathComponent("Two pages.pdf")
        try DocumentChecks.pdf(pdf)
        guard receiveDocument(pdf), current.name == "viewer",
          await waitFor({
            self.current.document?["note"].contains("Page 1 of 2") == true
          })
        else {
          return "PDF load " + (current.document?["note"] ?? current.issue)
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
          return
            "PDF stage range=\(range) offset=\(offset) pending=\(pending) stable=\(stableSamples) page=\(page) next=\(next)"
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
          return "PDF scroll request identity"
        }
        let drained = await waitFor({ repeated && viewer.pendingScroll["stage2"] == nil })
        observer.cancel()
        guard drained else {
          return "PDF duplicate origin pending, repeated=\(repeated)"
        }
        current.control(next, 0)
        guard await waitFor({ self.current.document?["note"].contains("Page 2 of 2") == true })
        else {
          return "PDF scroll " + (current.document?["note"] ?? "") + " "
            + String(describing: current.scrollOffsets["stage2"])
            + String(describing: current.testScroll["stage2"])
        }
        if let window = sceneWindow {
          try? await Task.sleep(for: .milliseconds(450))
          let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
          }
          try? picture.pngData()?.write(
            to: temp.appendingPathComponent("byo-viewer.png"))
        }
      } catch { return "viewer fixture" }
      return nil
    }
    func checkUntrusted() async -> String? {
      // Launch the controller offscreen, without attaching the WKWebView
      // that would load the sample URL.
      guard environment["XDG_DATA_HOME"] != nil else {
        return "missing test profile"
      }
      let sites = SiteLibrary()
      let sampleURL = "https://example.invalid/start"
      guard let siteID = try? sites.install(sampleURL, name: "Sample"),
        SiteLibrary().sites.contains(where: { $0.id == siteID })
      else {
        return "site installation"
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
        return "site controller " + installed.issue
      }
      open("mail")
      guard await waitFor({ self.current.window != nil }) else { return "Mail " + current.issue }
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
        return "web document finished=\(document.finished) blocked=\(document.blocked)"
      }
      return nil
    }
    func checkBrowserFile() async -> String? {
      let local = FileManager.default.temporaryDirectory.appendingPathComponent(
        "browser sample.html")
      do {
        try
          "<title>Local sample</title><p>café</p><a download='sample.bin' href='data:application/octet-stream;base64,QllP'>Save</a>"
          .write(
            to: local, atomically: true, encoding: .utf8)
      } catch {
        return "local browser fixture"
      }
      defer { try? FileManager.default.removeItem(at: local) }
      open("browser", document: local)
      guard let browser = current.browser, await waitFor({ browser.web.title == "Local sample" }),
        browser.web.url?.isFileURL == true, browser.recent.isEmpty
      else {
        return "browser file"
      }
      do {
        _ = try await browser.web.evaluateJavaScript("document.querySelector('a').click()")
        guard await waitFor({ browser.transfers.items.first?.name == "sample.bin" }),
          let transfer = browser.transfers.items.first
        else {
          return "download offer"
        }
        transfer.accept()
        guard await waitFor({ transfer.ready != nil }), let file = transfer.ready,
          try Data(contentsOf: file) == Data("BYO".utf8)
        else {
          return "download payload"
        }
        transfer.clear()
        guard !FileManager.default.fileExists(atPath: file.path) else {
          return "download cleanup"
        }
      } catch {
        return "download fixture"
      }
      let original = browser.web
      browser.add(privateTab: true)
      guard browser.isPrivate else {
        return "private browsing"
      }
      browser.close()
      browser.places("bookmark", url: "https://example.invalid/", title: "Example")
      guard browser.web === original, browser.marks.first?.last == "Example" else {
        return "browser session"
      }
      browser.places("bookmark", url: "https://example.invalid/")
      return nil
    }
    func checkTerminalInput() async -> String? {
      guard let tty = current.nodes.values.first(where: { $0.kind == "tty" }),
        let input = terminalInput(in: current.presenter()?.view.window, for: tty.id)
      else {
        return "terminal responder"
      }
      current.testClipboard = "iOS"
      input.insertText("hello from x")
      input.deleteBackward()
      input.paste(nil)
      guard
        await waitFor({ self.current.terminal[tty.id]?.plain.contains("hello from iOS") == true })
      else {
        return "terminal paste " + (current.terminal[tty.id]?.plain ?? "")
      }
      input.insertText("\n")
      input.resignFirstResponder()
      guard
        await waitFor({
          self.current.terminal[tty.id]?.plain.contains("Received  hello from iOS") == true
        })
      else {
        return "terminal input"
      }
      current.updateTerminal(tty, "select", ["by": "all"])
      guard let selected = current.terminalRequest(tty.id, "selection")["text"] as? String,
        selected.contains("café 界") && selected.contains("hello from iOS")
      else {
        return "terminal selection"
      }
      input.copy(nil)
      guard await waitFor({ self.current.testClipboard == selected })
      else {
        return "terminal copy"
      }
      current.updateTerminal(tty, "select", ["by": "none"])
      current.ttyInput(tty, "keydown", ["key": "\\", "mod-meta": true, "mod-shift": true])
      guard await waitFor({ self.current.tabOverview != nil }), let group = current.windowTabs
      else {
        return "terminal overview"
      }
      try? await Task.sleep(for: .milliseconds(500))
      current.presentTabs(group, false)
      return nil
    }
  }
#endif
