#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  @MainActor extension Library {
    func checkReaction() async -> String? {
      let host = Host()
      host.probeFrames = true
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      // Intercept all provider requests before starting the real controller.
      var requests = ""
      host.forward = { data in requests += String(decoding: data, as: UTF8.self) }
      host.start("chat")
      guard let channel = host.channel else { return "Chat startup " + host.issue }
      func feed(_ value: String) { channel.write(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8)) }
      feed(
        """
        +messages messages:all version=1 unread=0
        +conversation messages:p-ana title=Ana kind=person person=ana names=Ana unread=0 version=5 time=1798120000 last="See you at the park!" last-by=Ana
        """)
      guard await wait({ host.nodes["list"]?["count"] == "1" }), let list = host.nodes["list"]
      else {
        return "conversation list " + host.issue + " "
          + String(describing: host.nodes["list"]?.props)
      }
      #if os(macOS)
        let window = NSWindow(
          contentRect: NSRect(x: 0, y: 0, width: 960, height: 680),
          styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let surface = NSHostingView(
          rootView: Shell().environmentObject(host).environmentObject(self))
        surface.sizingOptions = []
        window.contentView = surface
        window.center()
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let existing = Set(NSApp.windows.map(ObjectIdentifier.init))
      #else
        current = host
      #endif
      host.event(list, "select", ["selected": "0"])
      guard await wait({ requests.contains("?messages ") }),
        let marker = requests.range(of: "?messages "),
        let sequence = requests[marker.upperBound...].split(separator: " ").first,
        Int(sequence) != nil
      else { return "message fetch " + requests }
      let messages = json([
        [
          "id": "d-1", "conversation": "p-ana", "time": 1_798_120_000, "by": "ana",
          "text": "See you at the park!",
        ] as Object
      ])
      feed(".messages \(sequence) messages=\(json([messages]).dropFirst().dropLast())")
      guard await wait({ (host.testFrames["bub-d-1"]?.height ?? 0) > 0 }),
        let bubble = host.nodes["bub-d-1"]
      else {
        return
          "Chat bubble \(host.issue) \(host.nodes["bub-d-1"]?.props ?? [:]) \(host.testFrames.keys.sorted().prefix(28)) \(requests)"
      }
      // The surface inside the bubble points to who has written it.
      guard let shape = host.nodes.values.first(where: { $0.classes.contains("rounded-bl-md") })
      else { return "bubble surface" }
      let corners = shape.corners
      guard corners.topLeading == 16, corners.topTrailing == 16, corners.bottomTrailing == 16,
        corners.bottomLeading == 6
      else { return "bubble corners \(corners) " + shape["class"] }
      #if os(macOS)
        // Choosing an item clears host.popup, and a menu ignores cancelTracking
        // until its event loop runs. Hold the menu and act from the timer.
        var tracked: NSMenu?
        let observer = NotificationCenter.default.addObserver(
          forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil
        ) { notice in
          let menu = notice.object as? NSMenu
          MainActor.assumeIsolated {
            if let menu, menu === host.popup?.menu { tracked = menu }
          }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        let timer = Timer(timeInterval: 0.05, repeats: true) { _ in
          MainActor.assumeIsolated {
            guard let menu = tracked else { return }
            if let popup = host.popup, popup.menu === menu, !popup.finished,
              let index = menu.items.firstIndex(where: {
                $0.representedObject as? String == "pop-react"
              })
            {
              menu.performActionForItem(at: index)
            }
            menu.cancelTracking()
          }
        }
        RunLoop.main.add(timer, forMode: .eventTracking)
        defer { timer.invalidate() }
      #endif
      func present() async -> Bool {
        host.event(bubble, "pointerdown", ["button": "2", "client-x": "80", "client-y": "100"])
        guard
          await wait({ host.panel != nil || host.nodes["pop-react"] != nil && host.popup != nil })
        else {
          return false
        }
        host.popup?.choose("pop-react")
        return await wait({ host.panel != nil })
      }
      guard await present() else {
        return "reaction action " + host.issue + " "
          + String(describing: host.popup?.items.map { $0.node.id })
      }
      guard await wait({ (host.testCharacterGrid?.testFrames["unicode-c0"]?.height ?? 0) > 0 }),
        let grid = host.testCharacterGrid, let field = host.nodes["react-find"],
        let panel = host.panel,
        let initial = grid.nodes["unicode-grid"], initial.number("count") > 20,
        let search = host.testFrames[field.id], let picker = host.testFrames["chars"],
        picker.minY >= search.maxY - 1, picker.height > 140, picker.width > 250
      else {
        return
          "panel layout \(host.issue) \(host.panel?.id ?? "-") \(host.testFrames) \(host.testCharacterGrid?.issue ?? "-") \(String(describing:host.testCharacterGrid?.testFrames["unicode-grid"]))"
      }
      try? await Task.sleep(for: .milliseconds(650))
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty {
            guard
              let popup = NSApp.windows.first(where: {
                $0.isVisible && !existing.contains(ObjectIdentifier($0)) && $0.frame.width > 280
              }),
              let data = try windowImage(popup, background: .windowBackgroundColor).representation(
                using: .png, properties: [:])
            else { return "missing popover window" }
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "panel capture" }
          }
        #endif
      } catch { return error.localizedDescription }
      host.control(field, 2, "rocket")
      guard await wait({ grid.nodes["unicode-grid"]?["count"] != initial["count"] }),
        let cell = grid.nodes["unicode-c0"], cell.inputEvents.contains("click")
      else { return "filtered grid " + grid.issue }
      grid.event(cell, "click")
      guard
        await wait({
          requests.contains("?react ") && requests.contains("message=d-1")
            && requests.contains("with=") && requests.contains("on=true") && host.panel == nil
        }),
        host.nodes["chars"] == nil
      else { return "reaction delivery " + requests }
      try? await Task.sleep(for: .milliseconds(650))
      guard await present(), let next = host.panel, next.id == panel.id else { return "reopen" }
      host.event(next, "close")
      guard await wait({ host.panel == nil && host.nodes["chars"] == nil }),
        requests.components(separatedBy: "?react ").count == 2
      else { return "dismissal " + requests }
      return nil
    }
  }
#endif
