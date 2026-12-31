#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    // An account without credentials reads its cache. Keep the fixture local,
    // with no remote images, links, recipient or send operation.
    func checkDraft() async -> String? {
      guard let data = environment["XDG_DATA_HOME"], environment["BYO_DRAFT_TEST"] == "1"
      else { return "missing isolated Mail account" }
      let root = URL(fileURLWithPath: data).appendingPathComponent("byo-os/mail")
      let account = root.appendingPathComponent("a1")
      let fm = FileManager.default
      guard !fm.fileExists(atPath: root.path) else { return "expected fresh Mail profile" }
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<185 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(70))
        }
        return false
      }
      let address = "reader@example.invalid"
      let subject = "Afternoon walk"
      let line = "Meet at the garden gate at three."
      let message = [
        "From: Bo Lund <bo@example.invalid>", "To: " + address, "Subject: " + subject,
        "Message-ID: <walk@example.invalid>", "Content-Type: text/plain; charset=utf-8", "", line,
        "",
      ].joined(separator: "\r\n")
      let person = ["n": "Ana Silva", "a": address]
      let server: Object = ["host": "127.0.0.1", "port": 1, "security": "tls"]
      let settings: Object = [
        "label": "Garden", "login": address, "person": person, "imap": server, "smtp": server,
      ]
      let folder: Object = [
        "id": 1, "name": "INBOX", "label": "Inbox", "role": "inbox", "next": 3, "validity": 1,
      ]
      let mail: Object = [
        "i": 1, "f": 1, "h": 1, "u": 1, "g": 0, "t": 0, "d": Int(Date().timeIntervalSince1970),
        "z": message.utf8.count, "a": ["n": "Bo Lund", "a": "bo@example.invalid"], "o": [person],
        "s": subject,
        "p": "Meet at the garden…", "m": "walk@example.invalid", "b": true,
      ]
      let otherSubject = "Garden map"
      let otherLine = "The north entrance is open."
      let otherMessage = message.replacingOccurrences(of: subject, with: otherSubject)
        .replacingOccurrences(of: line, with: otherLine)
        .replacingOccurrences(of: "walk@example.invalid", with: "map@example.invalid")
      var other = mail
      other["i"] = 2
      other["u"] = 2
      other["d"] = Int(Date().timeIntervalSince1970) - 3600
      other["z"] = otherMessage.utf8.count
      other["s"] = otherSubject
      other["m"] = "map@example.invalid"
      other["p"] = otherLine
      do {
        try fm.createDirectory(
          at: account.appendingPathComponent("mails/0"), withIntermediateDirectories: true)
        for (file, text) in [
          ("account.json", json(settings)), ("folders.json", json([folder])),
          ("index.jsonl", json(["put": mail]) + "\n" + json(["put": other]) + "\n"),
          ("mails/0/1.eml", message), ("mails/0/2.eml", otherMessage),
        ] {
          try Data(text.utf8).write(
            to: account.appendingPathComponent(file), options: .withoutOverwriting)
        }
      } catch { return "Mail fixture " + error.localizedDescription }
      open("mail")
      let app = current
      app.probeFrames = true
      defer {
        app.probeFrames = false
        app.testFrames.removeAll()
      }
      func state() -> String {
        app.issue + " " + (app.modal?.id ?? "-") + " " + (app.window?.id ?? "-") + " "
          + (app.nodes["rows"]?["count"] ?? "-") + " "
          + app.nodes.values.filter { $0.kind == "text-field" }.map(\.id).sorted().joined(
            separator: ",")
      }
      guard await wait({ app.nodes["rows"]?["count"] == "2" }), let rows = app.nodes["rows"]
      else { return "cached inbox " + state() }
      // Invoke the same callback as the native swipe buttons. A swipe
      // must not select or open the message, even in compact navigation.
      func readButton() -> RowAction? {
        guard let item = app.nodes["row-0"] else { return nil }
        return RowAction.actions("swipe-start", list: rows, item: item).first
      }
      guard
        await wait({ readButton()?.title == "Read" && app.nodes["row-0-subject"]?.title == subject }
        ),
        let item = app.nodes["row-0"], let read = readButton()
      else { return "missing read " + state() }
      let original = RowTarget(app, list: rows, item: item, index: 0)
      guard
        original.perform(read, in: app),
        await wait({ readButton()?.title == "Unread" }),
        !original.perform(read, in: app),
        app.nodes["rows"]?["selected"] == "", app.nodes["nav"]?["showing"] == "sidebar"
      else { return "mark read " + state() + " " + (readButton()?.title ?? "-") }
      guard let current = app.nodes["row-0"],
        let archive = RowAction.actions("swipe", list: rows, item: current).first(where: {
          $0.id == "archive"
        }),
        current["index"] == "0"
      else { return "archive button " + state() }
      let target = RowTarget(app, list: rows, item: current, index: 0)
      guard target.perform(archive, in: app),
        await wait({
          app.nodes["rows"]?["count"] == "1" && app.nodes["do-undo"] != nil
            && app.nodes["row-0-subject"]?.title == otherSubject
        }),
        !target.perform(archive, in: app),
        let undo = app.nodes["do-undo"]
      else { return "archive " + state() }
      app.control(undo, 0)
      guard
        await wait({
          app.nodes["rows"]?["count"] == "2" && app.nodes["row-0-subject"]?.title == subject
        }),
        let restored = app.nodes["rows"]
      else { return "undo archive " + state() }
      ListSelection.binding(app, restored, 2).wrappedValue = [0]
      guard
        await wait({
          app.nodes.values.contains {
            $0.id.hasPrefix("plain-") && $0["value"].contains(line)
              && (app.testFrames[$0.id]?.width ?? 0) > 50
          }
        })
      else { return "message body " + state() }
      try? await Task.sleep(for: .milliseconds(750))
      do {
        #if os(macOS)
          if let path = environment["BYO_CROP_CAPTURE"], !path.isEmpty,
            let window = app.desktopWindow,
            let data = try await composedImage(window).representation(using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = fm.temporaryDirectory.appendingPathComponent("byo-smoke.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ fm.fileExists(atPath: signal.path + ".captured") }) else {
              return "Mail message capture"
            }
          }
        #endif
      } catch { return "Mail message screenshot" }
      // The compact reader only exposes message actions. Pop it using
      // the same navigation event as the native Back button.
      if app.nodes["do-new"] == nil {
        guard let main = app.window, let id = app.stack(main).last,
          let split = app.nodes[id]
        else { return "missing back " + state() }
        app.control(split, 5)
        guard await wait({ app.nodes["do-new"] != nil }) else { return "inbox back " + state() }
      }
      guard let compose = app.nodes["do-new"], !compose.has("disabled") else {
        return "compose " + state()
      }
      app.control(compose, 0)
      guard await wait({ app.window?.id != "w" && app.window != nil }),
        let prefix = app.window?.id, let title = app.nodes[prefix + "-subject"],
        let body = app.nodes[prefix + "-text-0"],
        await wait({ (app.testFrames[body.id]?.height ?? 0) > 20 })
      else { return "composer " + state() }
      let draft = "Bring a sketchbook."
      app.control(title, 2, "Garden plans")
      app.control(body, 2, draft)
      let file = root.appendingPathComponent("drafts/d1/draft.json")
      guard
        await wait({
          guard let bytes = try? Data(contentsOf: file),
            let record = try? JSONSerialization.jsonObject(with: bytes) as? Object
          else { return false }
          return record["subject"] as? String == "Garden plans"
            && record["text"] as? String == draft && record["to"] as? String == ""
        })
      else { return "unsent draft " + state() }
      return nil
    }
  }
#endif
