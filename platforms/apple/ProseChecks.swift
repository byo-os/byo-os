#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  extension Library {
    @MainActor func checkLinks() async -> String? {
      let specimen = Node([
        "kind": "text", "id": "sample",
        "props": [
          "content": "A🪴BCD", "spans": "1-4 font-bold, 2-5 underline, 3-4 line-through",
          "marks": "2-3 bg-warning/70, 9-12 bg-selected",
        ],
      ])
      let rich = specimen.styledText(FontFiles(), Reading(), .light, unit: 1)
      func has(_ key: NSAttributedString.Key, _ at: Int) -> Bool {
        rich.attribute(key, at: at, effectiveRange: nil) != nil
      }
      guard !has(.underlineStyle, 2), has(.underlineStyle, 3), has(.backgroundColor, 3),
        !has(.backgroundColor, 4), has(.strikethroughStyle, 4),
        !has(.strikethroughStyle, 5), has(.underlineStyle, 5),
        let bold = rich.attribute(.font, at: 3, effectiveRange: nil) as? PlatformFont,
        let plain = rich.attribute(.font, at: 5, effectiveRange: nil) as? PlatformFont,
        bold.fontName != plain.fontName
      else { return "scalar span boundaries" }

      open("help")
      let host = current
      host.probeFrames = true
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(70))
        }
        return false
      }
      guard
        await wait({ host.nodes["search"] != nil && (host.testFrames["body"]?.width ?? 0) > 100 }),
        let search = host.nodes["search"]
      else { return "guide search" }
      let query = "Copy, drag and share"
      host.control(search, 2, query)
      host.control(search, 4, query)
      guard
        await wait({
          host.nodes["rows-found-0-title"]?.title == query
            && (host.testFrames["open-0"]?.width ?? 0) > 60
        }), let row = host.nodes["open-0"]
      else { return "guide results " + (host.nodes["rows-found-0-title"]?.title ?? "-") }
      host.event(row, "click")
      func paragraph() -> Node? {
        host.nodes.values.first {
          $0.kind == "text" && $0.title.contains("See Clipboard") && $0.has("spans")
        }
      }
      var prior = CGRect.zero
      var stable = 0
      guard
        await wait({
          guard let layout = host.prose[paragraph()?.id ?? ""],
            layout.view.window != nil, layout.frame.height > 10
          else { return false }
          stable = prior == layout.frame ? stable + 1 : 0
          prior = layout.frame
          return stable >= 5
        }),
        let n = paragraph(), let layout = host.prose[n.id],
        let parent = n.parent.flatMap({ host.nodes[$0] }),
        let word = n.title.range(of: "Clipboard")
      else {
        return "help paragraph " + String(host.prose.count) + " " + (paragraph()?.id ?? "-") + " "
          + (host.nodes["name"]?.title ?? "-") + " " + (host.nodes["search"]?["value"] ?? "-") + " "
          + host.issue
      }
      let index = n.title[..<word.lowerBound].unicodeScalars.count + 3
      guard let box = layout.caret(index) else { return "link position" }
      let point = CGPoint(x: box.minX + 0.2, y: box.midY)
      guard let (id, at) = host.textAt(point, in: parent.id), id == n.id, abs(at - index) <= 1
      else {
        let hit = host.textAt(point, in: parent.id)
        return
          "link layout expected \(index), got \(String(describing:hit)) in \(layout.frame) at \(box)"
      }
      #if os(iOS)
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .milliseconds(500))
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          for _ in 0..<200 {
            if FileManager.default.fileExists(atPath: file.path + ".captured") { break }
            try? await Task.sleep(for: .milliseconds(60))
          }
        }
      #endif
      host.event(
        parent, "click", ["client-x": String(Double(point.x)), "client-y": String(Double(point.y))])
      guard
        await wait({
          host.nodes.values.contains(where: { $0.title.contains("Paste what you copied earlier") })
        })
      else { return "help link " + parent.id + " " + String(at) + " " + n["spans"] + host.issue }
      guard let menu = host.nodes["contents"], let choices = menu.record["options"] as? [[String]],
        let last = choices.last, last.count == 2, menu["placeholder"] == "Contents"
      else { return "guide contents menu" }
      host.control(menu, 3, last[0])
      guard
        await wait({
          guard let heading = host.measured.first(where: { $0.key.hasPrefix("piece-") }),
            let page = host.measured.first(where: { $0.key.hasSuffix("-width") })
          else { return false }
          return heading.value.minY > page.value.minY && heading.value.height > 0
        })
      else { return "guide heading measurement " + String(describing: host.measured) }
      return nil
    }
  }
#endif
