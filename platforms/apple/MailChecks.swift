#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  @MainActor extension Library {
    func checkMail() async -> String? {
      guard environment["XDG_DATA_HOME"] != nil else { return "Mail isolation" }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<220 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(80))
        }
        return false
      }
      open("mail")
      let app = current
      app.probeFrames = true
      defer {
        app.probeFrames = false
        app.testFrames.removeAll()
      }
      func chrome() -> SheetChrome? {
        app.modalContent.flatMap { SheetChrome($0, host: app) }
      }
      guard await wait({ app.testFrames["setup-password"] != nil }),
        let initial = chrome(), initial.heading.title == "Add account",
        initial.accept.has("disabled"), initial.cancel.id == "setup-cancel",
        let address = app.nodes["setup-address"], let password = app.nodes["setup-password"],
        password.password
      else { return "account sheet " + (app.modalContent?.id ?? "-") + " " + app.issue }
      try? await Task.sleep(for: .milliseconds(700))
      guard let note = app.testFrames["setup-note"],
        let scroll = app.testFrames["setup-form-scroll"],
        let sheet = app.testFrames["setup-body"], abs(scroll.width - sheet.width) < 2,
        note.minX > scroll.minX, note.minX - scroll.minX < 30
      else {
        return "dialog padding "
          + ["setup-note", "setup-form-scroll", "setup-body"].map {
            String(describing: app.testFrames[$0])
          }.joined(separator: " ")
      }
      #if os(iOS)
        guard let window = sceneWindow, app.testFrames[initial.heading.id] == nil,
          app.testFrames[initial.row.id] == nil
        else { return "duplicate sheet chrome" }
        func fields(_ view: UIView) -> [UITextField] {
          if let field = view as? UITextField { return [field] }
          return view.subviews.flatMap(fields)
        }
        guard let email = fields(window).first(where: { $0.placeholder == address["placeholder"] }),
          let secret = fields(window).first(where: { $0.isSecureTextEntry }),
          email.becomeFirstResponder()
        else { return "Mail native fields" }
        email.insertText("reader@example.invalid")
        guard secret.becomeFirstResponder() else { return "secure focus" }
        secret.insertText("fixture")
      #else
        guard app.testFrames[initial.heading.id] != nil, app.testFrames[initial.row.id] != nil
        else { return "Mac sheet buttons" }
        func fields(_ view: NSView) -> [NSTextField] {
          if let field = view as? NSTextField, field.isEditable { return [field] }
          return view.subviews.flatMap(fields)
        }
        guard let window = app.desktopWindow?.attachedSheet, let content = window.contentView else {
          return "Mail sheet window"
        }
        let inputs = fields(content)
        guard let email = inputs.first(where: { $0.placeholderString == address["placeholder"] }),
          let secret = inputs.first(where: { $0 is NSSecureTextField })
        else {
          return "Mac native fields "
            + inputs.map { String(describing: type(of: $0)) + " " + ($0.placeholderString ?? "-") }
            .joined(separator: ",")
        }
        func typeText(_ text: String, into field: NSTextField) -> Bool {
          guard window.makeFirstResponder(field), let editor = field.currentEditor() as? NSTextView
          else { return false }
          editor.insertText(text, replacementRange: editor.selectedRange())
          return true
        }
        guard typeText("reader@example.invalid", into: email), typeText("fixture", into: secret)
        else { return "Mac first responder" }
      #endif
      guard await wait({ chrome()?.accept.has("disabled") == false }) else {
        return "disabled continue"
      }
      try? await Task.sleep(for: .milliseconds(750))
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty {
            guard let window = app.desktopWindow?.attachedSheet,
              let data = try await composedImage(window).representation(
                using: .png, properties: [:])
            else { return "Mac sheet capture" }
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "Mail capture" }
          }
        #endif
      } catch { return "Mail screenshot" }
      // Never submit the fixture to provider discovery.
      initial.press(initial.cancel, host: app)
      guard await wait({ app.modalContent == nil && app.nodes["setup-password"] == nil })
      else { return "Mail cancel" }
      return nil
    }
  }
#endif
