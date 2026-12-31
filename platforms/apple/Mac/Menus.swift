// The menu bar with what every app has. The menus of the app itself aren't here, as the engine doesn't say what is in them.

import AppKit

@MainActor final class Menus: NSObject {
  private weak var host: MacHost?
  private var isGivenBack = false

  func make(for host: MacHost) {
    self.host = host
    let info: [String: Any] = Bundle.main.infoDictionary ?? [:]
    let name: String = info["CFBundleName"] as? String ?? "BYO/OS"
    let bar = NSMenu()
    add(appMenu(name), to: bar)
    add(fileMenu(), to: bar)
    add(editMenu(), to: bar)
    let windows: NSMenu = windowMenu()
    add(windows, to: bar)
    NSApp.mainMenu = bar
    NSApp.windowsMenu = windows
  }

  private func add(_ menu: NSMenu, to bar: NSMenu) {
    let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
    item.submenu = menu
    bar.addItem(item)
  }

  private func appMenu(_ name: String) -> NSMenu {
    let menu = NSMenu(title: name)
    menu.addItem(
      withTitle: "About \(name)",
      action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
    menu.addItem(NSMenuItem.separator())
    let services = NSMenu(title: "Services")
    let item = NSMenuItem(title: "Services", action: nil, keyEquivalent: "")
    item.submenu = services
    menu.addItem(item)
    NSApp.servicesMenu = services
    menu.addItem(NSMenuItem.separator())
    menu.addItem(
      withTitle: "Hide \(name)", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
    let others = NSMenuItem(
      title: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)),
      keyEquivalent: "h")
    others.keyEquivalentModifierMask = [.command, .option]
    menu.addItem(others)
    menu.addItem(
      withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)),
      keyEquivalent: "")
    menu.addItem(NSMenuItem.separator())
    menu.addItem(
      withTitle: "Quit \(name)", action: #selector(NSApplication.terminate(_:)),
      keyEquivalent: "q")
    return menu
  }

  /// A key that nobody in the app had a use for
  func perform(_ event: NSEvent) {
    isGivenBack = true
    _ = NSApp.mainMenu?.performKeyEquivalent(with: event)
    isGivenBack = false
  }

  private func fileMenu() -> NSMenu {
    let menu = NSMenu(title: "File")
    menu.addItem(
      withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
    return menu
  }

  /// The engine gets these keys anyway. If someone chooses one here, they are pressed for them.
  private func editMenu() -> NSMenu {
    let menu = NSMenu(title: "Edit")
    let items: [(String, String, String)] = [
      ("Undo", "z", "KeyZ"), ("Redo", "Z", "KeyZ"), ("", "", ""), ("Cut", "x", "KeyX"),
      ("Copy", "c", "KeyC"), ("Paste", "v", "KeyV"), ("Select All", "a", "KeyA"),
    ]
    for (title, key, code) in items {
      if title.isEmpty {
        menu.addItem(NSMenuItem.separator())
        continue
      }
      let item = NSMenuItem(title: title, action: #selector(press(_:)), keyEquivalent: key)
      item.target = self
      item.representedObject = code
      menu.addItem(item)
    }
    return menu
  }

  @objc private func press(_ item: NSMenuItem) {
    // Otherwise, it would go around in circles.
    guard !isGivenBack, let stage = host?.keyPane?.stage, let code = item.representedObject as? String else {
      return
    }
    var held: [Key] = [Key(key: "Meta", code: "MetaLeft", text: nil)]
    if item.keyEquivalent != item.keyEquivalent.lowercased() {
      held.append(Key(key: "Shift", code: "ShiftLeft", text: nil))
    }
    held.append(Key(key: item.keyEquivalent, code: code, text: nil))
    for key in held { stage.sendKey(key, isDown: true, isRepeated: false) }
    for key in held.reversed() { stage.sendKey(key, isDown: false, isRepeated: false) }
  }

  private func windowMenu() -> NSMenu {
    let menu = NSMenu(title: "Window")
    menu.addItem(
      withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)),
      keyEquivalent: "m")
    menu.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
    let full = NSMenuItem(
      title: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)),
      keyEquivalent: "f")
    full.keyEquivalentModifierMask = [.command, .control]
    menu.addItem(full)
    menu.addItem(NSMenuItem.separator())
    menu.addItem(
      withTitle: "Bring All to Front", action: #selector(NSApplication.arrangeInFront(_:)),
      keyEquivalent: "")
    return menu
  }
}
