// The panels of AppKit for colors and fonts. There is one of each in a program, and they stay open while people work in its windows.

import AppKit

/// What both have in common
@MainActor class PickerPanel: NSObject, OpenDialog, NSWindowDelegate {
  private(set) weak var parent: NSWindow?
  fileprivate var state: DialogState
  fileprivate let panel: NSPanel
  private let tell: DialogTeller
  private var isOver = false
  /// Someone still drags something in it.
  private var isHeld = false
  /// We change it ourselves, and nobody has to hear about that.
  private var isSetting = false

  fileprivate init(_ state: DialogState, panel: NSPanel, tell: @escaping DialogTeller) {
    self.state = state
    self.panel = panel
    self.tell = tell
    super.init()
  }

  // For those that are made from it
  fileprivate func listen(_ isOn: Bool) {}
  /// Have the panel show what was said. `old` is nothing at the beginning.
  fileprivate func fill(_ old: DialogState?) {}
  fileprivate func chosen() -> [[String]]? { nil }

  func open(over window: NSWindow?) {
    parent = window
    set(nil)
    panel.delegate = self
    listen(true)
    // The window of the app keeps the keyboard until someone uses the panel.
    panel.orderFront(nil)
  }

  private func set(_ old: DialogState?) {
    isSetting = true
    let title: String = state.text("title")
    if !title.isEmpty { panel.title = title }
    fill(old)
    isSetting = false
  }

  func change(to new: DialogState) -> Bool {
    guard !isOver, new.kind == state.kind else { return false }
    let old: DialogState = state
    state = new
    set(old)
    return true
  }

  func close() {
    guard !isOver else { return }
    end()
    panel.orderOut(nil)
  }

  private func end() {
    isOver = true
    listen(false)
    if panel.delegate === self { panel.delegate = nil }
  }

  func windowWillClose(_ notification: Notification) {
    guard !isOver else { return }
    end()
    tell(state.id, "close", [])
  }

  /// Something else is chosen in it.
  fileprivate func changed() {
    guard !isOver, !isSetting, let props = chosen() else { return }
    guard NSEvent.pressedMouseButtons != 0 else {
      tell(state.id, "change", props)
      return
    }
    tell(state.id, "input", props)
    if !isHeld {
      isHeld = true
      waitForEnd()
    }
  }

  /// While AppKit follows the pointer, its run loop has another mode.
  private func waitForEnd() {
    RunLoop.main.perform(inModes: [.default]) { [weak self] in
      MainActor.assumeIsolated { self?.looksForEnd() }
    }
  }

  private func looksForEnd() {
    guard !isOver else { return }
    if NSEvent.pressedMouseButtons != 0 {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
        MainActor.assumeIsolated { self?.waitForEnd() }
      }
      return
    }
    isHeld = false
    if let props = chosen() { tell(state.id, "change", props) }
  }
}

@MainActor final class ColorPanel: PickerPanel {
  private var colors: NSColorPanel { NSColorPanel.shared }
  /// What it shows, as far as the app knows
  private var known = ""

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    super.init(state, panel: NSColorPanel.shared, tell: tell)
  }

  fileprivate override func listen(_ isOn: Bool) {
    colors.isContinuous = true
    colors.setTarget(isOn ? self : nil)
    colors.setAction(isOn ? #selector(pick(_:)) : nil)
  }

  fileprivate override func fill(_ old: DialogState?) {
    colors.showsAlpha = state.has("alpha")
    let value: String = state.text("value")
    guard value != old?.text("value"), let color = PickedColor.read(value) else { return }
    known = value
    if value != PickedColor.text(colors.color) { colors.color = color }
  }

  fileprivate override func chosen() -> [[String]]? {
    guard let text = PickedColor.text(colors.color) else { return nil }
    return [["value", text]]
  }

  @objc private func pick(_ sender: Any?) {
    // It also says so for the color that it has got from us.
    guard let text = PickedColor.text(colors.color), text != known else { return }
    known = text
    changed()
  }
}

@MainActor final class FontPanel: PickerPanel, NSFontChanging {
  private var fonts: NSFontManager { NSFontManager.shared }
  private var font: NSFont

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    font = PickedFont.read(state)
    super.init(state, panel: NSFontManager.shared.fontPanel(true) ?? NSFontPanel.shared, tell: tell)
  }

  fileprivate override func listen(_ isOn: Bool) { fonts.target = isOn ? self : nil }

  fileprivate override func fill(_ old: DialogState?) {
    let names: [String] = ["family", "size", "weight", "italic"]
    if let old = old, names.allSatisfy({ old.props[$0] == state.props[$0] }) { return }
    let new: NSFont = PickedFont.read(state)
    if old == nil || PickedFont.props(new) != PickedFont.props(font) {
      font = new
      fonts.setSelectedFont(font, isMultiple: false)
    }
  }

  fileprivate override func chosen() -> [[String]]? { PickedFont.props(font) }

  /// It doesn't say which font it is, but what to do with the one that there was.
  func changeFont(_ sender: NSFontManager?) {
    font = (sender ?? fonts).convert(font)
    changed()
  }

  /// Nothing else could be done with underlines, colors and shadows.
  func validModesForFontPanel(_ fontPanel: NSFontPanel) -> NSFontPanel.ModeMask {
    [.face, .size, .collection]
  }
}
