#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkClipboard() async -> String? {
      guard environment["XDG_DATA_HOME"] != nil
      else { return "clipboard test isolation" }
      defer {
        #if os(macOS)
          NativeClipboard.board.releaseGlobally()
        #else
          UIPasteboard.remove(withName: NativeClipboard.board.name)
        #endif
      }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      let first = "Orchard 🍐"
      let file = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString + ".txt")
      defer { try? FileManager.default.removeItem(at: file) }
      do { try (first + " extra").write(to: file, atomically: true, encoding: .utf8) } catch {
        return "test text"
      }
      // The same as another app copying something, which this one watches
      let board = NativeClipboard.board
      func copy(_ text: String, rtf: Data? = nil, secret: Bool = false) {
        #if os(macOS)
          board.clearContents()
          board.setString(text, forType: .string)
          if let rtf { board.setData(rtf, forType: .rtf) }
          if secret {
            board.setString("", forType: .init("org.nspasteboard.ConcealedType"))
          }
        #else
          var item: [String: Any] = ["public.utf8-plain-text": text]
          if let rtf { item["public.rtf"] = rtf }
          if secret { item["org.nspasteboard.ConcealedType"] = Data() }
          board.items = [item]
        #endif
      }
      open("clipboard-history")
      let history = current
      guard await wait({ Provider.running["clipboard"]?.historyReady == true }),
        let service = Provider.running["clipboard"]
      else { return "history startup " + history.issue }
      copy(first)
      func status() -> String {
        "rows=" + (history.nodes["list"]?["count"] ?? "-") + " offers="
          + String(service.offers.count)
          + " " + history.issue + " " + service.daemon.issue
      }
      guard await wait({ history.nodes["list"]?["count"] == "1" }), NativeClipboard.text == first
      else { return "first copy " + status() }
      copy("Private", secret: true)
      try? await Task.sleep(for: .milliseconds(1200))
      guard NativeClipboard.text == "Private", service.offers.isEmpty,
        history.nodes["list"]?["count"] == "1"
      else { return "secret copy" }
      let second = "Café by the river"
      copy(second)
      guard await wait({ history.nodes["list"]?["count"] == "2" }),
        let list = history.nodes["list"]
      else { return "second copy " + status() }
      history.event(list, "select", ["selected": "1"])
      guard
        await wait({
          history.nodes.values.contains { $0["content"] == first && $0.id.hasPrefix("one") }
        }),
        let button = history.nodes["do-copy"]
      else { return "entry preview " + status() }
      history.control(button, 0)
      guard await wait({ NativeClipboard.text == first }), history.nodes["list"]?["count"] == "2"
      else { return "restore " + status() }
      guard let pause = history.nodes["do-pause"] else { return "pause button" }
      history.control(pause, 0)
      guard await wait({ history.nodes["do-pause"]?["icon"].contains("play.fill") == true })
      else { return "pause " + status() }
      let config = environment["XDG_CONFIG_HOME"]! + "/byo-os/settings/clipboard.toml"
      guard
        await wait({
          (try? String(contentsOfFile: config, encoding: .utf8))?.contains("paused = true") == true
        })
      else { return "pause settings " + status() }
      guard await wait({ service.historyValues["set-paused"] == "true" }) else {
        return "pause delivery"
      }
      copy("While paused")
      try? await Task.sleep(for: .milliseconds(1200))
      guard service.offers.isEmpty, history.nodes["list"]?["count"] == "2" else {
        return "retained paused text"
      }
      guard let resume = history.nodes["do-pause"] else { return "resume button" }
      history.control(resume, 0)
      guard
        await wait({
          (try? String(contentsOfFile: config, encoding: .utf8))?.contains("paused = true") == false
        })
      else { return "resume settings " + status() }
      guard await wait({ service.historyValues["set-paused"] == "false" }) else {
        return "resume delivery"
      }
      copy("Third item")
      guard await wait({ history.nodes["list"]?["count"] == "3" }) else {
        return "history after pause " + status()
      }
      service.handleClipboard(["restoring": true], offered: nil)
      NativeClipboard.write("Newer")
      service.handleClipboard(["restoreText": "Stale"], offered: nil)
      guard NativeClipboard.text == "Newer" else { return "stale clipboard restore" }
      let next = file.deletingLastPathComponent().appendingPathComponent(
        "Pear #2 🍐 " + UUID().uuidString + ".txt")
      defer { try? FileManager.default.removeItem(at: next) }
      do {
        try second.write(to: next, atomically: true, encoding: .utf8)
        let expected = try [file, next].map(FileReference.init)
        FileClipboard.shared.put(expected, cut: true)
        #if os(macOS)
          // Only its own process knows that files were cut. From others, it is a copy.
          board.clearContents()
          board.writeObjects([file, next] as [NSURL])
        #else
          board.itemProviders = [file, next].compactMap { NSItemProvider(contentsOf: $0) }
        #endif
        guard await wait({ history.nodes["list"]?["count"] == "4" }) else {
          return "file history " + status()
        }
        NativeClipboard.write("Replace cut")
        history.event(list, "select", ["selected": "0"])
        guard await wait({ history.nodes["one-files-1"] != nil }),
          let restore = history.nodes["do-copy"]
        else { return "file preview " + status() }
        history.control(restore, 0)
        guard
          await wait({
            guard let result = try? FileClipboard.shared.contents() else { return false }
            return result.files == expected && !result.cut && result.local
          })
        else { return "restore files " + status() }
        for file in expected { try file.validate() }
      } catch { return "file history fixture" }
      guard let remove = history.nodes["do-remove"] else { return "remove button" }
      history.control(remove, 0)
      guard await wait({ history.nodes["list"]?["count"] == "3" }),
        let find = history.nodes["find"]
      else { return "remove history " + status() }
      history.control(find, 2, "Orchard")
      guard await wait({ history.nodes["list"]?["count"] == "1" }) else { return "history search" }
      history.event(list, "select", ["selected": "0"])
      guard await wait({ history.nodes["one-text-in"]?["content"] == first }),
        let pin = history.nodes["do-pin"]
      else { return "history search selection" }
      history.control(pin, 0)
      guard await wait({ history.nodes["do-pin"]?["label"] == "Unpin" }) else {
        return "pin history"
      }
      history.control(find, 2, "")
      guard await wait({ history.nodes["list"]?["count"] == "3" }) else { return "clear search" }
      guard NativeClipboard.currentType == "text/uri-list" else { return "file type lost" }
      let canvas = CGContext(
        data: nil, width: 64, height: 32, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      canvas?.setFillColor(CGColor(red: 0.2, green: 0.6, blue: 0.4, alpha: 1))
      canvas?.fill(CGRect(x: 0, y: 0, width: 40, height: 32))
      guard let image = canvas?.makeImage(),
        let png = try? PictureFile.encode(image, format: "png")
      else { return "image fixture" }
      #if os(macOS)
        board.clearContents()
        board.setData(png, forType: .png)
      #else
        board.setData(png, forPasteboardType: "public.png")
      #endif
      guard await wait({ history.nodes["list"]?["count"] == "4" }) else {
        return "image offer " + status()
      }
      NativeClipboard.write("Replace image")
      history.event(list, "select", ["selected": "1"])
      guard await wait({ history.nodes["one-picture-in"]?.has("background-image") == true }),
        let imageButton = history.nodes["do-copy"]
      else { return "image preview " + status() }
      history.control(imageButton, 0)
      guard await wait({ NativeClipboard.png == png }) else { return "image restore " + status() }
      let phrase = "Fresh pears 🍐"
      let rich = NSMutableAttributedString(string: phrase)
      #if os(macOS)
        let bold = NSFont.boldSystemFont(ofSize: 13)
      #else
        let bold = UIFont.boldSystemFont(ofSize: 13)
      #endif
      rich.addAttribute(.font, value: bold, range: NSRange(location: 0, length: 5))
      guard
        let rtf = try? rich.data(
          from: NSRange(location: 0, length: rich.length),
          documentAttributes: [.documentType: NSAttributedString.DocumentType.rtf])
      else { return "rich fixture" }
      copy(phrase, rtf: rtf)
      guard await wait({ history.nodes["list"]?["count"] == "5" })
      else { return "rich offer " + status() }
      NativeClipboard.write("Replace formatting")
      history.event(list, "select", ["selected": "1"])
      guard await wait({ history.nodes["menu-copy-plain"]?.has("disabled") == false }),
        let plain = history.nodes["menu-copy-plain"], let copyRich = history.nodes["do-copy"]
      else { return "rich selection " + status() }
      history.control(copyRich, 0)
      guard await wait({ NativeClipboard.text == phrase && NativeClipboard.richText == rtf })
      else { return "rich restore " + status() }
      NativeClipboard.write("Replace rich text")
      history.event(plain, "activate")
      guard await wait({ NativeClipboard.text == phrase && NativeClipboard.richText == nil })
      else { return "plain restore " + status() }
      return nil
    }

    /// Paint takes pictures from the pasteboard, and puts them there.
    func checkPaintClipboard() async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      if let issue = await checkPaint() { return issue }
      let paint = current
      func canPaste() -> Bool { paint.nodes["do1-new-clipboard-m"]?.has("disabled") == false }
      guard let copyImage = paint.nodes["do1-copy-m"] else { return "image copy command" }
      paint.event(copyImage, "activate")
      guard await wait({ NativeClipboard.containsPNG && canPaste() }),
        let original = NativeClipboard.png
      else { return "image copy" }
      NativeClipboard.write("Replace image")
      guard await wait({ !canPaste() }) else { return "image replacement" }
      NativeClipboard.writePNG(original)
      guard await wait({ canPaste() }), let newImage = paint.nodes["do1-new-clipboard-m"] else {
        return "image offer"
      }
      paint.event(newImage, "activate")
      guard await wait({ paint.nodes.values.filter { $0.kind == "app-window" }.count >= 2 })
      else { return "image paste " + paint.issue }
      return nil
    }

    /// Notes copies its formatting along with the text.
    func checkRichCopy() async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      open("notes")
      let notes = current
      guard await wait({ notes.nodes["do-new"] != nil }), let new = notes.nodes["do-new"]
      else { return "notes startup" }
      try? await Task.sleep(for: .milliseconds(450))
      notes.control(new, 0)
      try? await Task.sleep(for: .milliseconds(750))
      func richEditor() -> TextSession? {
        notes.editors.values.first { $0.view?.window != nil && $0.node.has("rich") }
      }
      guard await wait({ richEditor() != nil }), let note = richEditor() else {
        return "notes editor"
      }
      let phrase = "Fresh pears 🍐"
      note.command("insert", ["text": phrase])
      note.selection = NSRange(location: 0, length: 5)
      note.command("format", ["style": "bold"])
      note.selection = NSRange(location: 0, length: phrase.utf16.count)
      // What the view copies, but on a pasteboard that is only for this check on a Mac
      #if os(macOS)
        guard let view = note.view else { return "native view" }
        guard
          view.writeSelection(to: NativeClipboard.board, types: view.writablePasteboardTypes)
        else { return "native copy" }
        let copied: () -> Data? = { NativeClipboard.richText }
      #else
        note.view?.copy(nil)
        let copied: () -> Data? = { NativeClipboard.richText(on: .general) }
      #endif
      guard await wait({ copied() != nil }), let data = copied(),
        let decoded = try? NSAttributedString(
          data: data, options: [.documentType: NSAttributedString.DocumentType.rtf],
          documentAttributes: nil),
        decoded.string == phrase,
        note.styles(decoded.attributes(at: 0, effectiveRange: nil)).contains("bold"),
        !note.styles(decoded.attributes(at: 6, effectiveRange: nil)).contains("bold")
      else {
        #if os(macOS)
          return "formatting"
        #else
          return "formatting " + UIPasteboard.general.types.joined(separator: ",")
        #endif
      }
      return nil
    }

    /// What the password service copies gets to the pasteboard, as concealed.
    func checkSecretCopy() async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<150 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      open("keyring")
      let app = current
      guard await wait({ app.window != nil && Provider.running["passwords"] != nil }),
        let forward = app.forward
      else { return "password service " + app.issue }
      try? await Task.sleep(for: .milliseconds(500))
      // The same request as that of the Copy button, whose events have no seat here
      let request = "?copy 900 provider:all text=\"pear 🍐\" seat=\"\""
      forward(Data("\u{1b}_B\(request)\n\u{1b}\\".utf8))
      guard await wait({ NativeClipboard.text == "pear 🍐" }) else {
        return "nothing was copied " + (Provider.running["passwords"]?.daemon.issue ?? "")
      }
      return NativeClipboard.isSecret ? nil : "copied without being concealed"
    }
  }
#endif
