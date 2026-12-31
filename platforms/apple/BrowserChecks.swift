#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import WebKit

  @MainActor extension Library {
    func checkBrowser() async -> String? {
      guard let data = environment["XDG_DATA_HOME"], environment["BYO_BROWSER_TEST"] == "1"
      else { return "browser isolation" }
      let file = URL(fileURLWithPath: data).appendingPathComponent("byo-os/browser/open.jsonl")
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      guard await wait({ BrowserPreferences.shared.ready }) else { return "browser preferences" }
      if let port = environment["BYO_SITE_PORT"].flatMap(UInt16.init) {
        return await checkSite(port)
      }
      let first = Browsing(arguments: [])
      let local = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString + ".html")
      defer { try? FileManager.default.removeItem(at: local) }
      do {
        try "<title>Index</title><a href='#fruit'>Fruit</a><p id='fruit'>Pear</p>".write(
          to: local, atomically: true, encoding: .utf8)
        first.openFile(local)
        guard await wait({ first.web.title == "Index" && !first.web.isLoading }) else {
          return "local page"
        }
        _ = try await first.web.evaluateJavaScript("document.querySelector('a').click()")
        guard await wait({ first.web.url?.fragment == "fruit" && first.web.canGoBack }) else {
          return "follow link"
        }
        first.web.goBack()
        guard await wait({ first.web.url?.fragment == nil && first.web.canGoForward }) else {
          return "back"
        }
        first.web.goForward()
        guard await wait({ first.web.url?.fragment == "fruit" }), first.recent.isEmpty,
          first.web.snapshot == nil
        else { return "forward" }
      } catch { return "local navigation " + error.localizedDescription }

      func fixture(_ name: String) async -> Bool {
        let page = first.web
        // The test HTML is supplied in memory. Port 1 is blocked by WebKit.
        let base = URL(string: "https://127.0.0.1:1/" + name)!
        page.loadHTMLString("<title>" + name + "</title><p>" + name + "</p>", baseURL: base)
        return await wait {
          page.title == name && !page.isLoading && page.url == base
            && (first.isPrivate || first.recent.contains { $0.first == base.absoluteString })
        }
      }
      guard await fixture("Garden") else {
        return "first page " + (first.web.url?.absoluteString ?? "-")
      }
      do { _ = try await first.web.evaluateJavaScript("document.title = 'Garden journal'") } catch {
        return "title update"
      }
      guard await wait({ first.recent.first?.last == "Garden journal" }) else {
        return "history title"
      }
      first.add()
      guard await fixture("Orchard") else { return "second page" }
      first.pin()
      guard first.active == 0, first.web.pinned, first.web.title == "Orchard" else { return "pin" }
      first.add(privateTab: true)
      guard await fixture("Private"), first.web.snapshot == nil else { return "private page" }
      first.close()
      guard first.closed.isEmpty, first.recent.count == 2,
        let saved = try? String(contentsOf: file, encoding: .utf8), !saved.contains("Private"),
        SavedPage(URL(fileURLWithPath: "/tmp/local"), title: nil, pinned: false) == nil,
        SavedPage(URL(string: "https://name:secret@example.invalid/"), title: nil, pinned: false)
          == nil
      else { return "session privacy" }
      let second = Browsing(arguments: ["--private"])
      second.restorePrevious()
      guard second.tabs.count == 1, second.isPrivate,
        second.before.map(\.title) == ["Orchard", "Garden journal"]
      else { return "private launch" }
      second.add()
      second.restorePrevious()
      guard second.before.isEmpty, second.tabs.count == 3, second.active == 0, second.web.pinned,
        second.tabs.last?.deferredLoad == true, second.tabs.last?.url == nil
      else { return "background restore" }
      second.select(2)
      guard !second.web.deferredLoad, second.text.hasSuffix("/Garden") else {
        return "lazy navigation"
      }
      second.close()
      guard second.closed.last?.title == "Garden journal", !second.isPrivate, second.web.pinned
      else { return "close" }
      second.select(0)
      second.reopen()
      guard second.closed.isEmpty, second.tabs.count == 3,
        second.web.saved?.title == "Garden journal"
      else { return "reopen" }
      let deferred = BrowserPreferences()
      let typed = Browsing(arguments: [], preferences: deferred)
      typed.text = "unfinished edit"
      let automatic = Browsing(arguments: [], preferences: deferred)
      deferred.update(["start": "before", "start-page": "", "search": "Ecosia"])
      guard typed.tabs.count == 1, typed.text == "unfinished edit",
        automatic.tabs.count == 2, automatic.web.pinned, automatic.before.isEmpty,
        typed.places("address", url: "red pear") == "https://ecosia.org/search?q=red%20pear"
      else { return "startup preferences" }
      deferred.update(["start": "page", "start-page": "https://127.0.0.1:1/Home"])
      let home = Browsing(arguments: [], preferences: deferred)
      let hidden = Browsing(arguments: ["--private"], preferences: deferred)
      guard home.text.hasSuffix("/Home"), hidden.text.isEmpty, hidden.isPrivate
      else { return "home privacy" }
      open("browser")
      guard let browser = current.browser,
        browser.before.map(\.title) == ["Orchard", "Garden journal"],
        browser.before.first?.pinned == true, browser.web.url == nil, browser.recent.count == 2
      else { return "new session" }
      if let port = environment["BYO_DOWNLOAD_PORT"].flatMap(UInt16.init) {
        if let failure = await browser.checkTransfers(port) { return failure }
      }
      let page = browser.web
      page.loadHTMLString(
        """
        <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
        <title>Field Notes</title><style>body { font: -apple-system-body; margin: 2em; }</style>
        <h1>Field Notes</h1><h2>Spring</h2><p>Flowers bloomed on the pear tree in April.</p>
        <h2>Summer</h2><p>The first pear was ready in July.</p>
        <h2>Autumn</h2><p>We picked the last pear in October.</p>
        """, baseURL: nil)
      guard
        await wait({
          page.window != nil && page.title == "Field Notes" && !page.isLoading
            && page.bounds.width > 0
        })
      else { return "find page attachment" }
      try? await Task.sleep(for: .milliseconds(450))
      #if os(macOS)
        // Background Launch Services runs can have no key window. Exercise
        // the same SwiftUI commands in an AppKit menu in those runs.
        let menus: [NSMenu]
        if NSApp.isActive {
          page.window?.makeKeyAndOrderFront(nil)
          page.window?.makeFirstResponder(page)
          guard await wait({ page.window?.isKeyWindow == true }) else { return "browser focus" }
          menus = NSApp.mainMenu?.items.compactMap(\.submenu) ?? []
          print("Checking focused Browser commands")
        } else if #available(macOS 14.4, *) {
          menus = ["edit", "view"].map {
            NSHostingMenu(rootView: BrowserCommands(state: browser, section: $0))
          }
          print("Checking hosted Browser commands while AppKit is inactive")
        } else {
          menus = []
        }
        if !menus.isEmpty {
          func command(_ title: String) -> (NSMenu, Int)? {
            for menu in menus {
              menu.update()
              let index = menu.indexOfItem(withTitle: title)
              if index >= 0 { return (menu, index) }
            }
            return nil
          }
          guard await wait({ command("Find on Page") != nil && command("Zoom In") != nil }),
            let (findMenu, findIndex) = command("Find on Page"),
            let (zoomMenu, zoomIndex) = command("Zoom In"),
            findMenu.item(at: findIndex)?.keyEquivalent == "f"
          else {
            return "browser scene commands "
              + menus.flatMap { $0.items.map { $0.title + ":" + $0.keyEquivalent } }.joined(
                separator: ",")
          }
          zoomMenu.performActionForItem(at: zoomIndex)
          guard await wait({ page.pageZoom > 1 }) else { return "Zoom In menu action" }
          page.resizePage(.actual)
          findMenu.performActionForItem(at: findIndex)
        } else {
          page.findOnPage(.show)
        }
      #else
        page.findOnPage(.show)
      #endif
      #if os(macOS)
        guard let surface = page.superview as? BrowserSurface else {
          return "missing browser surface"
        }
        guard
          await wait({
            surface.isFindBarVisible && (surface.findBarView?.frame.height ?? 0) > 0
              && page.frame.height < surface.bounds.height
          })
        else {
          return
            "AppKit find bar \(surface.isFindBarVisible) \(String(describing:surface.findBarView?.frame)) page=\(page.frame) bounds=\(surface.bounds) enabled=\(surface.finder.validateAction(.showFindInterface))"
        }
        guard let bar = surface.findBarView, bar.frame.minY >= page.frame.maxY - 1,
          abs(bar.frame.width - surface.bounds.width) < 1
        else { return "find bar layout" }
        if let path = environment["BYO_CROP_CAPTURE"], !path.isEmpty, let window = page.window {
          func hasQuery(_ view: NSView) -> Bool {
            if let field = view as? NSTextField, field.isEditable && !field.stringValue.isEmpty {
              return true
            }
            return view.subviews.contains(where: hasQuery)
          }
          if !hasQuery(bar),
            let data = try? await composedImage(window).representation(using: .png, properties: [:])
          {
            try? data.write(to: URL(fileURLWithPath: path))
          }
        }
      #else
        guard let interaction = page.findInteraction,
          await wait({ interaction.isFindNavigatorVisible && interaction.activeFindSession != nil }
          ),
          let session = interaction.activeFindSession
        else { return "UIKit find navigator" }
        interaction.searchText = "pear"
        session.performSearch(query: "pear", options: nil)
        guard await wait({ session.resultCount == 3 }) else {
          return "find count \(session.resultCount)"
        }
        interaction.updateResultCount()
        let start = session.highlightedResultIndex
        page.findOnPage(.next)
        guard await wait({ session.highlightedResultIndex != start }) else { return "find next" }
        let next = session.highlightedResultIndex
        page.findOnPage(.previous)
        guard await wait({ session.highlightedResultIndex != next }) else { return "find previous" }
        interaction.updateResultCount()
      #endif
      page.resizePage(.larger)
      guard abs(page.pageZoom - 1.2) < 0.001 else { return "page zoom" }
      browser.add(privateTab: true)
      #if os(macOS)
        guard await wait({ !surface.isFindBarVisible }) else { return "find bar dismissal" }
      #else
        guard await wait({ !interaction.isFindNavigatorVisible }) else {
          return "find navigator dismissal"
        }
      #endif
      let other = browser.web
      guard other.pageZoom == 1, browser.isPrivate else { return "private zoom inheritance" }
      browser.cycleTab(1)
      guard browser.web === page, abs(page.pageZoom - 1.2) < 0.001 else { return "cycle forward" }
      browser.cycleTab(-1)
      guard browser.web === other else { return "cycle backward" }
      page.resizePage(.smaller)
      guard abs(page.pageZoom - 1) < 0.001 else { return "reduce zoom" }
      page.resizePage(.larger)
      page.resizePage(.actual)
      guard page.pageZoom == 1 else { return "actual size" }
      if let error = await checkWebMatches() { return error }
      browser.select(0)
      guard browser.before.count == 2 else { return "overview pages" }
      for saved in browser.before {
        let tab = browser.makeTab(privateTab: false)
        tab.saved = saved
        tab.deferredLoad = true
        browser.tabs.append(tab)
      }
      let orchard = browser.tabs[2]
      let journal = browser.tabs[3]
      let ordered = browser.group(privatePages: false, pinned: false)
      browser.move(ordered, from: IndexSet(integer: 2), to: 0)
      guard browser.tabs == [journal, other, page, orchard], browser.web === page,
        journal.deferredLoad && journal.url == nil
      else { return "overview move" }
      guard
        Browsing(arguments: ["--private"]).before.map({ $0.title }) == [
          "Garden journal", "Orchard",
        ]
      else { return "overview persistence" }
      browser.togglePin(orchard)
      browser.move(ordered, from: IndexSet(integer: 0), to: 2)
      guard browser.tabs.first === orchard, browser.web === page,
        browser.group(privatePages: true, pinned: false) == [other],
        browser.group(privatePages: false, pinned: true) == [orchard],
        orchard.deferredLoad, orchard.url == nil
      else { return "overview pin" }
      let discarded = browser.makeTab(privateTab: true)
      browser.tabs.append(discarded)
      let previousClosed = browser.closed.count
      let privateGroup = browser.group(privatePages: true, pinned: false)
      browser.move(privateGroup, from: IndexSet(integer: 1), to: 0)
      guard browser.group(privatePages: true, pinned: false) == [discarded, other],
        browser.web === page
      else { return "private reorder" }
      browser.closeTab(discarded)
      guard browser.web === page, browser.closed.count == previousClosed,
        !browser.tabs.contains(discarded)
      else { return "overview private close" }
      browser.showTabs = true
      #if os(macOS)
        guard await wait({ self.current.desktopWindow?.attachedSheet != nil }),
          let sheet = current.desktopWindow?.attachedSheet
        else { return "tabs sheet" }
        try? await Task.sleep(for: .milliseconds(600))
        if let path = environment["BYO_CROP_CAPTURE"], !path.isEmpty {
          guard
            let data = try? windowImage(sheet, background: .windowBackgroundColor).representation(
              using: .png, properties: [:])
          else { return "tab capture" }
          do { try data.write(to: URL(fileURLWithPath: path)) } catch { return "tab capture write" }
        }
      #else
        guard await wait({ self.sceneWindow?.rootViewController?.presentedViewController != nil })
        else {
          return "tabs sheet"
        }
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .milliseconds(650))
          let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
            "byo-smoke.txt")
          try? "preview".write(to: signal, atomically: true, encoding: .utf8)
          guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
          else { return "tab capture" }
        }
      #endif
      browser.showTabs = false
      browser.closeTab(journal)
      guard browser.web === page, browser.closed.last?.title == "Garden journal",
        orchard.deferredLoad, orchard.url == nil
      else { return "overview inactive close" }
      browser.closeTab(orchard)
      browser.closeTab(page)
      guard !browser.isPrivate, browser.web !== page, browser.tabs.contains(other),
        browser.web.url == nil
      else { return "private tab exposed on close" }
      browser.closeTab(other)
      let blank = browser.web
      browser.close()
      guard browser.tabs.count == 1, browser.web !== blank, !browser.isPrivate else {
        return "close last tab"
      }
      try? await Task.sleep(for: .milliseconds(700))
      return nil
    }
    private func checkWebMatches() async -> String? {
      let host = Host()
      let wire = Channel()
      host.channel = wire
      let fixture =
        #"+web-view sample html="<p>Pear <span hidden>Pear</span>Tree</p><p>PEAR</p><p>One <b>pear</b></p>""#
      host.apply(Data("\u{1b}_B\(fixture)\n\u{1b}\\".utf8))
      guard let node = host.nodes["sample"] else { return "web search fixture" }
      let document = WebDocument(restricted: false, ephemeral: true)
      host.webDocuments[node.id] = document
      document.web.frame = CGRect(x: 0, y: 0, width: 340, height: 300)
      #if os(macOS)
        guard let root = current.desktopWindow?.contentView else { return "web test window" }
      #else
        guard let root = sceneWindow else { return "web test scene" }
      #endif
      root.addSubview(document.web)
      defer { document.web.removeFromSuperview() }
      document.load(node, host: host)
      for _ in 0..<150 {
        if document.finished { break }
        try? await Task.sleep(for: .milliseconds(60))
      }
      guard document.finished else { return "web search load" }
      let file = wire.input.fileHandleForReading
      func command(_ action: String, _ text: String = "") {
        host.message(["target": "sample", "kind": action, "props": ["text": text]])
      }
      func results(_ expected: Int) async -> String {
        var events = ""
        for _ in 0..<150 {
          var fd = pollfd(fd: file.fileDescriptor, events: Int16(POLLIN), revents: 0)
          if poll(&fd, 1, 0) > 0 { events += String(decoding: file.availableData, as: UTF8.self) }
          if events.components(separatedBy: "!found").count > expected { break }
          try? await Task.sleep(for: .milliseconds(40))
        }
        return events
      }
      for (action, text, index, count) in [
        ("find", "pear", 0, 3), ("next", "", 1, 3), ("previous", "", 0, 3),
        ("previous", "", 2, 3), ("next", "", 0, 3),
      ] {
        command(action, text)
        let events = await results(1)
        guard events.contains("!found"), events.contains("at=\(index)"),
          events.contains("total=\(count)")
        else {
          return "web search \(action) \(index)/\(count) got " + events
        }
      }
      command("next")
      command("next")
      let steps = await results(2)
      let answers = steps.components(separatedBy: "!found")
      guard answers.count == 3, answers[1].contains("at=1"), answers[2].contains("at=2") else {
        return "rapid find steps " + steps
      }
      command("find", "tree")
      command("find-end")
      command("find", "missing")
      let empty = await results(1)
      guard empty.components(separatedBy: "!found").count == 2, empty.contains("at=0"),
        empty.contains("total=0")
      else { return "superseded find " + empty }
      command("find-end")
      return nil
    }
  }
#endif
