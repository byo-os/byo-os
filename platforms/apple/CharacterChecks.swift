#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkCharacters() async -> String? {
      guard environment["BYO_CHECK"] == "characters" else { return "isolated clipboard required" }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(65))
        }
        return false
      }
      open("character-map")
      let app = current
      guard await wait({ app.nodes["find"] != nil && app.nodes["cats"]?.number("count") ?? 0 > 1 }),
        let field = app.nodes["find"]
      else { return "character categories " + app.issue }
      try? await Task.sleep(for: .milliseconds(900))
      #if os(iOS)
        guard let sceneWindow else { return "character scene" }
        func editor(_ view: UIView) -> UITextField? {
          if let found = view as? UITextField, found.placeholder == field["placeholder"],
            !found.isHidden, found.bounds.width > 100,
            sceneWindow.bounds.intersects(found.convert(found.bounds, to: sceneWindow))
          {
            return found
          }
          for subview in view.subviews {
            if let result = editor(subview) { return result }
          }
          return nil
        }
        guard await wait({ editor(sceneWindow) != nil }), let input = editor(sceneWindow),
          input.becomeFirstResponder()
        else { return "search field missing" }
        input.insertText("U+2192")
        sceneWindow.endEditing(true)
      #else
        app.control(field, 2, "U+2192")
      #endif
      guard await wait({ app.nodes["do-copy"]?.has("disabled") == false }),
        let copy = app.nodes["do-copy"]
      else {
        return "character selection " + app.issue + String(describing: app.nodes["chars"]?.props)
      }
      guard let star = app.nodes["do-favor"] else { return "favorite action" }
      if environment["BYO_CHECK_PHASE"] != "read" {
        guard star.symbol == "star" else { return "unexpected initial favorite" }
        app.control(star, 0)
      }
      guard await wait({ app.nodes["do-favor"]?.symbol == "star.fill" }) else {
        return "missing favorite"
      }
      app.control(copy, 0)
      guard await wait({ NativeClipboard.text == "→" }) else {
        return "copy character " + app.issue
      }
      try? await Task.sleep(for: .milliseconds(800))
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
            let window = app.desktopWindow,
            let data = try await composedImage(window).representation(using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          guard editor(sceneWindow)?.text == "U+2192" else { return "search lost after selection" }
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "character capture" }
          }
        #endif
      } catch { return "character capture failed" }
      return nil
    }

    /// A calculation is still there after another start.
    func checkCalculations() async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(65))
        }
        return false
      }
      guard environment["XDG_DATA_HOME"] != nil else { return "missing test profile" }
      open("calculator")
      let calculator = current
      guard await wait({ calculator.nodes["key-6"] != nil }) else { return "calculator startup" }
      if environment["BYO_CHECK_PHASE"] == "write" {
        for key in ["clear", "6", "multiply", "7", "equals"] {
          guard let button = calculator.nodes["key-" + key] else { return "missing key " + key }
          calculator.control(button, 0)
        }
        guard await wait({ calculator.nodes["result"]?["content"] == "42" }) else {
          return "calculator result"
        }
      } else {
        guard let history = calculator.nodes["do-tape"] else {
          return "calculator history action"
        }
        calculator.control(history, 0)
        guard
          await wait({
            calculator.nodes.values.contains {
              $0.id.hasPrefix("item-") && $0.id.hasSuffix("-r") && $0["content"] == "42"
            }
          }), let tape = calculator.nodes["tape"]
        else { return "missing saved calculation" }
        calculator.event(tape, "open", ["index": "0"])
        guard await wait({ calculator.nodes["result"]?["content"] == "42" }) else {
          return "restored result"
        }
      }
      return nil
    }
  }
#endif
