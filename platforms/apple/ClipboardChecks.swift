#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkClipboard() async -> String? {
      guard environment["BYO_CLIP_TEST"] == "1", environment["XDG_DATA_HOME"] != nil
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
      open("editor", document: file)
      let editor = current
      func session() -> TextSession? {
        editor.editors.values.first { $0.storage?.string == first + " extra" }
      }
      guard
        await wait({
          session()?.view?.window != nil && Provider.running["clipboard"]?.historyReady == true
        }),
        let field = session(), field.view is DocumentTextView
      else {
        return "editor or settings " + String(editor.editors.count) + " "
          + String(Provider.running["clipboard"]?.historyValues.count ?? -1)
      }
      field.selection = NSRange(location: 0, length: first.utf16.count)
      field.withCopy { NativeClipboard.write(first) }
      open("clipboard-history")
      let history = current
      guard editor.name == "editor", history.name == "clipboard-history",
        let service = Provider.running["clipboard"]
      else { return "history startup " + editor.name + " " + history.name + " " + history.issue }
      func status() -> String {
        "rows=" + (history.nodes["list"]?["count"] ?? "-") + " offers="
          + String(service.offers.count)
          + " " + history.issue + " " + service.daemon.issue
      }
      func copy(_ text: String, _ extra: String = "") {
        let frame = "\u{1b}_B+clipboard copied types=text/plain text=\"\(text)\" \(extra)\n\u{1b}\\"
        editor.apply(Data(frame.utf8))
      }
      // Only the disposable named pasteboard is read by this process.
      guard await wait({ service.historyReady }) else {
        return "history settings " + String(service.historyKeys.count) + "/"
          + String(service.historyValues.count)
      }
      guard await wait({ history.nodes["list"]?["count"] == "1" }), NativeClipboard.text == first
      else { return "first local copy " + status() }
      copy("Private", "secret")
      guard NativeClipboard.text == "Private", service.offers.isEmpty else { return "secret copy" }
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
      guard service.offers.isEmpty else { return "retained paused text" }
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
      if let issue = await checkPaint() { return issue }
      let paint = current
      guard paint.nodes["do1-new-clipboard-m"]?.has("disabled") == false,
        let copyImage = paint.nodes["do1-copy-m"]
      else { return "image copy command" }
      paint.event(copyImage, "activate")
      guard await wait({ NativeClipboard.containsPNG && history.nodes["list"]?["count"] == "4" }),
        let original = NativeClipboard.png
      else { return "image offer " + status() }
      NativeClipboard.write("Replace image")
      guard await wait({ paint.nodes["do1-new-clipboard-m"]?.has("disabled") == true })
      else { return "image replacement" }
      open("clipboard-history")
      history.event(list, "select", ["selected": "1"])
      guard await wait({ history.nodes["one-picture-in"]?.has("background-image") == true }),
        let imageButton = history.nodes["do-copy"]
      else { return "image preview " + status() }
      history.control(imageButton, 0)
      guard
        await wait({
          NativeClipboard.png == original
            && paint.nodes["do1-new-clipboard-m"]?.has("disabled") == false
        }),
        let newImage = paint.nodes["do1-new-clipboard-m"]
      else { return "image restore " + status() }
      paint.event(newImage, "activate")
      guard await wait({ paint.nodes.values.filter { $0.kind == "app-window" }.count >= 2 })
      else { return "image paste " + paint.issue }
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
      note.withCopy { NativeClipboard.write(phrase) }
      guard await wait({ history.nodes["list"]?["count"] == "5" })
      else { return "rich offer " + status() }
      NativeClipboard.write("Replace formatting")
      open("clipboard-history")
      history.event(list, "select", ["selected": "1"])
      guard await wait({ history.nodes["menu-copy-plain"]?.has("disabled") == false }),
        let plain = history.nodes["menu-copy-plain"], let copyRich = history.nodes["do-copy"]
      else { return "rich selection " + status() }
      history.control(copyRich, 0)
      guard await wait({ NativeClipboard.text == phrase && NativeClipboard.richText != nil }),
        let data = NativeClipboard.richText,
        let decoded = try? NSAttributedString(
          data: data, options: [.documentType: NSAttributedString.DocumentType.rtf],
          documentAttributes: nil),
        decoded.string == phrase,
        note.styles(decoded.attributes(at: 0, effectiveRange: nil)).contains("bold"),
        !note.styles(decoded.attributes(at: 6, effectiveRange: nil)).contains("bold")
      else { return "rich restore " + status() }
      NativeClipboard.write("Replace rich text")
      history.event(plain, "activate")
      guard await wait({ NativeClipboard.text == phrase && NativeClipboard.richText == nil })
      else { return "plain restore " + status() }
      return nil
    }
  }
#endif
