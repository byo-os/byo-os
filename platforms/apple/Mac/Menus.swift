// The menu bar. It has the menus of the window that has the keyboard, or the last one that had it. Until there is any, it has what
// every app has.

import AppKit

/// All keys come here before any item gets them.
@MainActor final class MainMenu: NSMenu {
  weak var owner: Menus?

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if owner?.use(event) == true { return true }
    return super.performKeyEquivalent(with: event)
  }
}

@MainActor final class Menus: NSObject {
  /// One of the menus in the bar
  @MainActor private final class Title {
    let item = NSMenuItem(title: "", action: nil, keyEquivalent: "")
    let live: LiveMenu

    init(tell: @escaping MenuTeller) {
      live = LiveMenu(tell: tell)
      item.submenu = live.menu
    }

    func set(_ label: String, _ owner: NodeID?, _ parts: [MenuPart]) {
      if item.title != label { item.title = label }
      // This is the one that is shown.
      if live.menu.title != label { live.menu.title = label }
      live.owner = owner
      live.show(parts)
    }
  }

  private weak var host: MacHost?
  private let main = MainMenu(title: "")
  /// Those of our windows, by the numbers of these
  private var bars: [NodeID: MenuState] = [:]
  private var shown: NodeID?
  private var drawn: MenuState?
  /// Those that the system knows stay the same ones, whichever bar there is.
  private var standard: [String: Title] = [:]
  private var others: [NodeID: Title] = [:]
  private var arranged: [NSMenuItem] = []
  /// Items that do something of AppKit, and lines
  private var known: [String: NSMenuItem] = [:]
  private var editRoles: Set<String> = []
  private var quitID: NodeID?

  /// What a Mac does itself in Window, or what only our own desktop can do
  private static let ofSystem: Set<String> = [
    "minimize", "zoom", "fullscreen", "close", "front", "window", "fill", "center", "tile",
    "screen", "space",
  ]

  func make(for host: MacHost) {
    self.host = host
    main.owner = self
    title("edit").live.onUpdate = { [weak self] in self?.leaveOutSecond() }
    draw()
    NSApp.mainMenu = main
    NSApp.windowsMenu = title("window").live.menu
    // There can be one already.
    show(nil)
  }

  // Which bar there is

  func has(_ window: NodeID) -> Bool { bars[window] != nil }
  func take(_ bar: MenuState) { bars[bar.window] = bar }

  func drop(_ id: NodeID) {
    for (window, bar) in bars where bar.id == id { bars[window] = nil }
  }

  /// That of this window, or else the last one
  func show(_ window: NodeID?) {
    if let window = window { shown = window }
    if shown.flatMap({ bars[$0] }) == nil { shown = bars.keys.first }
    let bar: MenuState? = shown.flatMap { bars[$0] }
    // Before that, there is nothing to put them into.
    guard host != nil, bar != drawn else { return }
    drawn = bar
    draw()
  }

  private func title(_ name: String) -> Title {
    if let known = standard[name] { return known }
    let new: Title = newTitle()
    standard[name] = new
    return new
  }

  private func newTitle() -> Title {
    Title { [weak self] (id: NodeID, event: String) in
      if event == "press", let keys = self?.keys(of: id), Menus.edit(keys) { return }
      self?.tell(id, event)
    }
  }

  private func tell(_ id: NodeID, _ event: String) {
    host?.session?.send(Input.widget(id, event, []))
  }

  private func draw() {
    var titles: [Title] = []
    var names: Set<String> = []
    func add(_ name: String, _ label: String, _ entry: MenuEntry?, _ parts: [MenuPart]) {
      let title: Title = self.title(name)
      title.set(label, entry?.id, parts)
      titles.append(title)
      names.insert(name)
    }
    let all: [MenuEntry] = drawn?.items ?? []
    let app: MenuEntry? = all.first { $0.text("standard") == "app" }
    add("app", appName, app, appParts(app?.items ?? []))
    editRoles = []
    var kept: [NodeID: Title] = [:]
    if drawn == nil {
      add("file", "File", nil, fileParts())
      add("edit", "Edit", nil, editParts())
    }
    for entry in all where entry.id != app?.id {
      let label: String = entry.text("label")
      let name: String = entry.text("standard")
      switch name {
      case "edit" where !names.contains(name):
        editRoles = Set(entry.items.map { $0.text("role") })
        add(name, label, entry, LiveMenu.parts(entry.items))
      case "window" where !names.contains(name):
        add(name, label, entry, windowParts(entry.items))
      case "help" where !names.contains(name):
        // It is always the last one.
        if !names.contains("window") && !hasWindow(all) { add("window", "Window", nil, windowParts([])) }
        add(name, label, entry, LiveMenu.parts(entry.items))
      default:
        let title: Title = others[entry.id] ?? newTitle()
        title.set(label, entry.id, LiveMenu.parts(entry.items))
        kept[entry.id] = title
        titles.append(title)
      }
    }
    if !names.contains("window") { add("window", "Window", nil, windowParts([])) }
    let items: [NSMenuItem] = titles.map { $0.item }
    LiveMenu.arrange(items, before: arranged, in: main)
    arranged = items
    others = kept
    let help: NSMenu? = names.contains("help") ? title("help").live.menu : nil
    if NSApp.helpMenu !== help { NSApp.helpMenu = help }
  }

  private func hasWindow(_ all: [MenuEntry]) -> Bool {
    all.contains { $0.text("standard") == "window" }
  }

  private var appName: String {
    Bundle.main.infoDictionary?["CFBundleName"] as? String ?? "BYO/OS"
  }

  // What is in them

  private func fixed(_ name: String, _ make: () -> NSMenuItem) -> MenuPart {
    let item: NSMenuItem = known[name] ?? make()
    known[name] = item
    return .fixed(item)
  }

  private func line(_ name: String) -> MenuPart { fixed(name) { NSMenuItem.separator() } }

  private func item(
    _ title: String, _ action: Selector, _ key: String = "",
    _ held: NSEvent.ModifierFlags = .command
  ) -> NSMenuItem {
    let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
    item.keyEquivalentModifierMask = held
    return item
  }

  /// Without lines that nothing is between, as some of what was there is somewhere else
  private func tidy(_ entries: [MenuEntry]) -> [MenuEntry] {
    var kept: [MenuEntry] = []
    for entry in entries {
      if entry.isSeparator && (kept.last?.isSeparator ?? true) { continue }
      kept.append(entry)
    }
    if kept.last?.isSeparator == true { kept.removeLast() }
    return kept
  }

  /// Everything is where all apps have it on a Mac.
  private func appParts(_ entries: [MenuEntry]) -> [MenuPart] {
    let name: String = appName
    func one(_ role: String) -> MenuEntry? { entries.first { $0.text("role") == role } }
    let about: MenuEntry? = one("about")
    let settings: MenuEntry? = one("settings")
    let hide: MenuEntry? = one("hide")
    let quit: MenuEntry? = one("quit")
    let placed: [NodeID] = [about, settings, hide, quit].compactMap { $0?.id }
    let rest: [MenuEntry] = tidy(entries.filter { !placed.contains($0.id) })
    quitID = quit?.id

    var parts: [MenuPart] = []
    if let about = about {
      parts.append(.entry(about))
    } else {
      parts.append(
        fixed("about") {
          item("About \(name)", #selector(NSApplication.orderFrontStandardAboutPanel(_:)))
        })
    }
    parts.append(line("app-line-about"))
    if let settings = settings { parts += [.entry(settings), line("app-line-settings")] }
    if !rest.isEmpty { parts += LiveMenu.parts(rest) + [line("app-line-rest")] }
    parts += [fixed("services") { servicesItem() }, line("app-line-services")]
    parts.append(fixed("hide") { item("Hide \(name)", #selector(NSApplication.hide(_:)), "h") })
    parts.append(
      fixed("hide-others") {
        item(
          "Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h",
          [.command, .option])
      })
    parts.append(
      fixed("show-all") { item("Show All", #selector(NSApplication.unhideAllApplications(_:))) })
    parts.append(line("app-line-hide"))
    if let quit = quit {
      parts.append(.entry(quit))
    } else {
      parts.append(
        fixed("quit") { item("Quit \(name)", #selector(NSApplication.terminate(_:)), "q") })
    }
    // The app may be called something else than its bundle, or in another language.
    if let label = hide?.text("label"), !label.isEmpty { known["hide"]?.title = label }
    return parts
  }

  private func servicesItem() -> NSMenuItem {
    let services = NSMenu(title: "Services")
    let item = NSMenuItem(title: "Services", action: nil, keyEquivalent: "")
    item.submenu = services
    NSApp.servicesMenu = services
    return item
  }

  private func fileParts() -> [MenuPart] {
    [fixed("file-close") { item("Close", #selector(NSWindow.performClose(_:)), "w") }]
  }

  /// AppKit adds the windows at the end, and since macOS 15 where they can go to.
  private func windowParts(_ entries: [MenuEntry]) -> [MenuPart] {
    let rest: [MenuEntry] = tidy(entries.filter { !Menus.ofSystem.contains($0.text("role")) })
    let hasClose: Bool = entries.contains { $0.text("role") == "close" }
    var parts: [MenuPart] = []
    // Most apps have it in File.
    if hasClose && !hasKeys("Meta+W", drawn?.items ?? []) {
      parts.append(
        fixed("window-close") { item("Close", #selector(NSWindow.performClose(_:)), "w") })
    }
    parts.append(
      fixed("minimize") { item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m") })
    parts.append(fixed("zoom") { item("Zoom", #selector(NSWindow.performZoom(_:))) })
    parts.append(
      fixed("fullscreen") {
        item(
          "Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control])
      })
    parts.append(line("window-line-size"))
    if !rest.isEmpty { parts += LiveMenu.parts(rest) + [line("window-line-rest")] }
    parts.append(
      fixed("front") { item("Bring All to Front", #selector(NSApplication.arrangeInFront(_:))) })
    return parts
  }

  private func hasKeys(_ keys: String, _ entries: [MenuEntry]) -> Bool {
    entries.contains { $0.text("keys") == keys || hasKeys(keys, $0.items) }
  }

  /// AppKit puts these into Edit by itself. They are only there if the app has none.
  private func leaveOutSecond() {
    let names: [String: String] = [
      "orderFrontCharacterPalette:": "characters", "startDictation:": "dictate",
    ]
    let added: [NSMenuItem] = title("edit").live.others
    for item in added {
      guard let action = item.action, let role = names[NSStringFromSelector(action)] else {
        continue
      }
      item.isHidden = editRoles.contains(role)
    }
    let isAnyLeft: Bool = added.contains { !$0.isSeparatorItem && !$0.isHidden }
    for item in added where item.isSeparatorItem { item.isHidden = !isAnyLeft }
  }

  /// As long as there are no menus of ours. The engine gets these keys anyway. If someone chooses one here, they are pressed for
  /// them.
  private func editParts() -> [MenuPart] {
    let items: [(String, String, String)] = [
      ("Undo", "z", "KeyZ"), ("Redo", "Z", "KeyZ"), ("", "", ""), ("Cut", "x", "KeyX"),
      ("Copy", "c", "KeyC"), ("Paste", "v", "KeyV"), ("Select All", "a", "KeyA"),
    ]
    return items.map { (title: String, key: String, code: String) -> MenuPart in
      if title.isEmpty { return line("edit-line") }
      return fixed("edit-\(title)") {
        let isLarge: Bool = key != key.lowercased()
        let new: NSMenuItem = item(
          title, #selector(press(_:)), key.lowercased(), isLarge ? [.command, .shift] : .command)
        new.target = self
        new.representedObject = code
        return new
      }
    }
  }

  @objc private func press(_ item: NSMenuItem) {
    let isLarge: Bool = item.keyEquivalentModifierMask.contains(.shift)
    if Menus.edit((isLarge ? "Shift+Meta+" : "Meta+") + item.keyEquivalent.uppercased()) { return }
    guard let stage = host?.keyPane?.stage, let code = item.representedObject as? String else {
      return
    }
    let hasShift: Bool = item.keyEquivalentModifierMask.contains(.shift)
    var held: [Key] = [Key(key: "Meta", code: "MetaLeft", text: nil)]
    if hasShift { held.append(Key(key: "Shift", code: "ShiftLeft", text: nil)) }
    let letter: String = item.keyEquivalent
    held.append(Key(key: hasShift ? letter.uppercased() : letter, code: code, text: nil))
    for key in held { stage.sendKey(key, isDown: true, isRepeated: false) }
    for key in held.reversed() { stage.sendKey(key, isDown: false, isRepeated: false) }
  }

  // Fields of AppKit

  private static let edits: [String: String] = [
    "Meta+Z": "undo:", "Shift+Meta+Z": "redo:", "Meta+X": "cut:", "Meta+C": "copy:",
    "Meta+V": "paste:", "Meta+A": "selectAll:",
  ]

  /// Only AppKit knows what is in a field of one of its dialogs, so these must not go to the engine. Says whether such a dialog has
  /// the keyboard, and the keys are some that it understands.
  private static func edit(_ keys: String) -> Bool {
    guard let window = NSApp.keyWindow, !(window is HostWindow), let name = edits[keys] else {
      return false
    }
    NSApp.sendAction(NSSelectorFromString(name), to: nil, from: nil)
    return true
  }

  /// Those that are shown at an item of ours
  private func keys(of id: NodeID) -> String? { entry(id, in: drawn?.items ?? [])?.text("keys") }

  private func entry(_ id: NodeID, in entries: [MenuEntry]) -> MenuEntry? {
    for entry in entries {
      if entry.id == id { return entry }
      if let found = self.entry(id, in: entry.items) { return found }
    }
    return nil
  }

  // Keys

  /// A key that nobody in the app had a use for
  func perform(_ event: NSEvent) { _ = main.performKeyEquivalent(with: event) }

  /// What keys do that are about the system. All others have been with the engine, so the items that show them must not do the same
  /// again. Says whether nothing else should have it.
  fileprivate func use(_ event: NSEvent) -> Bool {
    guard event.type == .keyDown else { return false }
    let held: NSEvent.ModifierFlags = MenuKeys.held(event)
    let key: String = MenuKeys.key(event)
    let window: NSWindow? = NSApp.keyWindow
    if held == .command && Menus.edit("Meta+" + key.uppercased()) { return true }
    if held == [.command, .shift] && Menus.edit("Shift+Meta+" + key.uppercased()) { return true }
    if held == .command {
      switch key {
      case "q":
        if let id = quitID { tell(id, "press") } else { NSApp.terminate(nil) }
        return true
      case "h":
        NSApp.hide(nil)
        return true
      case "m":
        window?.performMiniaturize(nil)
        return true
      case "w":
        window?.performClose(nil)
        return true
      default: break
      }
    }
    if held == [.command, .option] && key == "h" {
      NSApp.hideOtherApplications(nil)
      return true
    }
    if held == [.command, .control] && key == "f" {
      if let window = window, window.collectionBehavior.contains(.fullScreenPrimary) {
        window.toggleFullScreen(nil)
      }
      return true
    }
    return isOurs(event, in: main)
  }

  private func isOurs(_ event: NSEvent, in menu: NSMenu) -> Bool {
    for item in menu.items {
      if let more = item.submenu {
        if more !== NSApp.servicesMenu && isOurs(event, in: more) { return true }
      } else if MenuKeys.fits(item, event) {
        if item.target === self || item.target is LiveMenu { return true }
      }
    }
    return false
  }
}
