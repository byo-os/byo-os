import SwiftUI

// The kit marks sheet headings and button rows, but a row can also contain
// extra actions, custom views or destructive choices. Only lift a simple pair
// with a recognizable cancellation action and an explicit primary button.
struct SheetChrome {
  let heading: Node
  let row: Node
  let cancel: Node
  let accept: Node

  @MainActor init?(_ window: Node, host: Host) {
    guard window.kind == "app-window", window.has("sheet"), window.has("parent"),
      let body = host.children(window).onlySheetChild, body.classes.contains("skin-dialog")
    else { return nil }
    let parts = host.children(body)
    guard let heading = parts.first, heading.kind == "text",
      heading.classes.contains("skin-sheet-title"), !heading.title.isEmpty,
      let row = parts.last, row.kind == "view", row.row, row.classes.contains("gap-buttons"),
      !row.has("disabled"), !body.has("disabled")
    else { return nil }
    var buttons: [Node] = []
    for child in host.children(row) {
      if child.kind == "view", child.classes.contains("flex-1"), child.children.isEmpty,
        !child.has("events")
      {
        continue
      }
      guard child.kind == "button", child.children.isEmpty, !child.title.isEmpty,
        !child.has("menu"), !child.has("opens-menu"), !child.has("toggles"),
        !child.has("icon"), child["tone"] != "danger"
      else { return nil }
      buttons.append(child)
    }
    guard buttons.count == 2,
      let cancel = buttons.first(where: {
        $0["role"] == "cancel" || $0["name"] == "cancel"
          || $0.id.split(separator: "-").last == "cancel"
      }), ["", "default"].contains(cancel["variant"]),
      let accept = buttons.first(where: { $0.id != cancel.id }), accept["variant"] == "primary"
    else { return nil }
    self.heading = heading
    self.row = row
    self.cancel = cancel
    self.accept = accept
  }

  @MainActor func press(_ button: Node, host: Host) {
    guard let window = host.modalContent, let live = SheetChrome(window, host: host),
      let current = host.nodes[button.id], !current.has("disabled"),
      button.id == live.cancel.id || button.id == live.accept.id
    else { return }
    host.control(current, 0)
  }
}

extension Array where Element == Node {
  fileprivate var onlySheetChild: Node? { count == 1 ? first : nil }
}

extension EnvironmentValues {
  @Entry var sheetChrome: SheetChrome? = nil
}
