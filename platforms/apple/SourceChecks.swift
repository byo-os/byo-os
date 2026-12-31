#if SNAPSHOT || targetEnvironment(simulator)
  import SwiftUI

  @MainActor enum SourceChecks {
    private static func wait(_ predicate: () -> Bool) async -> Bool {
      for _ in 0..<100 {
        if predicate() { return true }
        try? await Task.sleep(for: .milliseconds(50))
      }
      return false
    }

    static func preferences(_ host: Host) async -> String? {
      guard await wait({ host.nodes["go-looks"] != nil }), let list = host.nodes["side"],
        let appearance = host.nodes["go-looks"], let index = Int(appearance["index"])
      else { return "preferences sidebar " + host.issue }
      func field(_ id: String, _ props: Object) -> Node {
        Node(["kind": "form-row", "id": id, "props": props])
      }
      let block = FormBlock.arrange(
        [
          field("a", ["movable": true]), field("b", ["movable": true]),
          field("detail", ["with": "a"]), field("add", [:]),
        ], order: ["b", "a", "add"])
      guard block.map(\.id) == ["b", "a", "add"], block[1].attached.first?.id == "detail",
        FormBlock.move(block, from: 0, to: 3) == ["a", "b"],
        FormBlock.move(block, from: 2, to: 0) == nil
      else { return "form reorder" }
      let moves = Host()
      moves.channel = Channel()
      func update(_ text: String) {
        moves.apply(Data("\u{1b}_B\(text)\n\u{1b}\\".utf8))
      }
      update("+source-list pages count=1 { +source-item editor index=0 label=Editor }")
      guard let pages = moves.nodes["pages"], let row = moves.nodes["editor"] else {
        return "sidebar fixture"
      }
      moves.chooseSource(pages, row, 0)
      update("@source-list pages count=2 @source-item editor index=1")
      guard await wait({ moves.selections["pages"] == "1" }) else { return "sidebar moved item" }
      let sizing = Host()
      func sized(_ id: String, _ parent: String, _ style: String) -> Node {
        Node([
          "id": id, "parent": parent, "kind": id == "root" ? "app-window" : "view",
          "props": ["class": style],
        ])
      }
      sizing.nodes["root"] = sized("root", "", "")
      sizing.nodes["card"] = sized("card", "root", "@container")
      let menu = sized(
        "menu", "card", "w-[130px] @md:w-[180px] flex-col @md:flex-row @max-md:hidden md:h-8")
      sizing.widthSteps = ["root": Breakpoints.step(900), "card": Breakpoints.step(447)]
      let small = sizing.responsive(menu)
      guard
        small.hidden && !small.row && small.length("width") == 130 && small.length("height") == 32
      else { return "compact container" }
      sizing.widthSteps["card"] = Breakpoints.step(448)
      let wide = sizing.responsive(menu)
      guard !wide.hidden && wide.row && wide.length("width") == 180 else { return "wide container" }
      let sample = Node([
        "id": "list", "kind": "list-view",
        "props": [
          "swipe": "delete=Delete,sf:trash,danger\narchive=Archive,sf:archivebox",
          "swipe-start": "read=Mark as Read,sf:envelope.open",
        ],
      ])
      let override = Node(["id": "row", "kind": "list-item", "props": ["swipe": ""]])
      let actions = RowAction.actions("swipe", list: sample, item: nil)
      guard actions.map({ $0.id }) == ["delete", "archive"], actions.first?.icon == "trash",
        actions.first?.destructive == true,
        actions.last?.destructive == false,
        RowAction.actions("swipe", list: sample, item: override).isEmpty,
        RowAction.actions("swipe-start", list: sample, item: override).first?.title
          == "Mark as Read"
      else { return "swipe actions" }
      let heading = Node([
        "id": "heading", "kind": "source-item", "props": ["heading": true, "collapsible": true],
      ])
      host.chooseSource(list, heading, 0)
      guard host.pendingSourceSelection[list.id] == nil else { return "selected heading" }
      let binding = host.sourceExpanded(heading)
      binding.wrappedValue = false
      guard !binding.wrappedValue else { return "collapse section" }
      binding.wrappedValue = true
      guard binding.wrappedValue else { return "expand section" }
      if !host.phone, let keyboard = host.nodes["go-keys"], let keyIndex = Int(keyboard["index"]) {
        host.chooseSource(list, keyboard, keyIndex)
        guard await wait({ host.nodes["nav"]?["route"] == "/keys" }) else {
          return "keyboard page " + (host.nodes["nav"]?["route"] ?? "")
        }
      }
      for _ in 0..<2 {
        host.chooseSource(list, appearance, index)
        guard
          await wait({
            host.nodes["nav"]?["route"] == "/looks"
              && host.nodes["side"]?["selected"] == String(index)
          }),
          let nav = host.nodes["nav"]
        else {
          return "select appearance " + (host.nodes["nav"]?["route"] ?? "missing") + " "
            + (appearance.parent ?? "nil")
        }
        if !host.phone { break }
        host.control(nav, 5)
        guard await wait({ host.nodes["nav"]?["route"] == "/" }) else { return "sidebar back" }
      }
      guard let field = host.nodes["find"] else { return "missing preferences search" }
      host.control(field, 2, "color")
      guard
        await wait({
          host.nodes["find"]?["value"] == "color"
            && host.nodes.values.contains { $0.id.hasPrefix("found-") && !$0["detail"].isEmpty }
        })
      else { return "sidebar search details " + (host.nodes["found-0"]?.title ?? "") }
      guard let live = host.nodes[field.id] else { return "missing search after filtering" }
      host.control(live, 2, "")
      guard await wait({ host.nodes["go-looks"] != nil && host.nodes["find"]?["value"] == "" })
      else {
        return "reset sidebar " + (host.nodes["find"]?["value"] ?? "missing") + " "
          + (host.nodes["nav"]?["route"] ?? "none")
      }
      return nil
    }

    static func reminders(_ host: Host) async -> String? {
      guard await wait({ host.nodes["place-1"] != nil }), let list = host.nodes["places"],
        let scheduled = host.nodes["place-1"],
        host.sourceSlot(scheduled, "start").first?.id == "place-1-badge"
      else {
        return "reminders sidebar slot "
          + (host.nodes["place-1"]?.children.joined(separator: ",") ?? host.issue)
      }
      host.chooseSource(list, scheduled, 1)
      guard await wait({ host.nodes["places"]?["selected"] == "1" }) else {
        return "reminders sidebar selection"
      }
      return nil
    }
  }
#endif
