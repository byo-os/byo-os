#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkFields() async -> String? {
      let host = Host()
      host.name = "field-check"
      let wire = Channel()
      host.channel = wire
      var messages = ""
      func wait(_ condition: () -> Bool) async -> Bool {
        let file = wire.input.fileHandleForReading
        for _ in 0..<100 {
          var fd = pollfd(fd: file.fileDescriptor, events: Int16(POLLIN), revents: 0)
          if poll(&fd, 1, 0) > 0 {
            messages += String(decoding: file.availableData, as: UTF8.self)
          }
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(40))
        }
        return false
      }
      func send(_ body: String) {
        host.apply(Data("\u{1b}_B\(body)\n\u{1b}\\".utf8))
      }
      send(
        """
        +app-window w title="Text fields" {
          +view stack class="w-full flex-col gap-4 p-4" {
            +view container class="w-full flex-col gap-2" events="keydown capture" {
              +text caption content="Message"
              +text-field draft class="w-full max-h-24" multiline grow submit rows=1 enter=send events=input placeholder="Write a message"
            }
            +text label content="Address"
            +text-field address class="w-full max-h-20" multiline grow submit rows=1 events="input,change" purpose=url capitals=none enter=go placeholder="Enter an address"
          }
        }
        """)
      guard let root = host.nodes["stack"] else { return "field tree " + host.issue }
      #if os(macOS)
        let window = NSWindow(
          contentRect: NSRect(x: 0, y: 0, width: 360, height: 400), styleMask: [.titled],
          backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let surface = NSHostingView(rootView: Box(node: root).environmentObject(host))
        surface.sizingOptions = []
        surface.frame = NSRect(x: 0, y: 0, width: 360, height: 400)
        window.contentView = surface
        window.setContentSize(NSSize(width: 360, height: 400))
        window.orderBack(nil)
        defer { window.close() }
      #else
        current = host
      #endif
      func height() -> CGFloat {
        #if os(macOS)
          host.editors["draft"]?.view?.enclosingScrollView?.bounds.height ?? 0
        #else
          host.editors["draft"]?.view?.bounds.height ?? 0
        #endif
      }
      guard await wait({ height() > 0 && host.editors["address"]?.view != nil }),
        let draft = host.editors["draft"], let field = draft.view as? DocumentTextView,
        let address = host.editors["address"], let url = address.view as? DocumentTextView
      else { return "mount " + String(describing: host.editors.keys) }
      let initial = height()
      guard initial < 60, draft.submitReceiver?.id == "container" else {
        return "initial \(initial)"
      }
      draft.command("insert", ["text": "Orchard 🍐"])
      #if os(macOS)
        field.insertNewline(nil)
      #else
        guard url.keyboardType == .URL, url.returnKeyType == .go,
          url.autocapitalizationType == .none,
          url.autocorrectionType == .no, field.returnKeyType == .send
        else { return "keyboard traits" }
        field.insertText("\n")
      #endif
      guard
        await wait({
          messages.contains("!keydown") && messages.contains("key=Enter")
            && messages.contains("target=draft")
        }),
        draft.storage?.string == "Orchard 🍐"
      else { return "return " + messages.suffix(230) }
      draft.command("newline", [:])
      guard await wait({ height() > initial + 5 }) else {
        return "newline \(height()) from \(initial)"
      }
      draft.command(
        "insert", ["text": String(repeating: "A long line of wrapped fruit. ", count: 28)])
      guard await wait({ abs(height() - 96) < 1 }) else { return "cap \(height())" }
      draft.command("select", ["by": "all"])
      draft.command("insert", ["text": "Orchard 🍐\nPick up apples\nMake a pie"])
      guard await wait({ height() < 96 && height() > initial }) else {
        let measured = draft.fieldSize(ProposedViewSize(width: field.bounds.width, height: nil))
        return
          "shrink \(height()) initial=\(initial) editor=\(field.bounds) intrinsic=\(String(describing:measured)) length=\(draft.storage?.length ?? -1) active=\(host.editors["draft"] === draft)"
      }
      #if os(macOS)
        let normal = height()
        window.setContentSize(NSSize(width: 105, height: 400))
        guard await wait({ field.bounds.width < 100 && height() > normal }) else {
          return "narrow \(field.bounds) \(height())"
        }
        window.setContentSize(NSSize(width: 360, height: 400))
        guard await wait({ field.bounds.width > 290 && height() == normal }) else {
          return "wide \(field.bounds) \(height())"
        }
      #endif
      address.command("insert", ["text": "example.org"])
      #if os(macOS)
        url.insertNewline(nil)
      #else
        url.insertText("\n")
      #endif
      guard await wait({ messages.contains("!change") && messages.contains("entered") }),
        messages.components(separatedBy: "!keydown").count == 2
      else { return "change " + messages.suffix(200) }
      let remount = TextSession(draft.node)
      let fresh = PlatformText()
      remount.update(host, draft.node, fresh)
      guard remount.storage?.string == draft.storage?.string, remount.selection == draft.selection
      else { return "draft remount" }
      return nil
    }
  }
#endif
