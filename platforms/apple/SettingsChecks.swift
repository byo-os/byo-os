#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  #if os(macOS)
    final class LiveRow: NSView {
      var key = ""
      var rowScheme: ColorScheme?
      var primary: Color.Resolved?
      var visible: Bool {
        window != nil && !isHiddenOrHasHiddenAncestor && bounds.height > 0
          && visibleRect.height >= bounds.height - 1 && visibleRect.width > 0
      }
    }
    struct RowProbe: NSViewRepresentable {
      let host: Host, key: String
      func makeNSView(context: Context) -> LiveRow {
        let view = LiveRow()
        host.testRows.add(view)
        return view
      }
      func updateNSView(_ view: LiveRow, context: Context) {
        view.key = key
        view.rowScheme = context.environment.colorScheme
        view.primary = Color.primary.resolve(in: context.environment)
      }
    }
  #else
    final class LiveRow: UIView {
      var key = ""
      var rowScheme: ColorScheme?
      var primary: Color.Resolved?
      var visible: Bool {
        guard window != nil, !bounds.isEmpty else { return false }
        var parent = superview
        while let view = parent {
          if view.isHidden || view.alpha == 0 { return false }
          if let scroll = view as? UIScrollView {
            let rect = convert(bounds, to: scroll)
            let viewport = scroll.bounds.inset(by: scroll.adjustedContentInset)
            return viewport.intersection(rect).height >= rect.height - 1
              && viewport.intersects(rect)
          }
          parent = view.superview
        }
        return false
      }
    }
    struct RowProbe: UIViewRepresentable {
      let host: Host, key: String
      func makeUIView(context: Context) -> LiveRow {
        let view = LiveRow()
        view.isUserInteractionEnabled = false
        host.testRows.add(view)
        return view
      }
      func updateUIView(_ view: LiveRow, context: Context) {
        view.key = key
        view.rowScheme = context.environment.colorScheme
        view.primary = Color.primary.resolve(in: context.environment)
      }
    }
  #endif

  extension RowProbe {
    static let indexTest = requestedCheck == "letters"
    static let enabled =
      ["appearance", "sorting", "sorted", "following", "editing"].contains(requestedCheck ?? "")
  }

  @MainActor extension Library {
    private func checkReading(_ prefs: Host) async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<110 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(90))
        }
        return false
      }
      let look = NativeAppearance.shared
      prefs.probeFrames = true
      defer {
        prefs.probeFrames = false
        prefs.testFrames.removeAll()
        prefs.testColors.removeAll()
      }
      func height() -> CGFloat { prefs.testFrames["light-label"]?.height ?? 0 }
      guard await wait({ height() > 0 }), let slider = prefs.nodes["text-scale"] else {
        return "missing preferences label or slider " + String(prefs.testFrames.count) + " "
          + String(prefs.nodes["text-scale"] != nil)
      }
      let normal = height()
      prefs.control(slider, 2, "1.3")
      guard await wait({ prefs.nodes["scale-row"]?["note"] == "130%" }), look.reading.scale == 1
      else { return "text size preview" }
      prefs.control(slider, 3, "1.3")
      guard await wait({ look.reading.scale == 1.3 && height() > normal * 1.1 }) else {
        return "text size \(normal) to \(height()) at \(look.reading.scale)"
      }
      #if os(macOS)
        print("Measured label", normal, height())
      #endif
      func contrast() -> Bool {
        #if os(macOS)
          return prefs.testColors["light-label"] == Color.primary
        #else
          return sceneWindow?.traitCollection.accessibilityContrast == .high
        #endif
      }
      for on in [true, false, true] {
        guard let motion = prefs.nodes["reduced-motion"] else { return "missing motion switch" }
        prefs.control(motion, 3, String(on))
        guard
          await wait({
            look.reading.reduceMotion == on && prefs.nodes[motion.id]?.has("checked") == on
          })
        else {
          return "reduced motion \(on) in \(look.reading)"
        }
        guard let control = prefs.nodes["contrast"] else { return "missing contrast switch" }
        prefs.control(control, 3, String(on))
        guard
          await wait({
            look.reading.highContrast == on
              && prefs.testColors["light-label"] == (on ? Color.primary : Color.secondary)
              && (!on || contrast())
          })
        else {
          return "high contrast \(on) in \(look.reading)"
        }
      }
      return nil
    }
    /// Task Manager and Settings write, then both and Configuration Editor
    /// read it as processes of their own.
    func checkSettings(_ step: String) async -> String? {
      guard let home = environment["XDG_CONFIG_HOME"] else { return "missing test profile" }
      func saved() -> String {
        (try? String(contentsOfFile: home + "/byo-os/settings/task-manager.toml", encoding: .utf8))
          ?? ""
      }
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<150 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(100))
        }
        return false
      }
      guard IconChoice.resolve("sf:folder.fill fd:folder") == .symbol("folder.fill"),
        IconChoice.resolve("fd:folder sf:folder.fill") == .symbol("folder"),
        IconChoice.resolve("sf:not.a.real.symbol fd:folder-open") == .symbol("folder.fill"),
        IconChoice.resolve("mime:inode/directory;role=home") == .symbol("house"),
        IconChoice.resolve("app:apps:config-editor") == .symbol("slider.horizontal.3"),
        IconChoice.resolve("emoji:🍐 sf:folder") == .emoji("🍐"),
        IconChoice.resolve("edit-copy-symbolic") == .symbol("doc.on.doc")
      else { return "native icon fallback" }
      let look = NativeAppearance.shared
      guard await wait({ look.ready }) else { return "appearance missing" }
      func visible(_ host: Host, _ scheme: ColorScheme) -> Bool {
        guard host.channel?.sceneScheme == scheme else { return false }
        #if os(macOS)
          return host.desktopWindow?.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua])
            == (scheme == .dark ? .darkAqua : .aqua)
        #else
          return sceneWindow?.traitCollection.userInterfaceStyle
            == (scheme == .dark ? .dark : .light)
        #endif
      }
      func sorted(_ down: Bool) -> Bool {
        current.nodes.values.contains {
          $0.kind == "list-view" && $0["sort"] == "memory" && $0.has("descending") == down
        }
      }
      if step == "sorting" {
        guard look.scheme == nil, look.accent == nil else {
          return "unexpected appearance override"
        }
        if let issue = await checkTable() { return issue }
        guard
          await wait({
            saved().contains("descending = true") && saved().contains("sort = \"memory\"")
          })
        else { return "missing saved sort " + saved() }
        #if os(macOS)
          guard saved().contains("cpu=137") else { return "missing saved widths " + saved() }
        #endif
        return nil
      }
      if step == "appearance" {
        guard look.scheme == nil, look.accent == nil else { return "unexpected appearance" }
        open("preferences")
        let prefs = current
        if prefs.phone {
          guard await wait({ prefs.nodes["to-looks"] != nil }), let page = prefs.nodes["to-looks"]
          else { return "missing appearance page" }
          prefs.control(page, 0)
          guard await wait({ prefs.nodes["nav"]?["route"] == "/looks" }) else {
            return "appearance navigation"
          }
        }
        guard await wait({ prefs.nodes["scheme-light"] != nil && prefs.nodes["accent-1"] != nil }),
          let light = prefs.nodes["scheme-light"]
        else {
          return "missing appearance controls " + prefs.issue + " "
            + prefs.nodes.keys.sorted().prefix(16).joined(separator: ",")
        }
        #if os(macOS)
          func sample(_ mode: String) async {
            guard let base = environment["BYO_CHECK_CAPTURE"], !base.isEmpty,
              let window = prefs.desktopWindow
            else { return }
            try? await Task.sleep(for: .milliseconds(400))
            guard let image = try? await composedImage(window),
              let data = image.representation(using: .png, properties: [:])
            else { return }
            try? data.write(to: URL(fileURLWithPath: base + "-" + mode + ".png"))
          }
        #endif
        func sidebar(_ scheme: ColorScheme) -> Bool {
          guard !prefs.phone else { return true }
          return prefs.testRows.allObjects.contains { row in
            guard row.visible, row.rowScheme == scheme, let color = row.primary,
              prefs.nodes[row.key]?.kind == "source-item"
            else { return false }
            #if os(macOS)
              guard
                row.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua])
                  == (scheme == .dark ? .darkAqua : .aqua)
              else { return false }
            #else
              guard row.traitCollection.userInterfaceStyle == (scheme == .dark ? .dark : .light)
              else { return false }
            #endif
            let value = (color.red + color.green + color.blue) / 3
            let correct = scheme == .dark ? value > 0.8 : value < 0.2
            if correct { print("Mounted sidebar", row.key, scheme, color) }
            return correct
          }
        }
        prefs.event(light, "pointerdown")
        guard await wait({ look.scheme == .light && visible(prefs, .light) }),
          let dark = prefs.nodes["scheme-dark"]
        else {
          return "light appearance " + String(describing: look.scheme) + " scene "
            + String(describing: prefs.channel?.sceneScheme)
        }
        guard await wait({ sidebar(.light) }) else { return "light sidebar foreground" }
        #if os(macOS)
          await sample("light")
        #endif
        prefs.event(dark, "pointerdown")
        guard await wait({ look.scheme == .dark && visible(prefs, .dark) }),
          let blue = prefs.nodes["accent-1"]
        else { return "dark appearance" }
        guard await wait({ sidebar(.dark) }) else { return "dark sidebar foreground" }
        #if os(macOS)
          await sample("dark")
        #endif
        prefs.event(blue, "pointerdown")
        guard
          await wait({ look.accent == "#3b82f6" && prefs.nodes["accent-row"]?["note"] == "Blue" })
        else { return "accent selection" }
        return await checkReading(prefs)
      }
      guard look.reading == Reading(scale: 1.3, reduceMotion: true, highContrast: true) else {
        return "reading after relaunch " + String(describing: look.reading)
      }
      guard look.scheme == .dark, look.accent == "#3b82f6" else {
        return "appearance after relaunch"
      }
      if step == "sorted" || step == "following" {
        open("task-manager")
        guard await wait({ sorted(true) && visible(self.current, .dark) }) else {
          return "sort after restart " + saved()
        }
        #if os(macOS)
          guard
            await wait({
              self.current.nodes.values.contains { $0["columns"].contains("cpu=CPU 137 right") }
            })
          else { return "width after restart " + saved() }
        #endif
        guard step == "following" else { return nil }
        // Configuration Editor changes it in another process, and takes it back.
        let ready = environment["BYO_CHECK_READY"] ?? ""
        FileManager.default.createFile(atPath: ready, contents: nil)
        guard await wait({ sorted(false) }) else { return "edit in another process " + saved() }
        guard await wait({ sorted(true) }) else { return "undo in another process " + saved() }
        return nil
      }
      open("config-editor")
      let editor = current
      editor.probeFrames = true
      defer {
        editor.probeFrames = false
        editor.testFrames.removeAll()
      }
      func address() -> Node? { editor.nodes.values.first { $0.id.hasPrefix("address-") } }
      func rows() -> Node? {
        editor.nodes.values.first { $0.kind == "list-view" && $0.id.hasPrefix("rows-") }
      }
      guard await wait({ address() != nil && rows() != nil }), let field = address()
      else {
        return "catalogue " + editor.issue + " "
          + editor.nodes.keys.sorted().prefix(18).joined(separator: ",")
      }
      editor.event(field, "change", ["value": "task-manager.descending", "entered": true])
      guard
        await wait({
          address()?["value"].contains("task-manager") == true
            && Int(rows()?["selected"] ?? "") != nil
        }),
        let list = rows()
      else {
        return "locating key " + (address()?["value"] ?? "-") + " " + (rows()?["selected"] ?? "-")
      }
      if !editor.phone {
        guard let index = Int(editor.nodes["tree"]?["selected"] ?? ""), index > 0 else {
          return "missing sidebar selection"
        }
        func visibleRow(_ row: Int) -> Bool {
          editor.testRows.allObjects.contains { $0.key == "t-\(row)" && $0.visible }
        }
        func visibleIDs() -> String {
          editor.testRows.allObjects.filter { $0.visible }.map { $0.key }.sorted().joined(
            separator: ",")
        }
        guard await wait({ visibleRow(index) }) else {
          return "sidebar address jump \(index) visible \(visibleIDs())"
        }
        editor.applyListMessage("tree", kind: "reveal", value: "0")
        guard await wait({ visibleRow(0) && editor.reveal["tree"] == nil }),
          editor.nodes["tree"]?["selected"] == String(index)
        else { return "reveal changed selection or missed first row " + visibleIDs() }
        editor.applyListMessage("tree", kind: "select", value: String(index))
        guard await wait({ visibleRow(index) && editor.reveal["tree"] == nil }),
          editor.selections["tree"] == String(index)
        else { return "select failed to scroll back " + visibleIDs() }
      }
      editor.event(list, "open", ["index": list["selected"]])
      guard await wait({ saved().contains("descending = false") }) else {
        return "live edit " + saved()
      }
      // Leave time for whoever follows it to see this state.
      try? await Task.sleep(for: .milliseconds(1200))
      // The file can change before the editor has enabled Undo.
      guard await wait({ editor.nodes["menu-undo"]?.has("disabled") == false }),
        let undo = editor.nodes["menu-undo"]
      else { return "undo is disabled" }
      editor.event(undo, "activate")
      guard await wait({ saved().contains("descending = true") })
      else { return "undo " + saved() }
      if !editor.phone {
        // Rebuild the list without the frame-probing modifier. Check the
        // actual mounted cells, since recycled cells can leave old frames.
        editor.probeFrames = false
        try? await Task.sleep(for: .milliseconds(450))
        guard let index = Int(editor.nodes["tree"]?["selected"] ?? ""),
          await wait({
            editor.testRows.allObjects.contains { $0.key == "t-\(index)" && $0.visible }
          })
        else {
          let visible = editor.testRows.allObjects.filter { $0.visible }.map(\.key).sorted()
          return "sidebar after remount " + (editor.nodes["tree"]?["selected"] ?? "-")
            + " visible " + visible.joined(separator: ",")
        }
      }
      if editor.phone {
        guard
          await wait({
            let frames = editor.testFrames
            guard let panel = frames["details"], let facts = frames["details-facts"],
              let about = frames["details-about"], let actions = frames["details-do"]
            else { return false }
            return facts.height > 0 && about.maxY <= facts.minY + 1
              && panel.maxY >= facts.maxY && about.maxX <= actions.minX + 1
          })
        else {
          return "details overflow "
            + String(describing: editor.testFrames.filter { $0.key.hasPrefix("details") })
        }
      }
      return nil
    }
  }
#endif
