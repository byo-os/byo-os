// A pop-up button of AppKit, as that of SwiftUI is never wider than what is in it.

import AppKit
import SwiftUI

@MainActor final class PopUpButton: NSPopUpButton {
  private let isInToolbar: Bool
  private var shown: Widget?
  private var onChoose: (String) -> Void = { _ in }

  init(isInToolbar: Bool) {
    self.isInToolbar = isInToolbar
    super.init(frame: .zero, pullsDown: false)
    autoenablesItems = false
    setContentHuggingPriority(.defaultLow, for: .horizontal)
    setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    target = self
    action = #selector(choose(_:))
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  @objc private func choose(_ sender: Any?) {
    if let value = selectedItem?.representedObject as? String { onChoose(value) }
  }

  func show(_ widget: Widget, chosen: String?, act: Act) {
    onChoose = { (value: String) in act.change("value", value) }
    // Arrows and Space open it, as everywhere on a Mac. It returns once the menu is closed.
    act.item?.onKey = { [weak self] (key: String) -> Bool in
      guard let self = self, self.isEnabled, ["Enter", " ", "ArrowDown", "ArrowUp"].contains(key)
      else { return false }
      self.performClick(nil)
      return true
    }
    let old: Widget? = shown
    let isSame: Bool = ["options", "icons", "placeholder"].allSatisfy {
      old?.props[$0] == widget.props[$0]
    }
    if old == nil || !isSame { fill(widget) }
    shown = widget
    isEnabled = !widget.has("disabled")
    controlSize = nativeSize(widget)
    bezelStyle = bezel(widget)
    font = NSFont.systemFont(ofSize: NSFont.systemFontSize(for: controlSize))
    setAccessibilityLabel(widget.spoken)
    choose(value: chosen ?? widget.props["value"])
  }

  private func bezel(_ widget: Widget) -> NSButton.BezelStyle {
    // The toolbar has the glass around it.
    if isInToolbar { return .toolbar }
    guard widget.text("variant") == "bubble" else { return .push }
    #if compiler(>=6.2)
      if #available(macOS 26, *) { return .glass }
    #endif
    return .toolbar
  }

  private func nativeSize(_ widget: Widget) -> NSControl.ControlSize {
    switch widget.text("size") {
    case "sm": return .small
    case "lg", "xl": return .large
    default: return .regular
    }
  }

  private func fill(_ widget: Widget) {
    let menu = NSMenu()
    menu.autoenablesItems = false
    // This is only what one sees as long as nothing is chosen.
    let hint = NSMenuItem(title: widget.text("placeholder"), action: nil, keyEquivalent: "")
    hint.isHidden = true
    menu.addItem(hint)
    for choice in widget.choices(withSeparators: true) {
      if choice.isSeparator {
        menu.addItem(NSMenuItem.separator())
        continue
      }
      let item = NSMenuItem(title: choice.label, action: nil, keyEquivalent: "")
      item.representedObject = choice.value
      if let name = choice.symbol {
        item.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
      }
      menu.addItem(item)
    }
    self.menu = menu
  }

  private func choose(value: String?) {
    let index: Int? = itemArray.firstIndex { (item: NSMenuItem) in
      guard let own = item.representedObject as? String else { return false }
      return own == value
    }
    if indexOfSelectedItem != (index ?? 0) { selectItem(at: index ?? 0) }
  }
}

struct SelectWidget: NSViewRepresentable {
  let widget: Widget
  let chosen: String?
  let act: Act

  func makeNSView(context: Context) -> PopUpButton { PopUpButton(isInToolbar: false) }

  func updateNSView(_ button: PopUpButton, context: Context) {
    button.show(widget, chosen: chosen, act: act)
  }

  func sizeThatFits(_ proposal: ProposedViewSize, nsView: PopUpButton, context: Context)
    -> CGSize?
  {
    var size: CGSize = nsView.intrinsicContentSize
    if let width = proposal.width, width.isFinite {
      size.width = width
    } else if let width = widget.number("width") {
      size.width = CGFloat(width)
    }
    return size
  }
}
