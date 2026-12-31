#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkAlerts() async -> String? {
      guard let profile = environment["XDG_DATA_HOME"] else { return "editor isolation" }
      func wait(_ condition: () -> Bool, attempts: Int = 120) async -> Bool {
        for _ in 0..<attempts {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      let folder = URL(fileURLWithPath: profile)
      try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
      let file = folder.appendingPathComponent("Chapter.txt")
      let body = "First line\nSecond line\nThird line\nFourth line"
      do { try body.write(to: file, atomically: true, encoding: .utf8) } catch { return "fixture" }
      open("editor", document: file)
      let host = current
      func document() -> TextSession? {
        host.editors.values.first { $0.view?.window != nil && $0.storage?.string == body }
      }

      guard await wait({ document() != nil }), let editor = document(),
        let index = editor.node.id.dropFirst(4).split(separator: "-").first,
        let menu = host.nodes["do\(index)-line-m"]
      else { return "editor mount" }
      host.event(menu, "activate")
      guard await wait({ host.question?.field?.window != nil }), let session = host.question,
        let input = session.field
      else { return "prompt mount \(host.activeAlert?.id ?? "-")" }
      func enter(_ value: String) -> Bool {
        #if os(macOS)
          input.stringValue = value
          session.controlTextDidChange(
            Notification(name: NSControl.textDidChangeNotification, object: input))
          return session.buttons["yes"]?.isEnabled == true
        #else
          input.text = value
          input.sendActions(for: .editingChanged)
          return session.actions["yes"]?.isEnabled == true
        #endif
      }
      #if os(macOS)
        let message = session.panel?.informativeText
        let initial = input.stringValue
        let hint = input.placeholderString
      #else
        let message = session.panel?.message
        let initial = input.text
        let hint = input.placeholder
      #endif
      guard message == "Enter a line number from 1 to 4.", initial == "1", hint == "1" else {
        return
          "prompt content \(String(describing:message)) \(String(describing:initial)) \(String(describing:hint))"
      }
      guard !enter("   "), enter("3") else { return "prompt validation" }
      try? await Task.sleep(for: .milliseconds(700))
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty, let window = input.window,
            let data = try windowImage(window, background: .windowBackgroundColor).representation(
              using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            // simctl may take several seconds to encode and write a full-resolution
            // screenshot. Keep this allowance separate from the UI deadlines.
            guard
              await wait(
                { FileManager.default.fileExists(atPath: signal.path + ".captured") }, attempts: 600
              )
            else { return "alert capture" }
          }

        #endif
      } catch { return "alert capture \(error)" }
      #if os(macOS)
        session.buttons["yes"]?.performClick(nil)
      #else
        session.submit("yes")
      #endif
      guard await wait({ host.activeAlert == nil && editor.selection.location == 23 }) else {
        return "go to line \(editor.selection.location)"
      }
      try? await Task.sleep(for: .milliseconds(500))
      host.event(menu, "activate")
      guard await wait({ host.question?.field?.window != nil && host.question?.answer == "3" }),
        let reopened = host.question
      else { return "reopened line \(host.question?.answer ?? "-")" }
      #if os(macOS)
        reopened.buttons["cancel"]?.performClick(nil)
      #else
        reopened.submit("cancel")
      #endif
      guard await wait({ host.activeAlert == nil && editor.selection.location == 23 }) else {
        return "cancel line"
      }

      guard await wait({ host.question == nil }) else { return "prompt still open" }
      func feed(_ value: String) {
        host.apply(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8))
      }
      feed(
        #"+alert fixture title=Unlock text=First field=0 purpose=password check="Keep unlocked" checked buttons="yes=Unlock\nremove=Delete\nreset=Reset\ncancel=Cancel" danger="remove reset""#
      )
      defer { feed("-alert fixture") }
      guard await wait({ host.question?.spec.node.id == "fixture" }), let prompt = host.question,
        prompt.spec.hasField, prompt.spec.node.password, prompt.answer == "0", prompt.checked,
        prompt.spec.danger == ["remove", "reset"], prompt.spec.primary == "yes"
      else { return "checked prompt \(host.issue)" }
      try? await Task.sleep(for: .milliseconds(600))
      #if os(macOS)
        guard prompt.field is NSSecureTextField, prompt.panel?.suppressionButton?.state == .on,
          prompt.buttons["reset"]?.hasDestructiveAction == true
        else { return "secure prompt" }
        prompt.panel?.suppressionButton?.state = .off
        prompt.field?.stringValue = "123"
        prompt.controlTextDidChange(
          Notification(name: NSControl.textDidChangeNotification, object: prompt.field))
      #else
        guard prompt.controller?.viewIfLoaded?.window != nil, prompt.panel == nil else {
          return "checked sheet"
        }
        prompt.checked = false
        prompt.answer = "123"
      #endif
      feed("@alert fixture text=Second")
      guard await wait({ prompt.spec.message == "Second" }), prompt.answer == "123", !prompt.checked
      else { return "live prompt" }
      feed(#"@alert fixture buttons="yes=Retry\ncancel=Cancel""#)
      guard await wait({ host.question?.spec.buttons.first?.last == "Retry" }),
        let updated = host.question, updated !== prompt, updated.answer == "123", !updated.checked
      else { return "changed prompt actions \(host.question?.answer ?? "-")" }
      return nil
    }
  }
#endif
