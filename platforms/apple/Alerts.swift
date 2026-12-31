import SwiftUI

extension Node {
  var alertKey: [String] {
    [id, String(describing: record["handle"])] + props.keys.sorted().flatMap { [$0, self[$0]] }
  }
}

struct AlertSpec {
  let node: Node
  let buttons: [[String]]
  let primary: String?
  let escape: String?
  let cancel: String
  let danger: Set<String>
  var message: String {
    node["text"].isEmpty ? (node["body"].isEmpty ? node["message"] : node["body"]) : node["text"]
  }
  var hasField: Bool { node.props["field"] != nil }
  var hasCheck: Bool { node.props["check"] != nil }
  init(_ node: Node) {
    self.node = node
    let info = node.record["alert"] as? Object ?? [:]
    let pairs = (info["buttons"] as? [[String]] ?? []).filter { $0.count == 2 }
    buttons = pairs.isEmpty ? [["ok", "OK"]] : pairs
    cancel = node["cancel"].isEmpty ? "cancel" : node["cancel"]
    escape = info["escape"] as? String
    danger = Set(node["danger"].split(whereSeparator: { $0.isWhitespace }).map(String.init))
    let proposed = info["primary"] as? String ?? ""
    primary =
      !proposed.isEmpty && (!danger.contains(proposed) || proposed == node["default"])
      ? proposed : nil
  }
  func enabled(_ name: String, _ value: String) -> Bool {
    name != primary || !hasField || !node.has("required")
      || !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
}

extension Host {
  func closeAlert() {
    let old = question
    question = nil
    old?.dismiss()
  }
  func showAlert() async {
    guard let node = activeAlert else {
      closeAlert()
      return
    }
    var spec = AlertSpec(node)
    if let current = question, current.update(spec) { return }
    let draft = question?.draft(for: spec)
    closeAlert()
    // The previous sheet may still be closing, or this alert may belong
    // to a child window that was created in the same controller update.
    while !Task.isCancelled {
      guard let live = activeAlert, live.alertKey == node.alertKey else { return }
      spec = AlertSpec(live)
      let session = AlertSession(host: self, spec: spec)
      if let answer = draft?.answer { session.answer = answer }
      if let checked = draft?.checked { session.checked = checked }
      if session.present() {
        question = session
        return
      }
      try? await Task.sleep(for: .milliseconds(60))
    }
  }
}

@MainActor final class AlertSession: NSObject, ObservableObject {
  weak var host: Host?
  @Published var spec: AlertSpec
  @Published var answer: String
  @Published var checked: Bool
  private(set) var answered = false
  #if os(macOS)
    private(set) var panel: NSAlert?
    private(set) var field: NSTextField?
    private(set) var buttons: [String: NSButton] = [:]
  #else
    private(set) weak var controller: UIViewController?
    var panel: UIAlertController? { controller as? UIAlertController }
    var field: UITextField? { panel?.textFields?.first }
    private(set) var actions: [String: UIAlertAction] = [:]
  #endif
  init(host: Host, spec: AlertSpec) {
    self.host = host
    self.spec = spec
    answer = spec.node["field"]
    checked = spec.node.has("checked")
  }
  // AppKit and UIKit cannot replace an alert's actions in place.
  // Keep edits across a rebuild only for the same unanswered prompt.
  func draft(for next: AlertSpec) -> (answer: String?, checked: Bool?)? {
    guard !answered, spec.node.id == next.node.id,
      let handle = spec.node.record["handle"] as? Int,
      handle == next.node.record["handle"] as? Int
    else { return nil }
    let keepText =
      spec.hasField && next.hasField && spec.node.password == next.node.password
      && spec.node["field"] == next.node["field"]
    let keepCheck =
      spec.hasCheck && next.hasCheck && spec.node.has("checked") == next.node.has("checked")
    #if os(macOS)
      let selected = panel?.suppressionButton?.state == .on
    #else
      let selected = checked
    #endif
    return (keepText ? answer : nil, keepCheck ? selected : nil)
  }
  func update(_ next: AlertSpec) -> Bool {
    guard let draft = draft(for: next),
      spec.buttons == next.buttons, spec.danger == next.danger, spec.cancel == next.cancel,
      spec.primary == next.primary, spec.hasField == next.hasField, spec.hasCheck == next.hasCheck,
      spec.node.password == next.node.password
    else { return false }
    answer = draft.answer ?? next.node["field"]
    checked = draft.checked ?? next.node.has("checked")
    spec = next
    #if os(macOS)
      panel?.messageText = next.node.title
      panel?.informativeText = next.message
      if field?.stringValue != answer { field?.stringValue = answer }
      field?.placeholderString = next.node["placeholder"]
      if next.hasCheck {
        panel?.suppressionButton?.title = next.node["check"]
        panel?.suppressionButton?.state = checked ? .on : .off
      }
    #else
      panel?.title = next.node.title
      panel?.message = next.message
      if field?.text != answer { field?.text = answer }
      field?.placeholder = next.node["placeholder"]
    #endif
    validate()
    return true
  }
  func submit(_ id: String) {
    guard !answered, let host, host.question === self, let live = host.activeAlert,
      live.alertKey == spec.node.alertKey,
      spec.buttons.contains(where: { $0[0] == id }), spec.enabled(id, answer)
    else { return }
    answered = true
    host.control(live, 19, json([id, answer, checked] as [Any]))
  }
  func validate() {
    guard let primary = spec.primary else { return }
    #if os(macOS)
      buttons[primary]?.isEnabled = spec.enabled(primary, answer)
    #else
      actions[primary]?.isEnabled = spec.enabled(primary, answer)
    #endif
  }
}

#if os(macOS)
  extension AlertSession: NSTextFieldDelegate {
    func controlTextDidChange(_ notification: Notification) {
      answer = field?.stringValue ?? ""
      validate()
    }
    func present() -> Bool {
      guard let host, var parent = host.desktopWindow, parent.isVisible else { return false }
      // The controller can remove a picker and ask for confirmation in
      // one update. AppKit keeps the outgoing sheet attached during its
      // animation. Attaching an alert to it would hide both windows.
      if host.modalContent != nil {
        guard let sheet = parent.attachedSheet, sheet.isVisible else { return false }
        parent = sheet
      }
      guard parent.attachedSheet == nil else { return false }
      let alert = NSAlert()
      let node = spec.node
      alert.messageText = node.title
      alert.informativeText = spec.message
      if let symbol = node.symbol {
        alert.icon = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
      }
      let order =
        spec.buttons.filter { $0[0] == spec.primary }
        + spec.buttons.filter { $0[0] != spec.primary }
      for pair in order {
        let name = pair[0]
        let button = alert.addButton(withTitle: pair[1])
        button.hasDestructiveAction = spec.danger.contains(name)
        buttons[name] = button
      }
      for (name, button) in buttons {
        button.keyEquivalent = name == spec.primary ? "\r" : name == spec.escape ? "\u{1b}" : ""
      }
      if spec.hasField {
        let input: NSTextField = node.password ? NSSecureTextField() : NSTextField()
        input.frame = NSRect(x: 0, y: 0, width: 300, height: input.fittingSize.height)
        input.stringValue = answer
        input.placeholderString = node["placeholder"]
        input.delegate = self
        input.isAutomaticTextCompletionEnabled = false
        alert.accessoryView = input
        alert.window.initialFirstResponder = input
        field = input
      }
      if spec.hasCheck {
        alert.showsSuppressionButton = true
        alert.suppressionButton?.title = node["check"]
        alert.suppressionButton?.state = checked ? .on : .off
      }
      panel = alert
      validate()
      alert.beginSheetModal(for: parent) { [weak self] response in
        guard let self else { return }
        let index = response.rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
        guard order.indices.contains(index) else { return }
        self.answer = self.field?.stringValue ?? ""
        self.checked = self.panel?.suppressionButton?.state == .on
        self.submit(order[index][0])
      }
      if let field {
        alert.window.makeFirstResponder(field)
        field.selectText(nil)
      }
      return true
    }
    func dismiss() {
      guard let window = panel?.window, let parent = window.sheetParent else { return }
      parent.endSheet(window, returnCode: .abort)
    }
  }
#else
  extension AlertSession: UIAdaptivePresentationControllerDelegate {
    @objc func changed(_ input: UITextField) {
      answer = input.text ?? ""
      validate()
    }
    func present() -> Bool {
      guard let presenter = host?.presenter(), presenter.viewIfLoaded?.window != nil,
        !presenter.isBeingDismissed, !presenter.isBeingPresented,
        presenter.transitionCoordinator == nil,
        !(presenter is UIAlertController)
      else { return false }
      let node = spec.node
      if spec.hasCheck {
        let sheet = UIHostingController(rootView: CheckedQuestion(session: self))
        sheet.sheetPresentationController?.detents = [.medium(), .large()]
        sheet.isModalInPresentation = !spec.buttons.contains(where: { $0[0] == spec.escape })
        sheet.presentationController?.delegate = self
        controller = sheet
        presenter.present(sheet, animated: true)
        return true
      }
      let alert = UIAlertController(
        title: node.title, message: spec.message, preferredStyle: .alert)
      controller = alert
      if spec.hasField {
        alert.addTextField { [weak self] input in
          input.text = self?.answer
          input.placeholder = node["placeholder"]
          input.isSecureTextEntry = node.password
          if node.password { input.textContentType = .password }
          input.keyboardType = node.inputKeyboard
          input.autocorrectionType = .no
          input.autocapitalizationType = .none
          input.clearButtonMode = .whileEditing
          input.addTarget(self, action: #selector(AlertSession.changed(_:)), for: .editingChanged)
        }
      }
      for pair in spec.buttons {
        let id = pair[0]
        let style: UIAlertAction.Style =
          id == spec.cancel ? .cancel : spec.danger.contains(id) ? .destructive : .default
        let action = UIAlertAction(title: pair[1], style: style) { [weak self] _ in self?.submit(id)
        }
        actions[id] = action
        alert.addAction(action)
        if id == spec.primary { alert.preferredAction = action }
      }
      validate()
      presenter.present(alert, animated: true) { [weak self] in self?.field?.selectAll(nil) }
      return true
    }
    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
      if let id = spec.escape { submit(id) }
    }
    func dismiss() {
      if controller?.isBeingDismissed == false { controller?.dismiss(animated: false) }
    }
  }

  // UIAlertController has no checkbox API. Keep the input, switch and all
  // actions in one native form and retain the controller's return values.
  private struct CheckedQuestion: View {
    @ObservedObject var session: AlertSession
    var spec: AlertSpec { session.spec }
    func button(_ pair: [String]) -> some View {
      let id = pair[0]
      return Button(
        pair[1], role: id == spec.cancel ? .cancel : spec.danger.contains(id) ? .destructive : nil
      ) { session.submit(id) }
      .disabled(!spec.enabled(id, session.answer))
    }
    var body: some View {
      let cancel = spec.buttons.first { $0[0] == spec.cancel }
      let accept = spec.buttons.first { $0[0] == spec.primary && $0[0] != spec.cancel }
      NavigationStack {
        Form {
          Section {
            if !spec.message.isEmpty { Text(verbatim: spec.message) }
            if spec.hasField {
              if spec.node.password {
                SecureField(spec.node["placeholder"], text: $session.answer)
              } else {
                TextField(spec.node["placeholder"], text: $session.answer).keyboardType(
                  spec.node.inputKeyboard)
              }
            }
            Toggle(spec.node["check"], isOn: $session.checked)
          }
          ForEach(spec.buttons.filter { $0 != cancel && $0 != accept }, id: \.self) { pair in
            button(pair)
          }
        }.navigationTitle(spec.node.title).navigationBarTitleDisplayMode(.inline)
          .toolbar {
            if let cancel {
              ToolbarItem(placement: .cancellationAction) {
                button(cancel).keyboardShortcut(.cancelAction)
              }
            }
            if let accept {
              ToolbarItem(placement: .confirmationAction) {
                button(accept).keyboardShortcut(.defaultAction)
              }
            }
          }
      }
    }
  }
#endif
