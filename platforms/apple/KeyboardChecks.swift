#if os(macOS) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor enum KeyboardChecks {
    static func routing() -> String? {
      func item(_ shortcut: String) -> KeyboardShortcut? {
        Node(["id": "command", "kind": "menu-item", "props": ["shortcut": shortcut]]).shortcut
      }
      guard item("Ctrl++")?.key == "+", item("Ctrl++")?.modifiers == .command,
        item("Control+Alt+Left")?.modifiers == [.control, .option],
        item("Alt+Left")?.key == "[", item("Alt+Left")?.modifiers == .command,
        item("Alt+Right")?.key == "]", item("Alt+F4")?.key == "q",
        item("Ctrl+PageDown")?.key == .pageDown, item("F5")?.key.character == "\u{f708}",
        item("Shift+Del")?.key == .deleteForward, item("bad+key") == nil,
        item("F99999999999999999999999") == nil
      else { return "menu key equivalents" }
      let headings = MenuHeadings(
        ["File", "A", "B", "B", "Actions", "C", "D", "E", "F", "G", "Run"].enumerated().map {
          index, title in
          Node([
            "id": String(index), "kind": "menu-item",
            "props": ["label": title, "standard": title == "File" ? "file" : ""],
            "children": title == "Run" ? [] : ["child"],
          ])
        })
      guard headings.standalone.map({ $0.title }) == ["A", "B", "C", "D", "E", "F"],
        headings.actions.map({ $0.title }) == ["B", "Actions", "G", "Run"]
      else { return "menu overflow" }
      let digit = AppleKey("6", characters: "6", modifiers: [])
      guard digit.code == "Digit6", digit.text == "6" else { return "physical digit" }
      let command = AppleKey("c", characters: "C", modifiers: [.command, .shift])
      let event = command.properties(target: "body", up: false, repeated: true)
      guard event["mod-meta"] as? Bool == true, event["mod-ctrl"] == nil, event["text"] == nil,
        event["repeat"] as? Bool == true, event["code"] as? String == "KeyC"
      else { return "command flags" }
      let host = Host()
      func put(
        _ kind: String, _ name: String, _ props: Object, _ children: [String] = [],
        parent: String? = nil
      ) {
        var record: Object = ["kind": kind, "id": name, "props": props, "children": children]
        record["parent"] = parent
        host.nodes[name] = Node(record)
      }
      let keys: Object = ["events": "keydown,keyup", "autofocus": true]
      put("app-window", "one", ["app-id": "test"], ["first"])
      put("app-window", "two", ["app-id": "test"], ["group"])
      put("view", "first", keys)
      put("tab-view", "group", ["active": "tab-b"], ["tab-a", "tab-b"])
      put("tab", "tab-a", [:], ["other"])
      put("tab", "tab-b", [:], ["hidden", "second"])
      put("view", "other", keys)
      put("view", "hidden", ["events": "keydown", "autofocus": true, "class": "hidden"])
      put("view", "second", keys, ["editor"])
      put("text-field", "editor", [:])
      put("menu", "global", ["bar": true])
      put("menu", "shared", ["window": "one two", "priority": "1"])
      put("menu", "specific", ["window": "one", "priority": "3"])
      put("menu", "app", ["app-id": "other", "priority": "9"])
      host.roots = ["one", "two", "global", "shared", "specific", "app"]
      host.active = "two"
      guard host.menu?.id == "shared", host.keyTarget("keydown")?.id == "second" else {
        return "active tab routing"
      }
      host.focused = "editor"
      guard host.keyTarget("keydown") == nil else { return "text focus" }
      host.active = "one"
      guard host.menu?.id == "specific", host.keyTarget("keyup")?.id == "first" else {
        return "active window routing"
      }
      host.focused = nil
      put("app-window", "one", ["app-id": "test"], ["split"])
      put("view", "side", keys, ["side-search"], parent: "split")
      put("view", "detail", keys, ["detail-search"], parent: "split")
      for pane in ["side", "detail"] {
        put("text-field", pane + "-search", ["purpose": "search"], parent: pane)
      }
      let projection: Object = [
        "sidebar": "side", "wide": ["sidebar": true, "content": true],
        "compact": ["sidebar": false, "content": true],
      ]
      host.nodes["split"] = Node([
        "kind": "navigation-view", "id": "split", "parent": "one", "navigation": projection,
        "children": ["side", "detail"],
      ])
      for (wide, collapsed, expected) in [
        (true, false, "side"), (false, false, "detail"), (true, true, "detail"),
        (true, false, "side"),
      ] {
        host.wideSplits["split"] = wide
        host.collapsed = collapsed ? ["split"] : []
        guard host.keyTarget("keydown")?.id == expected, host.search?.id == expected + "-search"
        else { return "split routing " + expected }
      }
      return nil
    }

    static func calculator(_ host: Host, scientific: (() -> Void)? = nil) async -> String? {
      if let issue = routing() { return issue }
      func wait(_ check: () -> Bool) async -> Bool {
        for _ in 0..<60 {
          if check() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      guard await wait({ host.menu != nil && host.keyTarget("keydown")?.id == "body" }) else {
        return "calculator focus"
      }
      guard let menu = host.menu,
        MenuHeadings(host.children(menu)).standalone.map({ $0.title }) == ["Memory", "Numbers"]
      else { return "calculator menu headings" }
      #if os(macOS) && !SNAPSHOT
        if NSApp.isActive && host.desktopWindow?.isKeyWindow == true {
          guard
            await wait({
              guard let main = NSApp.mainMenu, let memory = main.item(withTitle: "Memory")?.submenu,
                main.item(withTitle: "Numbers")?.submenu != nil
              else { return false }
              // SwiftUI fills a menu only when AppKit is about to open it.
              memory.delegate?.menuNeedsUpdate?(memory)
              return memory.item(withTitle: "Recall")?.keyEquivalent == "r"
            })
          else { return "calculator main menu" }
        }
      #endif
      func press(_ key: KeyEquivalent, _ chars: String = "", _ mods: EventModifiers = []) {
        let stroke = AppleKey(key, characters: chars, modifiers: mods)
        host.routeKey(stroke)
        host.routeKey(stroke, up: true)
      }
      press(.escape)
      press("9", "9")
      press("+", "+")
      press("8", "8")
      press(.return)
      guard await wait({ host.nodes["result"]?["content"] == "17" }) else {
        return "keyboard calculation " + (host.nodes["result"]?["content"] ?? "")
      }
      // Checks have a pasteboard of their own.
      press("c", "c", .command)
      guard await wait({ NativeClipboard.text == "17" }) else { return "keyboard copy" }
      press(.escape)
      NativeClipboard.write("450")
      press("v", "v", .command)
      guard await wait({ host.nodes["result"]?["content"] == "450" }) else {
        return "keyboard paste " + (host.nodes["result"]?["content"] ?? "")
      }
      press("2", "2", .command)
      guard await wait({ host.nodes["mode"]?["value"] == "scientific" }) else {
        return "keyboard scientific"
      }
      if let scientific {
        try? await Task.sleep(for: .milliseconds(500))
        scientific()
      }
      press("1", "1", .command)
      guard await wait({ host.nodes["mode"]?["value"] == "regular" }) else {
        return "keyboard regular"
      }
      press(.escape)
      return nil
    }
  }
#endif
