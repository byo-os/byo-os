#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  extension Library {
    @MainActor func checkReader(_ phase: String) async -> String? {
      guard let path = environment["BYO_TEST_BOOK"] else { return "missing book" }
      let file = URL(fileURLWithPath: path)
      open("reader", document: phase == "import" ? nil : file)
      let host = current
      host.probeFrames = true
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(80))
        }
        return false
      }
      if phase == "import" {
        let root = file.deletingLastPathComponent()
        let destination = root.appendingPathComponent("library/Books/Orchard.epub")
        guard let config = environment["XDG_CONFIG_HOME"],
          let dirs = try? String(contentsOfFile: config + "/user-dirs.dirs", encoding: .utf8),
          dirs.contains(root.path + "/library"), await wait({ host.nodes["menu-add-book"] != nil }),
          let item = host.nodes["menu-add-book"]
        else { return "isolated Reader library" }
        host.control(item, 0)
        guard await wait({ host.pendingDialogs["file-book"] != nil }),
          let ticket = host.pendingDialogs["file-book"]
        else { return "Add Books dialog" }
        host.finishDialog("file-book", ticket: ticket, urls: [file], filter: "Books")
        guard await wait({ FileManager.default.fileExists(atPath: destination.path) }),
          FileManager.default.contentsEqual(atPath: file.path, andPath: destination.path)
        else { return "imported EPUB differs" }
        return nil
      }
      func paragraph(_ phrase: String) -> Node? {
        host.nodes.values.first { $0.kind == "text" && $0.title.contains(phrase) }
      }
      func visible(_ phrase: String) -> Bool {
        guard let p = paragraph(phrase), let frame = host.testFrames[p.id],
          let stage = host.testFrames["b1-stage"]
        else { return false }
        return frame.intersection(stage).height > 10
      }
      func report(_ step: String) -> String {
        let texts = host.nodes.values.filter { $0.kind == "text" }.map {
          String($0.title.prefix(16))
        }.prefix(12)
        return "Reader " + step + " " + (host.window?.title ?? "-") + " "
          + String(describing: host.testFrames["b1-stage"]) + " " + texts.joined(separator: ",")
          + " " + host.issue
      }
      guard
        await wait({ host.window?.title == "The Orchard" && host.testFrames["b1-stage"] != nil })
      else { return report("open") }
      if phase == "write" {
        guard await wait({ visible("planted three trees") }) else { return report("spring") }
        try? await Task.sleep(for: .milliseconds(450))
        guard host.routeKey(AppleKey(.rightArrow, characters: "", modifiers: [])),
          await wait({ visible("golden pear") })
        else { return report("turn") }
        guard let button = host.nodes["b1-do-bookmark"] else { return report("bookmark") }
        host.control(button, 0)
      }
      guard
        await wait({
          visible("golden pear") && host.nodes["b1-do-bookmark"]?.title == "Remove Bookmark"
        })
      else { return report("bookmark " + phase) }
      try? await Task.sleep(for: .milliseconds(500))
      guard let paragraph = paragraph("golden pear"), let layout = host.prose[paragraph.id],
        let style = layout.storage.attribute(.paragraphStyle, at: 0, effectiveRange: nil)
          as? NSParagraphStyle,
        let font = layout.storage.attribute(.font, at: 0, effectiveRange: nil) as? PlatformFont,
        abs(style.minimumLineHeight - font.pointSize * 1.55) < 0.01
      else { return report("line spacing") }
      if phase == "read" {
        guard let speak = host.nodes["b1-menu-speak"] else { return report("speech menu") }
        let speech = SpokenText.shared
        defer { speech.stop() }
        host.event(speak, "activate")
        guard await wait({ speech.speaking }) else { return report("speech request") }
        func highlighted() -> Bool {
          host.nodes.values.contains { $0["marks"].contains("bg-accent/25") }
        }
        guard await wait({ !speech.word.isEmpty && highlighted() }) else {
          return report("speech progress " + speech.word)
        }
        speech.pause()
        guard await wait({ speech.paused }) else { return report("pause") }
        speech.chooseRate(1.25)
        guard speech.rate == 1.25 && speech.paused else { return report("paused rate change") }
        speech.resume()
        guard await wait({ !speech.paused && speech.speaking }) else { return report("resume") }
        guard
          await wait({
            guard let config = environment["XDG_CONFIG_HOME"],
              let values = try? String(
                contentsOfFile: config + "/byo-os/settings/speech.toml", encoding: .utf8)
            else { return false }
            return values.contains("1.25")
          })
        else { return report("voice rate persistence") }
        speech.stop()
        guard await wait({ !highlighted() && !speech.speaking }) else { return report("stop") }
        try? await Task.sleep(for: .milliseconds(450))
      }
      if phase == "read" {
        #if os(iOS)
          typealias Surface = UIView
          var root: Surface? { sceneWindow }
        #else
          typealias Surface = NSView
          var root: Surface? { host.desktopWindow?.contentView }
        #endif
        func pointer(_ view: Surface?) -> PointerView? {
          guard let view, !view.isHidden else { return nil }
          if let p = view as? PointerView, p.stream.host === host,
            p.stream.key == "b1-page", p.window != nil, !p.bounds.isEmpty
          {
            return p
          }
          for child in view.subviews {
            if let p = pointer(child) { return p }
          }
          return nil
        }
        guard let p = pointer(root), let box = layout.caret(6) else {
          return report("page pointer")
        }
        let point = CGPoint(x: box.minX + 0.2, y: box.midY)
        let sample = PointerSample(point: p.convert(point, from: nil), client: point, kind: "touch")
        p.stream.send("dblclick", sample)
        guard
          await wait({ host.nodes[paragraph.id]?["marks"].contains("4-10 bg-selected") == true })
        else { return report("select " + (host.nodes[paragraph.id]?["marks"] ?? "-")) }
        #if os(iOS)
          func swipe(_ dx: CGFloat) -> Bool {
            guard let page = pointer(root),
              page.gestureRecognizers?.contains(where: {
                $0 is UIPanGestureRecognizer && $0.isEnabled
              }) == true
            else { return false }
            page.beginScroll(sample)
            for _ in 0..<4 { page.moveScroll(sample, delta: CGPoint(x: dx, y: 0)) }
            page.endScroll(sample, velocity: .zero)
            return true
          }
          guard swipe(42), await wait({ visible("planted three trees") }) else {
            return report("swipe back")
          }
          try? await Task.sleep(for: .milliseconds(400))
          guard swipe(-42), await wait({ visible("golden pear") }) else {
            return report("swipe forward")
          }
          try? await Task.sleep(for: .milliseconds(500))
        #endif
      }
      if phase == "write", let book = host.window {
        host.event(book, "close")
        guard await wait({ host.nodes[book.id] == nil }) else { return report("close") }
      }
      return nil
    }
  }
#endif
