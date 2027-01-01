// Questions and dialogs for files, colors and fonts, which are those of AppKit: sheets of the window that they are about, or windows of
// their own

import AppKit

/// Something of AppKit that waits for an answer. It closes by itself once there is one, and says so once. Panels stay open instead.
@MainActor protocol OpenDialog: AnyObject {
  /// What it is a sheet of
  var parent: NSWindow? { get }
  func open(over window: NSWindow?)
  /// Show this instead, if that is possible while it is open.
  func change(to new: DialogState) -> Bool
  /// Nobody hears about it.
  func close()
}

@MainActor final class Dialogs {
  private weak var host: MacHost?
  private var shown: [NodeID: OpenDialog] = [:]
  /// Those that open in the next turn
  private var next: [DialogState] = []
  /// Their windows have closed, so they are over, even if the engine still has them.
  private var left: Set<NodeID> = []

  init(host: MacHost) { self.host = host }

  func take(_ new: [DialogState], gone: [NodeID]) {
    for id in gone {
      left.remove(id)
      next.removeAll { $0.id == id }
      shown.removeValue(forKey: id)?.close()
    }
    for state in new {
      if left.contains(state.id) && state.window == nil { continue }
      left.remove(state.id)
      if shown[state.id]?.change(to: state) == true { continue }
      next.removeAll { $0.id == state.id }
      next.append(state)
    }
    guard !next.isEmpty else { return }
    // Panels for files take a while, and the engine can't go on during an update.
    RunLoop.main.perform(inModes: [.common]) {
      MainActor.assumeIsolated { self.open() }
    }
  }

  func windowCloses(_ id: NodeID, _ window: NSWindow) {
    for state in next where state.window == id { left.insert(state.id) }
    next.removeAll { $0.window == id }
    for (dialog, one) in shown where one.parent === window {
      left.insert(dialog)
      shown[dialog] = nil
      one.close()
    }
  }

  private func open() {
    let all: [DialogState] = next
    next = []
    for state in all {
      let id: NodeID = state.id
      // It is still there if it has other buttons now.
      let old: OpenDialog? = shown.removeValue(forKey: id)
      let typed: String? = (old as? AlertSheet)?.typed
      old?.close()
      let tell: DialogTeller = { [weak self] (node: NodeID, event: String, props: [[String]]) in
        // Panels for colors and fonts stay open.
        if event != "input" && event != "change" { self?.shown[id] = nil }
        self?.host?.session?.send(Input.widget(node, event, props))
      }
      let new: OpenDialog
      switch state.kind {
      case "files": new = FilePanel(state, tell: tell)
      case "color": new = ColorPanel(state, tell: tell)
      case "font": new = FontPanel(state, tell: tell)
      default: new = AlertSheet(state, typed: typed, tell: tell)
      }
      shown[id] = new
      new.open(over: host?.window(for: state))
    }
  }
}
