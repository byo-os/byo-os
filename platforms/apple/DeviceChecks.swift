#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkDevices() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<500 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }

      open("device-info", arguments: ["displays"])
      let host = current
      guard await wait({ host.publishedDisplays["main"] != nil }) else { return "no display" }
      #if os(macOS)
        guard let screen = NSScreen.screens.first, await wait({ host.desktopWindow != nil }),
          let window = host.desktopWindow
        else { return "display window" }
        let size = screen.frame.size
        guard host.publishedDisplays.count == NSScreen.screens.count else { return "display count" }
      #else
        guard let screen = sceneWindow?.windowScene?.screen else { return "scene" }
        let size = screen.bounds.size
        let device = UIDevice.current.userInterfaceIdiom == .pad ? "tablet" : "phone"
        guard host.publishedDisplays["main"]?.contains("device=" + device) == true else {
          return "device type"
        }
      #endif
      guard
        await wait({ host.hardware.tokens.count == 2 && host.hardware.snapshot["links"] != nil })
      else { return "missing network or battery subscription" }
      if host.hardware.snapshot["battery"] != nil {
        guard await wait({ host.nodes["section-battery"] != nil }) else {
          return "battery not presented"
        }
      }
      #if os(iOS)
        guard DisplayInfo.orientation(.landscapeRight) == " orientation=landscape-left",
          DisplayInfo.orientation(.landscapeLeft) == " orientation=landscape-right",
          DisplayInfo.orientation(.portraitUpsideDown) == " orientation=upside-down",
          DisplayInfo.orientation(.portrait).isEmpty
        else { return "device turn" }
        let native = screen.nativeBounds.size
        let w =
          size.width > size.height
          ? max(native.width, native.height) : min(native.width, native.height)
        let h =
          size.width > size.height
          ? min(native.width, native.height) : max(native.width, native.height)
        guard await wait({ rows().contains("\(Int(w)) × \(Int(h))") }) else {
          return "native pixels"
        }
      #endif
      let logical = "\(Int(size.width)) × \(Int(size.height))"
      func rows() -> [String] {
        host.nodes.values.filter { $0.id.hasPrefix("rows-displays-") && $0.kind == "text" }.map {
          $0.title
        }
      }
      // The inventory adds the refresh rate asynchronously.
      func hasSize() -> Bool {
        rows().contains { $0 == logical || $0.hasPrefix(logical + " @ ") }
      }
      guard await wait({ hasSize() && rows().contains("Resolution") }) else {
        return "display rows \(rows().prefix(12)) \(host.publishedDisplays) \(host.issue)"
      }
      #if os(macOS)
        let before = host.publishedDisplays
        var frame = window.frame
        frame.size.width += 32
        window.setFrame(frame, display: true)
        try? await Task.sleep(for: .milliseconds(450))
        guard host.publishedDisplays == before else { return "window changed screen" }
        guard await wait(hasSize) else {
          return "resized rows \(rows().prefix(10))"
        }
      #endif
      try? await Task.sleep(for: .milliseconds(800))
      #if os(iOS)
        if sceneWindow?.traitCollection.horizontalSizeClass == .regular,
          host.wideSplits.values.contains(true), host.toolbarSplit == nil
        {
          return "wide navigation missing toolbar owner"
        }
      #endif
      #if os(macOS)
        func checkRows(_ view: NSView) -> String? {
          if let table = view as? NSTableView, table.numberOfRows > 0 {
            let first = table.convert(table.rect(ofRow: 0), to: nil)
            if first.maxY > window.contentLayoutRect.maxY + 1 {
              return
                "row above content \(first) \(window.contentLayoutRect) visible \(table.visibleRect)"
            }
          }
          for child in view.subviews {
            if let problem = checkRows(child) { return problem }
          }
          return nil
        }
        let clipped = window.contentView.flatMap(checkRows)
      #endif
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
            let data = try await composedImage(window).representation(
              using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "device capture" }
          }

        #endif
      } catch { return "device capture \(error)" }

      #if os(macOS)
        if let clipped { return clipped }
      #endif
      return nil
    }
  }
#endif
