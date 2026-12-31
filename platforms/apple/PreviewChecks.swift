#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  extension Library {
    @MainActor func checkDocumentPreview() async -> String? {
      let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      let dir = base.appendingPathComponent("Orchard")
      let file = dir.appendingPathComponent("Field Notes.txt")
      let line = "Orchard\tMünchen · 東京"
      let expected = "Orchard    München · 東京"
      let text = (1...320).map { "\($0)   " + line }.joined(separator: "\r\n")
      do {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try Data(text.utf8).write(to: file)
      } catch { return "preview fixture \(error)" }
      defer { try? FileManager.default.removeItem(at: base) }
      open("disk-usage", arguments: [dir.path])
      let host = current
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<140 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(70))
        }
        return false
      }
      host.probeFrames = true
      guard await wait({ host.nodes["list"]?["count"] == "2" }), let list = host.nodes["list"]
      else {
        return "preview scan " + (host.nodes["list"]?["count"] ?? "-") + host.issue
      }
      #if os(iOS)
        if host.phone {
          guard let kinds = host.nodes["kinds"],
            await wait({ !host.children(kinds).isEmpty }), let first = host.children(kinds).first
          else { return "preview categories" }
          host.chooseSource(kinds, first, 0)
          guard
            await wait({
              guard let frame = host.testFrames["list"], let window = sceneWindow else {
                return false
              }
              return frame.intersection(window.bounds).width > 100 && frame.height > 50
            })
          else { return "compact results " + String(describing: host.testFrames["list"]) }
        }
      #endif
      // Disk Usage defaults to allocated space, including partially filled blocks.
      var metadata = stat()
      guard
        file.withUnsafeFileSystemRepresentation({ path in
          guard let path else { return false }
          return lstat(path, &metadata) == 0
        })
      else { return "preview file metadata" }
      let total = String(
        format: "%.1f KB", locale: Locale(identifier: "en_US_POSIX"),
        Double(metadata.st_blocks) * 512 / 1000)
      guard
        await wait({
          host.nodes["row0-size"]?["content"] == total
            && host.nodes["row1-size"]?["content"] == total
        })
      else {
        let folder = host.nodes["row0-size"]?.title ?? "-"
        let entry = host.nodes["row1-size"]?.title ?? "-"
        return "preview totals \(folder), \(entry), expected \(total)"
      }
      host.event(list, "select", ["selected": "1", "current": "1"])
      guard
        await wait({
          host.nodes["do-look"]?.has("disabled") == false
            || host.nodes["menu-look"]?.has("disabled") == false
        }),
        let parent = host.nodes["list-around"]
      else { return "preview selection" }
      host.focused = parent.id
      guard host.routeKey(AppleKey(.space, characters: " ", modifiers: [])),
        await wait({
          host.modal?.id == "look"
            && host.nodes["look-file"]?["path"].hasSuffix(file.lastPathComponent) == true
        })
      else {
        return "preview open " + (host.keyTarget("keydown")?.id ?? "-") + " "
          + (host.modal?.id ?? "-")
      }
      #if os(macOS)
        typealias ViewType = NSView
        func root() -> ViewType? { host.desktopWindow?.attachedSheet?.contentView }
      #else
        typealias ViewType = UIView
        func root() -> ViewType? {
          var controller = sceneWindow?.rootViewController
          while let presented = controller?.presentedViewController { controller = presented }
          return controller?.viewIfLoaded
        }
      #endif
      func nativeText(_ view: ViewType?) -> String? {
        guard let view else { return nil }
        #if os(macOS)
          if let editor = view as? NSTextView, !editor.isEditable, editor.isSelectable,
            editor.window != nil, editor.visibleRect.width > 50
          {
            return editor.string
          }
        #else
          if let editor = view as? UITextView, !editor.isEditable, editor.isSelectable,
            !editor.isHidden, editor.window != nil, editor.bounds.width > 50
          {
            return editor.text
          }
        #endif
        for part in view.subviews {
          if let result = nativeText(part) { return result }
        }
        return nil
      }
      func mountedText() -> String? {
        if let text = nativeText(root()) { return text }
        #if os(iOS)
          for window in sceneWindow?.windowScene?.windows ?? [] where !window.isHidden {
            if let text = nativeText(window) { return text }
          }
        #endif
        return nil
      }
      guard await wait({ mountedText()?.hasPrefix("1   " + expected) == true }),
        let rendered = mountedText(),
        rendered.components(separatedBy: "\n").count == 300, rendered.hasSuffix("300   " + expected)
      else {
        return "native excerpt " + String(mountedText()?.prefix(60) ?? "-")
          + String(describing: root()?.bounds) + " " + host.issue
      }
      #if os(iOS)
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .milliseconds(600))
          let status = FileManager.default.temporaryDirectory.appendingPathComponent(
            "byo-smoke.txt")
          try? "preview".write(to: status, atomically: true, encoding: .utf8)
          for _ in 0..<200 {
            if FileManager.default.fileExists(atPath: status.path + ".captured") { break }
            try? await Task.sleep(for: .milliseconds(60))
          }
        }
      #endif
      guard host.keyTarget("keydown")?.id == "look-body",
        host.routeKey(AppleKey(.escape, characters: "", modifiers: [])),
        await wait({ host.modal == nil && host.nodes["look-file"] == nil })
      else { return "preview close" }
      return nil
    }
    @MainActor func checkMagnification(_ host: Host) async -> String? {
      #if os(macOS)
        typealias ViewType = NSView
        let root = host.desktopWindow?.contentView
      #else
        typealias ViewType = UIView
        let root = sceneWindow
      #endif
      func find(_ view: ViewType?) -> PreviewScroll? {
        guard let view, !view.isHidden else { return nil }
        if let scroll = view as? PreviewScroll, scroll.window != nil, !scroll.bounds.isEmpty {
          #if os(macOS)
            if !scroll.visibleRect.isEmpty { return scroll }
          #else
            if let root,
              scroll.convert(scroll.bounds, to: root).contains(
                CGPoint(x: root.bounds.midX, y: root.bounds.midY))
            {
              return scroll
            }
          #endif
        }
        for part in view.subviews {
          if let match = find(part) { return match }
        }
        return nil
      }
      for _ in 0..<120 {
        if find(root) != nil { break }
        try? await Task.sleep(for: .milliseconds(50))
      }
      try? await Task.sleep(for: .milliseconds(400))
      guard let scroll = find(root) else { return "missing native zoom surface" }
      #if os(macOS)
        guard let canvas = scroll.documentView, canvas.bounds.width > 10, canvas.bounds.height > 10
        else { return "empty Mac preview" }
        let middle = CGPoint(x: canvas.bounds.midX, y: canvas.bounds.midY)
        guard scroll.magnification == 1, scroll.contentView.bounds.contains(middle) else {
          return "Mac preview fit"
        }
        scroll.toggle(at: middle)
        guard abs(scroll.magnification - 2.5) < 0.01 else { return "Mac preview zoom" }
        let start = scroll.contentView.bounds.origin
        scroll.contentView.scroll(to: .zero)
        guard scroll.contentView.bounds.origin != start else { return "Mac preview pan" }
        scroll.toggle(at: middle)
        guard scroll.magnification == 1 else { return "Mac preview reset" }
      #else
        let size = scroll.contentSize
        guard size.width > 10, size.height > 10, scroll.zoomScale == 1,
          size.width <= scroll.bounds.width + 1, size.height <= scroll.bounds.height + 1
        else { return "iOS preview fit \(size) \(scroll.bounds)" }
        let middle = CGPoint(x: size.width / 2, y: size.height / 2)
        scroll.toggle(at: middle, animated: false)
        try? await Task.sleep(for: .milliseconds(240))
        guard abs(scroll.zoomScale - 2.5) < 0.01, scroll.panGestureRecognizer.isEnabled,
          abs(scroll.bounds.midX - middle.x * 2.5) < 2, abs(scroll.bounds.midY - middle.y * 2.5) < 2
        else { return "iOS preview zoom \(scroll.zoomScale) \(scroll.bounds) \(size)" }
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-smoke.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          for _ in 0..<200 {
            if FileManager.default.fileExists(atPath: file.path + ".captured") { break }
            try? await Task.sleep(for: .milliseconds(60))
          }
        }
        let start = scroll.contentOffset
        scroll.setContentOffset(
          CGPoint(x: -scroll.contentInset.left, y: -scroll.contentInset.top), animated: false)
        guard scroll.contentOffset != start else { return "iOS preview pan" }
        scroll.toggle(at: middle, animated: false)
        guard scroll.zoomScale == 1, !scroll.panGestureRecognizer.isEnabled else {
          return "iOS preview reset"
        }
      #endif
      return nil
    }
  }
#endif
