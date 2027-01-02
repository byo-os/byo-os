// Questions, as alerts of UIKit, and its pickers for colors, fonts and files. One comes after the other, on top of all windows.

import UIKit

/// Something that is on top of all windows until someone has answered
@MainActor protocol OpenDialog: AnyObject {
  var state: DialogState { get }
  var controller: UIViewController { get }
  /// What is in its field
  var typed: String? { get }
  /// Show this instead, if that is possible while it is open.
  func change(to new: DialogState) -> Bool
}

/// An alert, and what it is about. What UIKit can't change in one needs another one.
@MainActor private final class OpenAlert: OpenDialog {
  private(set) var state: DialogState
  var controller: UIViewController { alert }
  let alert = UIAlertController(title: nil, message: nil, preferredStyle: .alert)
  private let tell: DialogTeller
  private var main: UIAlertAction?

  /// `typed` is what was in the field before, if it was open already.
  init(_ state: DialogState, typed: String?, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    for entry in OpenAlert.sorted(state) { add(entry) }
    if state.items.isEmpty {
      // Without any, nobody could close it.
      alert.addAction(
        UIAlertAction(title: "OK", style: .cancel) { [weak self] (_: UIAlertAction) in
          MainActor.assumeIsolated { self?.leave() }
        })
    }
    if state.hasField { addField(typed ?? state.text("field")) }
    alert.preferredAction = main
    fill()
  }

  /// UIKit has the one for Cancel in its own place. Of two others, the more important one is at the end, and otherwise at the top.
  private static func sorted(_ state: DialogState) -> [MenuEntry] {
    let first: [MenuEntry] = state.items.filter { $0.id == state.main?.id }
    let others: [MenuEntry] = state.items.filter { $0.id != state.main?.id }
    return state.items.count == 2 ? others + first : first + others
  }

  private func add(_ entry: MenuEntry) {
    // There can only be one of these.
    let isWayOut: Bool = entry.id == state.wayOut?.id
    let style: UIAlertAction.Style =
      isWayOut ? .cancel : entry.has("danger") ? .destructive : .default
    let id: NodeID = entry.id
    let action = UIAlertAction(title: entry.text("label"), style: style) {
      [weak self] (_: UIAlertAction) in
      MainActor.assumeIsolated { self?.answer(id) }
    }
    alert.addAction(action)
    if id == state.main?.id { main = action }
  }

  private func addField(_ text: String) {
    alert.addTextField(configurationHandler: nil)
    guard let field = alert.textFields?.first else { return }
    field.text = text
    field.isSecureTextEntry = state.text("purpose") == "password"
    let change = UIAction { [weak self] (_: UIAction) in
      MainActor.assumeIsolated { self?.showReady() }
    }
    field.addAction(change, for: .editingChanged)
  }

  var typed: String? { state.hasField ? alert.textFields?.first?.text ?? "" : nil }

  private func fill() {
    alert.title = state.text("title")
    let text: String = state.text("text")
    alert.message = text.isEmpty ? nil : text
    alert.textFields?.first?.placeholder = state.text("placeholder")
    showReady()
  }

  /// The default button may need something in the field.
  private func showReady() {
    guard let typed = typed else { return }
    main?.isEnabled = !state.has("required") || !typed.isEmpty
  }

  /// Say something else, if that is possible while it is open.
  func change(to new: DialogState) -> Bool {
    let labels: [String] = new.items.map { $0.text("label") }
    guard new.hasSameParts(as: state), labels == state.items.map({ $0.text("label") }) else {
      return false
    }
    let old: DialogState = state
    state = new
    if new.text("field") != old.text("field") { alert.textFields?.first?.text = new.text("field") }
    fill()
    return true
  }

  private func answer(_ id: NodeID) {
    tell(id, "press", DialogState.answer(text: typed, isChecked: false))
  }

  private func leave() { tell(state.id, "close", []) }
}

@MainActor final class Dialogs {
  private weak var host: PhoneHost?
  /// In the order in which they have come
  private var waiting: [OpenDialog] = []
  /// Their windows have closed, so they are over, even if the engine still has them.
  private var left: Set<NodeID> = []

  init(host: PhoneHost) { self.host = host }

  /// The one that people see
  var front: UIViewController? { waiting.first?.controller }

  func take(_ new: [DialogState], gone: [NodeID]) {
    waiting.removeAll { gone.contains($0.state.id) }
    left.subtract(gone)
    for state in new {
      if left.contains(state.id) && state.window == nil { continue }
      left.remove(state.id)
      let index: Int? = waiting.firstIndex { $0.state.id == state.id }
      if let index = index {
        let old: OpenDialog = waiting[index]
        if !old.change(to: state) { waiting[index] = dialog(state, typed: old.typed) }
      } else {
        waiting.append(dialog(state, typed: nil))
      }
    }
  }

  func windowCloses(_ id: NodeID) {
    for one in waiting where one.state.window == id { left.insert(one.state.id) }
    waiting.removeAll { $0.state.window == id }
  }

  private func dialog(_ state: DialogState, typed: String?) -> OpenDialog {
    let id: NodeID = state.id
    let tell: DialogTeller = { [weak self] (node: NodeID, event: String, props: [[String]]) in
      let isOver: Bool = event != "input" && event != "change"
      // UIKit closes it itself then.
      if isOver { self?.waiting.removeAll { $0.state.id == id } }
      self?.host?.session?.send(Input.widget(node, event, props))
      if isOver { self?.host?.arrange() }
    }
    switch state.kind {
    case "color": return ColorSheet(state, tell: tell)
    case "font": return FontSheet(state, tell: tell)
    case "files":
      return state.has("photos")
        ? PhotoPicker(state, tell: tell) : FilePicker(state, tell: tell)
    default: return OpenAlert(state, typed: typed, tell: tell)
    }
  }
}
