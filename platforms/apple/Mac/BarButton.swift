// A button in the toolbar of a window

import AppKit
import SwiftUI

@MainActor final class BarButton: NSButton, Keeper {
  let item: Item
  private weak var around: Stage?
  private var ring: NSView?
  /// Our own icon, if the system has no symbol for it
  private var picture: NSView?

  init(item: Item, stage: Stage) {
    self.item = item
    around = stage
    super.init(frame: .zero)
    bezelStyle = .toolbar
    // The engine has the focus.
    refusesFirstResponder = true
    focusRingType = .none
    target = self
    action = #selector(press(_:))
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  private var widget: Widget { item.look.widget ?? Widget(name: "button", props: [:]) }

  func update() {
    let widget: Widget = self.widget
    showPicture(widget.hasDrawnIcon)
    if widget.hasDrawnIcon {
      // Only as much space as for a symbol
      image = NSImage(size: NSSize(width: widget.iconSize, height: widget.iconSize))
      imagePosition = .imageOnly
      title = ""
    } else if let name = symbol(widget.text("icon")) {
      image = NSImage(systemSymbolName: name, accessibilityDescription: widget.spoken)
      imagePosition = .imageOnly
      title = ""
    } else {
      image = nil
      imagePosition = .noImage
      title = widget.spoken
    }
    setAccessibilityLabel(widget.spoken)
    toolTip = widget.hint
    isEnabled = !widget.has("disabled")
    // One that is selected stays down.
    setButtonType(widget.has("selected") ? .pushOnPushOff : .momentaryPushIn)
    state = widget.has("selected") ? .on : .off
    isHighlighted = widget.has("pressed")
    switch widget.text("tone") {
    case "danger": contentTintColor = .systemRed
    case "quiet": contentTintColor = .secondaryLabelColor
    // With glass, the toolbar says with a color of its own what is most important.
    case "accent": contentTintColor = hasGlass ? nil : .controlAccentColor
    default: contentTintColor = nil
    }
    showRing(widget.hasFocus || widget.has("focused"))
  }

  /// What the toolbar has to know, also for its own menu of what there is no space for
  func describe(_ bar: NSToolbarItem) {
    let widget: Widget = self.widget
    bar.label = widget.spoken
    bar.isBordered = true
    let entry = NSMenuItem(title: widget.spoken, action: #selector(press(_:)), keyEquivalent: "")
    // Without anyone who does it, a menu has it disabled.
    entry.target = widget.has("disabled") ? nil : self
    entry.state = widget.has("selected") ? .on : .off
    entry.image = widget.hasDrawnIcon ? nil : image
    bar.menuFormRepresentation = entry
    #if compiler(>=6.2)
      if #available(macOS 26, *) {
        bar.style = widget.text("tone") == "accent" ? .prominent : .plain
      }
    #endif
  }

  private func showPicture(_ isOn: Bool) {
    if !isOn {
      picture?.removeFromSuperview()
      picture = nil
    } else if picture == nil {
      let new = NSHostingView(rootView: PictureView(item: item))
      new.sizingOptions = []
      new.safeAreaRegions = []
      new.frame = bounds
      new.autoresizingMask = [.width, .height]
      addSubview(new)
      picture = new
    }
  }

  /// What is on top of it is only to be seen.
  override func hitTest(_ point: NSPoint) -> NSView? {
    super.hitTest(point) == nil ? nil : self
  }

  private func showRing(_ isOn: Bool) {
    if !isOn {
      ring?.removeFromSuperview()
      ring = nil
    } else if ring == nil {
      let new = NSHostingView(rootView: FocusRing())
      new.sizingOptions = []
      new.frame = bounds
      new.autoresizingMask = [.width, .height]
      addSubview(new)
      ring = new
    }
  }

  override func layout() {
    super.layout()
    tell()
  }

  func tell() {
    // One that there is no space for isn't anywhere.
    if let place = around?.place(of: self), place.width > 0 { item.put(place) }
  }

  @objc private func press(_ sender: Any?) {
    // AppKit has turned it over already, but only the props say what is so.
    state = widget.has("selected") ? .on : .off
    tell()
    Act(item: item).press(at: around?.place(of: self))
  }

  private var opensMenu: Bool { widget.has("opens-menu") && isEnabled }

  // A menu opens as soon as the button is down, and one can go on to what is in it. So all that follows is for the engine.

  override func mouseDown(with event: NSEvent) {
    if opensMenu { press(nil) } else { super.mouseDown(with: event) }
  }

  override func mouseDragged(with event: NSEvent) {
    if opensMenu { around?.mouseDragged(with: event) } else { super.mouseDragged(with: event) }
  }

  override func mouseUp(with event: NSEvent) {
    if opensMenu { around?.mouseUp(with: event) } else { super.mouseUp(with: event) }
  }

  override func rightMouseDown(with event: NSEvent) { around?.rightMouseDown(with: event) }
  override func rightMouseUp(with event: NSEvent) { around?.rightMouseUp(with: event) }
}
