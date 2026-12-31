#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  struct FrameProbe: ViewModifier {
    @EnvironmentObject var host: Host
    @Environment(\.reading) var reading
    @Environment(\.colorScheme) var scheme
    let node: Node
    func body(content: Content) -> some View {
      if host.probeFrames {
        content.onGeometryChange(
          for: CGRect.self, of: { $0.frame(in: .global) },
          action: { rect in
            host.testFrames[node.id] = rect
          }
        ).onChange(of: node.foreground(scheme, reading), initial: true) { _, color in
          if node.kind == "text" { host.testColors[node.id] = color }
        }
      } else {
        content
      }
    }
  }
  @MainActor extension Library {
    func checkContacts() async -> String? {
      guard environment["XDG_DATA_HOME"] != nil else { return "missing temporary address book" }
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<150 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      let options = DocumentFormats([
        "filters": "PNG:*.png;JPEG:*.jpg *.jpeg;All:*", "filter": "JPEG",
      ])
      guard options.initial == 1, options.choices.count == 3,
        options.choices[1].suggested("Sample.png") == "Sample.jpg",
        options.choices[1].suggested("Sample.JPEG") == "Sample.JPEG",
        options.choices[1].types.contains(.jpeg), options.choices[2].types == [.item],
        !DocumentFormats.validName("../sample"), !DocumentFormats.validName("..")
      else { return "native format selection" }
      let fm = FileManager.default
      let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
      do {
        try fm.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? fm.removeItem(at: root) }
        let card = root.appendingPathComponent("Orchard.vcf")
        let export = root.appendingPathComponent("Export.vcf")
        let lines = [
          "BEGIN:VCARD", "VERSION:3.0", "N:Silva;Ana;;;", "FN:Ana Silva", "ORG:Orchard",
          "EMAIL;TYPE=WORK:ana@example.invalid", "TEL;TYPE=CELL:+12025550123", "END:VCARD", "",
        ]
        try lines.joined(separator: "\r\n").write(to: card, atomically: true, encoding: .utf8)
        guard Handlers.choices(card).contains("contacts"), receiveDocument(card) else {
          return "vCard handler"
        }
        var book = current
        book.probeFrames = true
        defer {
          book.probeFrames = false
          book.testFrames.removeAll()
        }
        func diagnostic() -> String {
          [
            book.name, book.issue, book.nodes["people"]?["count"] ?? "-",
            book.nodes["nav"]?["showing"] ?? "-", book.nodes["split"]?["panes"] ?? "-",
            book.nodes["card-name"]?.title ?? "-",
            book.nodes.values.first(where: { $0.kind == "alert" })?["body"] ?? "-",
          ].joined(separator: " / ")
        }
        func capture(_ name: String) async {
          try? await Task.sleep(for: .milliseconds(650))
          #if os(macOS)
            if let path = environment["BYO_POINTER_CAPTURE"],
              let view = book.desktopWindow?.contentView,
              let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
            {
              view.cacheDisplay(in: view.bounds, to: bitmap)
              try? bitmap.representation(using: .png, properties: [:])?.write(
                to: URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(
                  "mac-" + name + ".png"))
            }
          #else
            if let window = sceneWindow {
              let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
                window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
              }
              try? image.pngData()?.write(
                to: fm.temporaryDirectory.appendingPathComponent("byo-" + name + ".png"))
            }
          #endif
        }
        guard await wait({ book.nodes["people"]?["count"] == "2" }),
          let people = book.nodes["people"]
        else { return "contact import " + diagnostic() }
        await capture("directory")
        ListSelection.binding(book, people, 2).wrappedValue = [1]
        guard await wait({ book.nodes["card-name"]?.title == "Ana Silva" }),
          let edit = book.nodes["do-edit"]
        else { return "contact selection " + diagnostic() }
        await capture("person")
        book.control(edit, 0)
        func given() -> Node? {
          book.nodes.values.first { $0.kind == "text-field" && $0.id.hasSuffix("-given") }
        }
        guard await wait({ given()?.initialText == "Ana" }), let field = given()
        else { return "contact editor " + diagnostic() }
        await capture("contact-edit")
        do {
          let ids = [
            "paper", "form", "form-head", "form-all-scroll", "form-all", "form-in", field.id,
          ]
          let frames = ids.map { id in
            id + "=" + (book.nodes[id]?.kind ?? "?")
              + String(describing: book.testFrames[id] ?? .zero)
          }.joined(separator: " ")
          guard book.nodes["form"]?.kind == "view", let rect = book.testFrames[field.id],
            let scroll = book.testFrames["form-all-scroll"], rect.intersects(scroll),
            rect.width > 70, rect.height > 15,
            scroll.height > 80
          else { return "field layout " + frames }
        }
        book.control(field, 2, "Eva")
        book.control(field, 3, "Eva")
        book.event(field, "blur")
        try await Task.sleep(for: .milliseconds(180))
        guard book.nodes["form"]?.kind == "view", book.nodes[field.id] != nil else {
          return "draft displaced editor"
        }
        guard
          await wait({ String(decoding: book.recoveryFrame(), as: UTF8.self).contains("given=Eva") }
          )
        else { return "contact draft recovery" }
        #if os(macOS)
          let previous = book
          guard environment["BYO_DOCUMENT_TEST"] == "1", previous.name == "contacts",
            let window = previous.desktopWindow, let child = previous.channel?.process,
            child.isRunning
          else { return "missing isolated Contacts controller" }
          child.terminate()
          guard await wait({ self.current !== previous }),
            let successor = controller(named: "contacts"), current === successor
          else { return "contact relaunch " + diagnostic() }
          book = successor
          book.probeFrames = true
          guard
            await wait({
              given()?.initialText == "Eva" && book.nodes["people"]?["count"] == "2"
                && book.desktopWindow === window && book.testFrames[given()?.id ?? ""] != nil
                && book.nodes["people"]?.children.count == 2
                && book.nodes["places"]?.children.isEmpty == false
            })
          else {
            await capture("recovery-error")
            return "contact restoration " + diagnostic()
              + " given=\(given()?.initialText ?? "-") window=\(book.desktopWindow === window)"
              + " rows=\(book.nodes["people"]?.children.count ?? -1)"
              + " places=\(book.nodes["places"]?.children.count ?? -1)"
              + " field=\(given()?.id ?? "-") frames=\(book.testFrames.count)"
          }
          await capture("recovered")
        #endif
        guard let done = book.nodes["do-done"] else { return "missing save button" }
        book.control(done, 0)
        guard await wait({ book.nodes["card-name"]?.title == "Eva Silva" }),
          let item = book.nodes["menu-exportall"]
        else { return "contact save " + diagnostic() }
        guard !String(decoding: book.recoveryFrame(), as: UTF8.self).contains("+state form ") else {
          return "saved contact left stale recovery"
        }
        book.control(item, 0)
        guard await wait({ book.pendingDialogs["export"] != nil }),
          let ticket = book.pendingDialogs["export"]
        else { return "contact export dialog " + diagnostic() }
        book.finishDialog("export", ticket: ticket, urls: [export], filter: "Contacts")
        guard
          await wait({
            (try? String(contentsOf: export, encoding: .utf8))?.contains("END:VCARD") == true
          })
        else { return "contact export " + diagnostic() }
        let text = try String(contentsOf: export, encoding: .utf8)
        guard text.components(separatedBy: "BEGIN:VCARD").count == 2, text.contains("Silva;Eva"),
          text.contains("ana@example.invalid"),
          text.contains("+12025550123"), !text.contains("Ana Silva")
        else { return "vCard content " + text }
        return nil
      } catch { return "contact fixture \(error)" }
    }
  }
#endif
