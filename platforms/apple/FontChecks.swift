#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import CoreText

  extension Library {
    @MainActor func checkFontBook() async -> String? {
      func box(_ classes: String, phone: Bool = false) -> Node {
        Node(["kind": "view", "id": "insets", "props": ["class": classes]], phone: phone)
      }
      guard box("p-4 pb-safe-offset-4").contentInsets.bottom == 16,
        box("py-1.5 pb-safe-or-1.5").contentInsets.bottom == 6,
        box("pb-safe-or-page").contentInsets.bottom == 20,
        box("px-safe-top-or-3").contentInsets.leading == 12,
        box("h-3 desktop:h-safe-top").length("height") == 0,
        box("pb-5 phone:pb-safe-offset-1", phone: true).contentInsets.bottom == 4,
        box("pb-5 phone:pb-safe-offset-1").contentInsets.bottom == 20,
        box("absolute top-safe-offset-11").classes.contains("top-11")
      else { return "safe area spacing" }
      open("font-book")
      let host = current
      host.probeFrames = true
      func wait(_ test: () -> Bool) async -> Bool {
        for _ in 0..<300 {
          if test() { return true }
          try? await Task.sleep(for: .milliseconds(75))
        }
        return false
      }
      guard await wait({ (host.nodes["list"]?.number("count") ?? 0) > 0 }),
        let find = host.nodes["find"], let list = host.nodes["list"]
      else { return "font catalog " + host.issue }
      guard host.sidebarList(list) else { return "font list sidebar role" }
      guard
        await wait({
          guard let label = host.testFrames["shows-label"], let panel = host.testFrames["left-top"]
          else { return false }
          return label.minX - panel.minX >= 7
        })
      else {
        return "sample label inset " + String(describing: host.testFrames["shows-label"]) + " "
          + String(describing: host.testFrames["left-top"])
      }
      guard let choice = host.nodes["shows"], let box = host.testFrames["shows-box"],
        box.width > 50
      else { return "sample control" }
      #if os(macOS)
        func popup(_ view: NSView?) -> NSPopUpButton? {
          if let button = view as? NSPopUpButton, button.identifier?.rawValue == choice.id {
            return button
          }
          for child in view?.subviews ?? [] { if let button = popup(child) { return button } }
          return nil
        }
        guard let button = popup(host.desktopWindow?.contentView),
          abs(button.frame.width - box.width) <= 4,
          let custom = button.itemArray.firstIndex(where: {
            $0.representedObject as? String == "own"
          })
        else {
          return
            "native sample width \(String(describing:popup(host.desktopWindow?.contentView)?.frame)) vs \(box)"
        }
        button.selectItem(at: custom)
        _ = button.sendAction(button.action, to: button.target)
      #else
        host.control(choice, 3, "own")
      #endif
      guard await wait({ host.nodes["own-list"] != nil }) else { return "select custom sample" }
      host.control(choice, 3, "name")
      guard await wait({ host.nodes["own-list"] == nil }) else { return "restore sample" }
      host.event(find, "input", ["value": "Inter"])
      guard await wait({ host.nodes["item-0-name"]?.title == "Inter" }),
        let label = host.nodes["item-0-name"],
        let face = host.faces.resolve(label, size: 18),
        CTFontCopyFamilyName(face) as String == "Inter"
      else { return "named font " + (host.nodes["item-0-name"]?.title ?? "-") }
      host.event(list, "select", ["selected": "0", "current": "0"])
      func slider() -> Node? {
        host.nodes.values.first { $0.id.hasPrefix("axis-") && $0["label"] == "Weight" }
      }
      guard await wait({ slider() != nil && (host.testFrames["large"]?.height ?? 0) > 80 }),
        let weight = slider(), let sample = host.nodes["large"],
        let regular = host.faces.resolve(sample, size: sample.number("font-size")),
        CTFontCopyFamilyName(regular) as String == "Inter", CTFontGetSize(regular) >= 112,
        let assets = resources.resourceURL?.appendingPathComponent("Assets/fonts"),
        host.nodes.values.contains(where: { $0.kind == "font" && $0["path"].hasPrefix(assets.path) }
        )
      else {
        return "font specimen " + (host.nodes["large"]?["font-family"] ?? "-") + " "
          + String(describing: host.testFrames["large"]) + " " + host.issue
      }
      #if os(iOS)
        if sceneWindow?.traitCollection.horizontalSizeClass == .regular,
          host.nodes["pages"]?["panes"] == "both", host.wideSplits["pages"] == true,
          host.toolbarSplit == nil
        {
          return "nested font toolbar"
        }
      #endif
      host.control(weight, 2, "850")
      host.control(weight, 3, "850")
      guard await wait({ host.nodes["large"]?["font-weight"] == "850" }),
        host.nodes[weight.id]?.live?.committed == 850, let changed = host.nodes["large"],
        let bold = host.faces.resolve(changed, size: CTFontGetSize(regular))
      else { return "font axis input" }
      func outline(_ font: CTFont) -> CGPath? {
        var character: UniChar = 65
        var glyph: CGGlyph = 0
        guard CTFontGetGlyphsForCharacters(font, &character, &glyph, 1) else { return nil }
        return CTFontCreatePathForGlyph(font, glyph, nil)
      }
      guard let before = outline(regular), let after = outline(bold), before != after else {
        return "font outline unchanged " + changed["font-variation-settings"]
      }
      let scroll = "pane-specimen-scroll"
      let body = "pane-specimen"
      guard let last = host.nodes[body]?.children.last,
        await wait({ host.testFrames[last] != nil && host.testFrames[scroll] != nil })
      else {
        return "specimen layout"
      }
      host.pendingScroll[scroll] = ScrollTarget(CGPoint(x: 0, y: 100000))
      guard
        await wait({
          guard host.pendingScroll[scroll] == nil, let viewport = host.testFrames[scroll],
            let inner = host.testFrames[body], let row = host.testFrames[last]
          else { return false }
          return row.height > 0 && row.maxY <= viewport.maxY - 23 && row.minY >= viewport.minY
            && abs(inner.maxY - row.maxY - 24) < 2
        })
      else {
        return "specimen bottom " + last + " "
          + [last, body, scroll].map { String(describing: host.testFrames[$0]) }.joined(
            separator: " ")
      }
      #if os(macOS)
        if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
          let window = host.desktopWindow
        {
          try? await Task.sleep(for: .milliseconds(600))
          do {
            guard
              let data = try await composedImage(window).representation(
                using: .png, properties: [:])
            else { return "specimen capture" }
            try data.write(to: URL(fileURLWithPath: path))
          } catch { return "specimen capture" }
        }
      #else
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .milliseconds(600))
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          for _ in 0..<200 {
            if FileManager.default.fileExists(atPath: file.path + ".captured") { break }
            try? await Task.sleep(for: .milliseconds(60))
          }
        }
        if host.phone {
          guard let window = host.window, let id = host.stack(window).last,
            let pane = host.nodes[id]
          else { return "specimen page" }
          let bar = WindowBar(host: host, library: self)
          // The app has a button for that, and the system another one.
          guard host.nodes.values.contains(where: bar.isBack) else { return "back role" }
          guard !bar.items.contains(where: bar.isBack) else {
            return "duplicate navigation action"
          }
          host.control(pane, 5)
          guard await wait({ host.stack(window).isEmpty && host.nodes["list"] != nil })
          else { return "navigation back" }
        }
      #endif
      return nil
    }
  }
#endif
