#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkWrap() async -> String? {
      guard let profile = environment["XDG_DATA_HOME"] else { return "editor isolation" }
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      let folder = URL(fileURLWithPath: profile)
      try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
      let file = folder.appendingPathComponent("Orchard.txt")
      let first =
        "🍐 The orchard journal — Saturday morning. The first pears came off the old tree by the gate today. A few were still green, so we set them on the kitchen windowsill to ripen. The rest went into two shallow baskets, with a layer of newspaper between the fruit. By noon the rain had stopped and we could walk the lower rows again. There are enough apples for a pie, a small batch of cider and a bag to take to the neighbours. Next weekend we’ll bring the ladder and check the fruit on the highest branches. End"
      let body =
        first
        + "\n\nNext visit\n• Check the irrigation lines\n• Pick the late apples\n• Bring two empty baskets"
      do { try body.write(to: file, atomically: true, encoding: .utf8) } catch { return "fixture" }
      open("editor", document: file)
      let host = current
      func document() -> TextSession? {
        host.editors.values.first { $0.view?.window != nil && $0.storage?.string == body }
      }
      guard await wait({ document()?.node["wrap"] == "on" }),
        let field = document(), let view = field.view as? DocumentTextView,
        let index = field.node.id.dropFirst(4).split(separator: "-").first,
        let menu = host.nodes["do\(index)-wrap-m"]
      else { return "editor mount " + host.issue }
      func frame() -> CGRect {
        #if os(macOS)
          view.enclosingScrollView?.contentView.bounds ?? .zero
        #else
          view.bounds
        #endif
      }
      func width() -> CGFloat {
        #if os(macOS)
          view.frame.width
        #else
          view.contentSize.width
        #endif
      }
      func status() -> String {
        #if os(iOS)
          let info =
            "measured=\(view.unwrappedWidth ?? -1) container=\(view.textContainer.size.width) caret=\(view.caretRect(for:view.selectedTextRange!.end))"
        #else
          let info = ""
        #endif
        return
          "\(info) frame=\(frame()) width=\(width()) field=\(view.bounds) wrap=\(field.node["wrap"]) selection=\(field.selection) menu=\(menu.id) current=\(host.nodes[field.node.id]?["wrap"] ?? "-")"
      }
      guard
        await wait({ frame().height > 240 && frame().width > 240 && width() <= frame().width + 1 })
      else { return "wrapped " + status() }
      try? await Task.sleep(for: .milliseconds(450))
      field.selection = NSRange(location: first.utf16.count, length: 0)
      field.command("insert", ["text": "!"])
      let selected = field.selection
      guard await wait({ field.storage?.string.contains("End!") == true }) else { return "edit" }
      host.event(menu, "activate")
      guard
        await wait({
          field.node["wrap"] == "off" && width() > 2 * frame().width && frame().minX > 0
        }),
        field.selection == selected, host.editors[field.node.id] === field
      else { return "horizontal scroll " + status() }
      let wide = width()
      guard wide < 20000 else { return "unbounded " + status() }
      field.command("select", ["from": "0", "to": "0"])
      guard await wait({ abs(frame().minX) < 2 }) else { return "home " + status() }
      field.selection = selected
      guard await wait({ frame().minX > 0 }) else { return "end " + status() }
      host.event(menu, "activate")
      guard
        await wait({
          field.node["wrap"] == "on" && width() <= frame().width + 1 && abs(frame().minX) < 2
        }),
        field.selection == selected
      else { return "rewrap " + status() }
      field.command("undo", [:])
      guard await wait({ field.storage?.string == body }) else { return "undo " + status() }
      let extra = "\n• Pack a café lunch 🍎"
      let result = body + extra
      field.selection = NSRange(location: body.utf16.count, length: 0)
      field.command("insert", ["text": extra])
      guard let save = host.nodes["do\(index)-save-m"],
        let group = host.windowTabs, let original = host.activeTab(group)
      else { return "save command" }
      host.event(save, "activate")
      guard
        await wait({
          (try? Data(contentsOf: file)) == Data(result.utf8)
            && host.window?.title == file.lastPathComponent
        })
      else { return "saved contents " + (host.window?.title ?? host.issue) }
      host.event(group, "new")
      guard
        await wait({ host.windowTabs?["active"] != original.id && host.nodes[original.id] != nil })
      else { return "new document" }
      host.event(original, "close")
      guard await wait({ host.nodes[original.id] == nil && host.nodes[field.node.id] == nil })
      else { return "close saved document" }
      open("editor", document: file)
      guard
        await wait({
          host.editors.values.contains {
            $0 !== field && $0.view?.window != nil && $0.storage?.string == result
          }
        })
      else { return "reopen saved document " + host.issue }
      try? await Task.sleep(for: .milliseconds(400))
      return nil
    }
  }
#endif
