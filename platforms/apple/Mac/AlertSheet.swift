// A question, as an alert of AppKit

import AppKit

/// Its buttons are for us instead of AppKit, so that it can also be there without a loop of its own, which `runModal` has.
@MainActor final class AlertSheet: NSObject, NSTextFieldDelegate, OpenDialog {
  private(set) weak var parent: NSWindow?
  private var state: DialogState
  private let tell: DialogTeller
  private let alert = NSAlert()
  /// In the order of `entries`
  private var buttons: [NSButton] = []
  private var field: NSTextField?
  private var keys: Any?
  private var isOver = false
  /// As wide as the text of an alert
  private static let width: CGFloat = 228

  /// `typed` is what was in the field before, if it was open already.
  init(_ state: DialogState, typed: String?, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    super.init()
    let entries: [MenuEntry] = AlertSheet.sorted(state)
    for entry in entries { add(entry) }
    // Without any, there is still a way out.
    if entries.isEmpty { take(alert.addButton(withTitle: "OK")) }
    if state.hasField { addField(typed ?? state.text("field")) }
    if state.has("check") {
      alert.showsSuppressionButton = true
      alert.suppressionButton?.state = state.has("checked") ? .on : .off
    }
    fill()
  }

  /// The first one is where AppKit has the default one.
  private static func sorted(_ state: DialogState) -> [MenuEntry] {
    let first: [MenuEntry] = [state.main].compactMap { $0 }
    let second: [MenuEntry] = [state.wayOut].compactMap { $0 }.filter { $0.id != first.first?.id }
    let placed: [NodeID] = (first + second).map { $0.id }
    return first + second + state.items.filter { !placed.contains($0.id) }
  }

  private func add(_ entry: MenuEntry) {
    let button: NSButton = alert.addButton(withTitle: entry.text("label"))
    button.hasDestructiveAction = entry.has("danger")
    if entry.id == state.main?.id {
      button.keyEquivalent = "\r"
    } else if entry.id == state.wayOut?.id {
      button.keyEquivalent = "\u{1b}"
    } else if button.keyEquivalent == "\r" || button.keyEquivalent == "\u{1b}" {
      // AppKit gives these to the first one, and to those with some names.
      button.keyEquivalent = ""
    }
    take(button)
  }

  private func take(_ button: NSButton) {
    button.target = self
    button.action = #selector(press(_:))
    buttons.append(button)
  }

  private func addField(_ text: String) {
    let isSecret: Bool = state.text("purpose") == "password"
    let rect = NSRect(x: 0, y: 0, width: AlertSheet.width, height: 24)
    let new: NSTextField = isSecret ? NSSecureTextField(frame: rect) : NSTextField(frame: rect)
    new.stringValue = text
    new.cell?.isScrollable = true
    new.cell?.wraps = false
    new.delegate = self
    field = new
    alert.accessoryView = new
  }

  /// All that can be different while it is open
  private func fill() {
    alert.messageText = state.text("title")
    alert.informativeText = state.text("text")
    for (button, entry) in zip(buttons, AlertSheet.sorted(state)) {
      let label: String = entry.text("label")
      if button.title != label { button.title = label }
    }
    if state.has("check") { alert.suppressionButton?.title = state.text("check") }
    field?.placeholderString = state.text("placeholder")
    showReady()
    alert.layout()
  }

  /// The default button may need something in the field.
  private func showReady() {
    guard state.main != nil, let field = field else { return }
    buttons.first?.isEnabled = !state.has("required") || !field.stringValue.isEmpty
  }

  func controlTextDidChange(_ notification: Notification) { showReady() }

  var typed: String? { field?.stringValue }

  func open(over window: NSWindow?) {
    parent = window
    watchKeys()
    let own: NSWindow = alert.window
    if let field = field { own.initialFirstResponder = field }
    if let window = window {
      alert.beginSheetModal(for: window) { (_: NSApplication.ModalResponse) in
        MainActor.assumeIsolated {
          self.alert.window.orderOut(nil)
          // Only if AppKit has closed it
          self.leave()
        }
      }
      return
    }
    // It stays when people go to another app, above our windows, as if it was modal.
    (own as? NSPanel)?.hidesOnDeactivate = false
    own.level = .modalPanel
    own.center()
    own.makeKeyAndOrderFront(nil)
    if let field = field { own.makeFirstResponder(field) }
    NSApp.activate(ignoringOtherApps: true)
  }

  func change(to new: DialogState) -> Bool {
    guard !isOver, new.hasSameParts(as: state) else { return false }
    let old: DialogState = state
    state = new
    if new.text("field") != old.text("field") { field?.stringValue = new.text("field") }
    if new.has("checked") != old.has("checked") {
      alert.suppressionButton?.state = new.has("checked") ? .on : .off
    }
    fill()
    return true
  }

  func close() {
    guard !isOver else { return }
    isOver = true
    if let keys = keys { NSEvent.removeMonitor(keys) }
    keys = nil
    let own: NSWindow = alert.window
    if let parent = parent {
      parent.endSheet(own)
      return
    }
    own.orderOut(nil)
    // AppKit can still be in the middle of an event for it.
    DispatchQueue.main.async { _ = self }
  }

  // Answers

  @objc private func press(_ button: NSButton) {
    let entries: [MenuEntry] = AlertSheet.sorted(state)
    guard let index = buttons.firstIndex(where: { $0 === button }), index < entries.count else {
      leave()
      return
    }
    answer(entries[index])
  }

  private func answer(_ entry: MenuEntry) {
    guard !isOver else { return }
    let isChecked: Bool = state.has("check") && alert.suppressionButton?.state == .on
    let props: [[String]] = DialogState.answer(text: typed, isChecked: isChecked)
    close()
    tell(entry.id, "press", props)
  }

  /// Without having chosen anything
  private func leave() {
    guard !isOver else { return }
    if let entry = state.wayOut {
      answer(entry)
      return
    }
    close()
    tell(state.id, "close", [])
  }

  // Keys

  /// A button can only have one key, and the one for Escape is often the default one as well, or there is none.
  private func watchKeys() {
    keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) {
      [weak self] (event: NSEvent) -> NSEvent? in
      let isTaken: Bool = MainActor.assumeIsolated { self?.take(event) ?? false }
      return isTaken ? nil : event
    }
  }

  private func take(_ event: NSEvent) -> Bool {
    guard event.window === alert.window else { return false }
    // Both are for an input method while that isn't finished.
    if (alert.window.firstResponder as? NSTextView)?.hasMarkedText() == true { return false }
    let isEscape: Bool = event.keyCode == 0x35
    let isEnter: Bool = event.keyCode == 0x24 || event.keyCode == 0x4c
    // It can still be held from what has opened the alert.
    if event.isARepeat && (isEscape || isEnter) { return true }
    let isStop: Bool = MenuKeys.held(event) == .command && MenuKeys.key(event) == "."
    guard isEscape || isStop else { return false }
    leave()
    return true
  }
}
