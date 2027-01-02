// The host on a Mac: a program that the orchestrator starts, with a window of AppKit for each of ours

import AppKit

@MainActor private var running: MacHost?

/// Toolbars, panes and the buttons of windows are where the language wants them. AppKit doesn't do that by itself for an app that only
/// has its name in other languages, but there are settings for it, which it reads when it starts. They only count for it if they are
/// stored, or come like arguments, and not as defaults that are registered.
private func turnAround() {
  let variables = ProcessInfo.processInfo.environment
  let wanted: [String] = ["LC_ALL", "LC_MESSAGES"].compactMap { variables[$0] }.filter { !$0.isEmpty }
  guard let language = wanted.first ?? Locale.preferredLanguages.first else { return }
  let code = String(language.prefix { $0 != "." && $0 != "@" })
  guard Locale.Language(identifier: code).characterDirection == .rightToLeft else { return }
  let settings = UserDefaults.standard
  let arguments: String = UserDefaults.argumentDomain
  var all: [String: Any] = settings.volatileDomain(forName: arguments)
  for name in ["AppleTextDirection", "NSForceRightToLeftWritingDirection"] { all[name] = "YES" }
  settings.setVolatileDomain(all, forName: arguments)
}

@MainActor func runHost(input: Int, output: Int) -> Int32 {
  signal(SIGPIPE, SIG_IGN)
  // Keys repeat while they are held. The list of accents would have to change what is in the text already.
  UserDefaults.standard.register(defaults: ["ApplePressAndHoldEnabled": false])
  turnAround()
  let app = NSApplication.shared
  let host = MacHost()
  guard let engine = Engine(input: input, output: output, types: widgetTypes + ["sheet"], assets: nil) else {
    return 1
  }
  let session = Session(engine: engine, windows: host)
  session.onEnd = { exit(0) }
  host.session = session
  session.tell(host.surroundings)
  // The application doesn't keep it.
  running = host
  app.setActivationPolicy(.regular)
  app.delegate = host
  app.run()
  return 0
}

@MainActor final class MacHost: NSObject, NSApplicationDelegate, Windows {
  var session: Session?
  private var panes: [NodeID: Pane] = [:]
  /// In the order in which they have come
  private var order: [NodeID] = []
  private let keys = KeyWatch()
  private let menus = Menus()
  private lazy var contextMenus = ContextMenus(host: self)
  private lazy var dialogs = Dialogs(host: self)
  private let shot = Shot()
  private var isPassword = false
  /// One of our windows has the keyboard.
  private var hasKeyboard = false

  func applicationDidFinishLaunching(_ notification: Notification) {
    keys.start()
    menus.make(for: self)
    let center = NotificationCenter.default
    center.addObserver(
      self, selector: #selector(menuOpens(_:)), name: NSMenu.didBeginTrackingNotification,
      object: nil)
    center.addObserver(
      self, selector: #selector(menuCloses(_:)), name: NSMenu.didEndTrackingNotification,
      object: nil)
    let colors: Notification.Name = NSColor.systemColorsDidChangeNotification
    NotificationCenter.default.addObserver(
      self, selector: #selector(restyle(_:)), name: colors, object: nil)
    DistributedNotificationCenter.default().addObserver(
      self, selector: #selector(restyle(_:)),
      name: Notification.Name("AppleInterfaceThemeChangedNotification"), object: nil)
    let contrast: Notification.Name =
      NSWorkspace.accessibilityDisplayOptionsDidChangeNotification
    NSWorkspace.shared.notificationCenter.addObserver(
      self, selector: #selector(restyle(_:)), name: contrast, object: nil)
    session?.update()
  }

  /// From Finder and so on, also before the app has a window
  func application(_ application: NSApplication, open urls: [URL]) { session?.send(Input.open(urls)) }

  /// Any of them, also those of a pop-up button and in the menu bar
  @objc private func menuOpens(_ notification: Notification) { keys.pause() }
  @objc private func menuCloses(_ notification: Notification) { menuIsClosed() }
  func menuIsClosed() { keys.goOn(keyPane?.stage) }

  @objc private func restyle(_ notification: Notification) {
    session?.tell(surroundings)
    session?.restyle()
  }

  /// The appearance of the app can be another one, so this asks the settings. Without a color that someone has chosen, each app
  /// has its own.
  var surroundings: Surroundings {
    let settings = UserDefaults.standard
    let isDark: Bool = settings.string(forKey: "AppleInterfaceStyle") == "Dark"
    let hasAccent: Bool = settings.object(forKey: "AppleAccentColor") != nil
    let color: NSColor? = hasAccent ? NSColor.controlAccentColor.usingColorSpace(.sRGB) : nil
    let accent: String? = color.map(hex)
    return Surroundings(isDark: isDark, accent: accent, palette: palette(isDark))
  }

  /// The colors of AppKit are others in the dark, whatever the app is.
  private func palette(_ isDark: Bool) -> [String: String] {
    let names: [String: NSColor] = [
      "surface": .windowBackgroundColor,
      "titlebar": .windowBackgroundColor,
      "field": .textBackgroundColor,
      "on-field": .textColor,
      "fg": .labelColor,
      "fg-muted": .secondaryLabelColor,
      "line": .separatorColor,
    ]
    var all: [String: String] = [:]
    NSAppearance(named: isDark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
      guard let back: NSColor = NSColor.windowBackgroundColor.usingColorSpace(.sRGB) else { return }
      for (name, color) in names {
        guard let color: NSColor = color.usingColorSpace(.sRGB) else { continue }
        // Text has to be readable on these, so nothing can be seen through them.
        let solid: NSColor? = back.blended(
          withFraction: color.alphaComponent, of: color.withAlphaComponent(1))
        all[name] = solid.map(hex)
      }
    }
    return all
  }

  private func hex(_ color: NSColor) -> String {
    let parts: [CGFloat] = [color.redComponent, color.greenComponent, color.blueComponent]
    let bytes: [Int] = parts.map { Int((min(max($0, 0), 1) * 255).rounded()) }
    return "#" + bytes.map { String(format: "%02x", $0) }.joined()
  }

  /// The app may want to save something, so its windows are closed as if someone had closed each. It ends with the last one.
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let main: [Pane] = order.compactMap { panes[$0] }.filter { $0.state.parent == nil }
    if main.isEmpty { return .terminateNow }
    for pane in main { session?.send(Input.close(pane.id)) }
    return .terminateCancel
  }

  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
    if !hasVisibleWindows, let pane = order.compactMap({ panes[$0] }).first {
      pane.window.deminiaturize(nil)
    }
    return true
  }

  func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

  /// The one that keys go to
  var keyPane: Pane? { panes.values.first { $0.window.isKeyWindow } }

  /// The content of a window that one sees
  func stage(of id: NodeID) -> Stage? {
    guard let pane = panes[id], pane.isShown else { return nil }
    return pane.stage
  }

  /// What a dialog is a sheet of, if it is about a window. That comes now if it isn't there yet.
  func window(for dialog: DialogState) -> NSWindow? {
    if dialog.has("modeless") { return nil }
    var pane: Pane? = dialog.window.flatMap { panes[$0] }
    if pane == nil && dialog.has("parent") {
      pane = keyPane ?? order.compactMap { panes[$0] }.last { $0.isShown }
    }
    guard let found = pane else { return nil }
    show(found.id)
    if found.window.isMiniaturized { found.window.deminiaturize(nil) }
    // A sheet that is there already is what people see.
    var window: NSWindow = found.window
    while let sheet = window.attachedSheet as? HostWindow { window = sheet }
    return window
  }

  /// The menus of the window with the keyboard. Those of a dialog are in the window that it is about.
  private func showBar() {
    var next: NodeID? = keyPane?.id
    while let id = next, !menus.has(id) { next = panes[id]?.state.parent }
    menus.show(next)
  }

  private func take(_ new: [MenuState], gone: [NodeID]) {
    if new.isEmpty && gone.isEmpty { return }
    for id in gone {
      menus.drop(id)
      contextMenus.drop(id)
    }
    for menu in new {
      if menu.isBar { menus.take(menu) } else { contextMenus.take(menu) }
    }
    showBar()
  }

  func apply(_ state: WindowState, _ item: Item) {
    if let pane = panes[state.id] {
      pane.apply(state)
      return
    }
    guard let session = session else { return }
    let pane = Pane(state: state, item: item, session: session)
    pane.onKey = { [weak self] (isKey: Bool) in
      self?.hasKeyboard = isKey
      self?.keepSecret()
      if isKey { self?.showBar() } else { self?.keys.forget() }
    }
    panes[state.id] = pane
    order.append(state.id)
    let id: NodeID = state.id
    // It appears with what is in it, but not never.
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
      MainActor.assumeIsolated { self.show(id) }
    }
  }

  private func show(_ id: NodeID) {
    guard let pane = panes[id], !pane.isShown else { return }
    let parent: Pane? = pane.state.parent.flatMap { panes[$0] }
    let last: Pane? = order.compactMap { panes[$0] }.last { $0.isShown }
    pane.show(parent: parent, after: last)
  }

  /// While someone types a password, no other program may listen.
  private func keepSecret() { SecretKeys.set(isPassword && hasKeyboard) }

  /// Keys that nobody in the app had a use for: a widget with the focus gets them, or else the menu bar.
  private func use(_ left: [KeyLeft]) {
    let focused: Item? = session?.focused
    // A menu stays open for as long as someone wants. The engine has to go on then, which it can't during an update.
    RunLoop.main.perform(inModes: [.common]) {
      MainActor.assumeIsolated {
        for key in left { self.use(key, focused) }
      }
    }
  }

  private func use(_ key: KeyLeft, _ focused: Item?) {
    if key.isPlain, let onKey = focused?.onKey {
      _ = onKey(key.key)
    } else if let event = keys.giveBack(key) {
      menus.perform(event)
    }
  }

  func close(_ id: NodeID) {
    if let window = panes[id]?.window { dialogs.windowCloses(id, window) }
    if panes[id]?.window.isKeyWindow == true {
      // It doesn't say this itself any more.
      hasKeyboard = false
      keepSecret()
    }
    panes[id]?.close()
    panes[id] = nil
    order.removeAll { $0 == id }
  }

  func ask(_ id: NodeID, _ what: String) {
    show(id)
    panes[id]?.ask(what)
  }

  func finish(_ frame: Frame) {
    if let isDark = frame.isDark {
      NSApp.appearance = NSAppearance(named: isDark ? .darkAqua : .aqua)
    }
    for id in order where panes[id]?.hasContent == true { show(id) }
    for pane in panes.values { pane.settle() }
    if let name = frame.cursor {
      Pointer.shared.set(name)
      for pane in panes.values { pane.stage.updateCursor() }
    }
    if let typing = frame.typing {
      for pane in panes.values { pane.stage.setTyping(typing) }
      isPassword = typing.isOn && typing.purpose == "password"
      keepSecret()
    }
    if !frame.keys.isEmpty { use(frame.keys) }
    take(frame.menus, gone: frame.menusGone)
    dialogs.take(frame.dialogs, gone: frame.dialogsGone)
    guard let shot = shot, !frame.isEmpty, let first = order.first, let pane = panes[first],
      pane.isShown
    else { return }
    shot.wait { pane.picture() }
  }
}
