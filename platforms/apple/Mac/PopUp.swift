// A pop-up button of AppKit, as that of SwiftUI is never wider than what is in it.

import AppKit
import SwiftUI

struct SelectWidget: NSViewRepresentable {
  let widget: Widget
  let chosen: String?
  let act: Act

  @MainActor final class Coordinator: NSObject {
    var shown: Widget?
    var onChoose: (String) -> Void = { _ in }

    @objc func choose(_ button: NSPopUpButton) {
      if let value = button.selectedItem?.representedObject as? String { onChoose(value) }
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> NSPopUpButton {
    let button = NSPopUpButton(frame: .zero, pullsDown: false)
    button.autoenablesItems = false
    button.setContentHuggingPriority(.defaultLow, for: .horizontal)
    button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    button.target = context.coordinator
    button.action = #selector(Coordinator.choose(_:))
    return button
  }

  func updateNSView(_ button: NSPopUpButton, context: Context) {
    let act: Act = self.act
    context.coordinator.onChoose = { (value: String) in act.change("value", value) }
    // Arrows and Space open it, as everywhere on a Mac. It returns once the menu is closed.
    act.item?.onKey = { [weak button] (key: String) -> Bool in
      guard let button = button, button.isEnabled,
        ["Enter", " ", "ArrowDown", "ArrowUp"].contains(key)
      else { return false }
      button.performClick(nil)
      return true
    }
    let old: Widget? = context.coordinator.shown
    let isSame: Bool = ["options", "icons", "placeholder"].allSatisfy {
      old?.props[$0] == widget.props[$0]
    }
    if old == nil || !isSame { fill(button) }
    context.coordinator.shown = widget
    button.isEnabled = !widget.has("disabled")
    button.controlSize = nativeSize
    button.bezelStyle = bezel
    button.font = NSFont.systemFont(ofSize: NSFont.systemFontSize(for: nativeSize))
    button.setAccessibilityLabel(widget.spoken)
    select(button)
  }

  private var bezel: NSButton.BezelStyle {
    guard widget.text("variant") == "bubble" else { return .push }
    #if compiler(>=6.2)
      if #available(macOS 26, *) { return .glass }
    #endif
    return .toolbar
  }

  private var nativeSize: NSControl.ControlSize {
    switch widget.text("size") {
    case "sm": return .small
    case "lg", "xl": return .large
    default: return .regular
    }
  }

  private func fill(_ button: NSPopUpButton) {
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
    button.menu = menu
  }

  private func select(_ button: NSPopUpButton) {
    let value: String? = chosen ?? widget.props["value"]
    let index: Int? = button.itemArray.firstIndex { (item: NSMenuItem) in
      guard let own = item.representedObject as? String else { return false }
      return own == value
    }
    if button.indexOfSelectedItem != (index ?? 0) { button.selectItem(at: index ?? 0) }
  }

  func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSPopUpButton, context: Context)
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
