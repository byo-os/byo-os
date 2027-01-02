// The host on iOS: one scene, in which the first window is all there is, and others come on top of it

import UIKit

/// What the engine talks to, from src/lib.rs. UIKit makes the delegate itself, so it can't be given to it.
@MainActor private var ends: (input: Int, output: Int) = (-1, -1)

@MainActor func runHost(input: Int, output: Int) -> Int32 {
  signal(SIGPIPE, SIG_IGN)
  ends = (input, output)
  PickedFiles.begin()
  return UIApplicationMain(
    CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(PhoneApp.self))
}

@MainActor final class PhoneApp: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    let host = PhoneHost.shared
    let made: Engine? = Engine(
      input: ends.input, output: ends.output, types: widgetTypes, assets: nil)
    guard let engine = made else { exit(1) }
    let session = Session(engine: engine, windows: host)
    session.onEnd = { exit(0) }
    host.session = session
    Players.shared.session = session
    NowPlaying.shared.session = session
    Tasks.shared.session = session
    session.tell(host.surroundings)
    session.updateSoon()
    return true
  }

  func application(
    _ application: UIApplication, configurationForConnecting scene: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: scene.role)
    configuration.delegateClass = PhoneScene.self
    return configuration
  }
}

@MainActor final class PhoneScene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    self.window = window
    PhoneHost.shared.connect(window)
    window.makeKeyAndVisible()
  }

  func sceneDidBecomeActive(_ scene: UIScene) { PhoneHost.shared.setActive(true) }
  func sceneWillResignActive(_ scene: UIScene) { PhoneHost.shared.setActive(false) }
}

@MainActor final class PhoneHost: Windows {
  static let shared = PhoneHost()

  var session: Session?
  private var window: UIWindow?
  private var panes: [NodeID: Pane] = [:]
  /// In the order in which they have come, so each is on top of those before it
  private var order: [NodeID] = []
  /// One comes or goes. UIKit can only do one after the other.
  private var isBusy = false
  private var isActive = false
  private var focused: NodeID?
  private var typing: Typing?
  private let shot = Shot()
  private lazy var dialogs = Dialogs(host: self)
  /// `Menus`, if this system has them
  private lazy var menus: AnyObject? = {
    if #available(iOS 17.4, *) { return Menus(host: self) }
    return nil
  }()

  func connect(_ window: UIWindow) {
    self.window = window
    window.rootViewController = UIViewController()
    let changes: [Notification.Name] = [
      UIContentSizeCategory.didChangeNotification,
      UIAccessibility.boldTextStatusDidChangeNotification,
    ]
    for name in changes {
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
        MainActor.assumeIsolated { PhoneHost.shared.session?.restyle() }
      }
    }
    arrange()
  }

  /// That of the screen, as the window can be something else. It changes in the settings or the Control Center, or by itself in
  /// the evening, so it is also read when the app is used again.
  var surroundings: Surroundings {
    let style: UIUserInterfaceStyle = UIScreen.main.traitCollection.userInterfaceStyle
    return Surroundings(isDark: style == .dark, accent: nil)
  }

  func setActive(_ isActive: Bool) {
    self.isActive = isActive
    session?.tell(surroundings)
    tellFocus()
  }

  func apply(_ state: WindowState, _ item: Item) {
    if let pane = panes[state.id] {
      pane.apply(state)
      return
    }
    guard let session = session else { return }
    panes[state.id] = Pane(state: state, item: item, session: session)
    order.append(state.id)
  }

  func stage(of id: NodeID) -> Stage? { panes[id]?.stage }

  func close(_ id: NodeID) {
    dialogs.windowCloses(id)
    panes[id] = nil
    order.removeAll { $0 == id }
  }

  /// All windows are as large as they can be, so there is nothing to do.
  func ask(_ id: NodeID, _ what: String) {}

  func finish(_ frame: Frame) {
    if let isDark = frame.isDark { window?.overrideUserInterfaceStyle = isDark ? .dark : .light }
    if #available(iOS 17.4, *), let menus = menus as? Menus {
      menus.take(frame.menus, gone: frame.menusGone)
    }
    Players.shared.take(frame.players, gone: frame.playersGone)
    NowPlaying.shared.take(frame.playing, gone: frame.playingGone)
    Tasks.shared.take(frame.tasks, gone: frame.tasksGone)
    dialogs.take(frame.dialogs, gone: frame.dialogsGone)
    let hasDialogs: Bool = !frame.dialogs.isEmpty || !frame.dialogsGone.isEmpty
    if !frame.windows.isEmpty || !frame.closed.isEmpty || hasDialogs { arrange() }
    for pane in panes.values where pane.isViewLoaded { pane.settle() }
    if let new = frame.typing {
      let isMove: Bool = new.isOn && new.isSameField(typing)
      typing = new
      // If only the caret has moved, the keyboard stays as it is, also if someone has put it away.
      if isMove, let id = focused { panes[id]?.stage.moveCaret(new) } else { giveKeyboard() }
    }
    guard let shot = shot, !frame.isEmpty, let first = order.first, let pane = panes[first],
      pane.hasContent
    else { return }
    shot.wait { pane.picture() }
  }

  /// Bring one step closer to how it should be, and then the next one.
  func arrange() {
    guard !isBusy, let window = window else { return }
    var wanted: [UIViewController] = order.compactMap { panes[$0] }
    // A question can come before any window.
    if wanted.isEmpty, let root = window.rootViewController { wanted = [root] }
    if let question = dialogs.front { wanted.append(question) }
    guard let first = wanted.first else { return }
    guard let root = window.rootViewController, root === first else {
      if let old = window.rootViewController, old.presentedViewController != nil {
        step { (done: @escaping () -> Void) in old.dismiss(animated: false, completion: done) }
      } else {
        window.rootViewController = first
        arrange()
      }
      return
    }
    var top: UIViewController = root
    var next = 1
    while next < wanted.count, top.presentedViewController === wanted[next] {
      top = wanted[next]
      next += 1
    }
    let last: UIViewController = top
    // Someone has just answered it. This comes again once it is gone.
    if let old = last.presentedViewController, old.isBeingDismissed, !(old is Pane) {
      arrangeSoon()
      return
    }
    if last.presentedViewController != nil {
      step { (done: @escaping () -> Void) in last.dismiss(animated: true, completion: done) }
    } else if next < wanted.count {
      let new: UIViewController = wanted[next]
      if !(new is Pane), last.viewIfLoaded?.window == nil {
        // Nothing can be on top of what isn't on the screen yet.
        arrangeSoon()
        return
      }
      step { (done: @escaping () -> Void) in last.present(new, animated: true, completion: done) }
    }
    tellFocus()
  }

  /// For what UIKit tells nobody about
  private func arrangeSoon() {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
      MainActor.assumeIsolated { self.arrange() }
    }
  }

  private func step(_ run: (@escaping () -> Void) -> Void) {
    isBusy = true
    run { [weak self] in
      self?.isBusy = false
      self?.arrange()
    }
  }

  private func tellFocus() {
    // While there is a question, the keyboard is for that.
    let new: NodeID? = isActive && dialogs.front == nil ? order.last : nil
    if new != focused {
      if let old = focused, panes[old] != nil { session?.send(Input.focus(old, false)) }
      focused = new
      if let id = new { session?.send(Input.focus(id, true)) }
    }
    giveKeyboard()
  }

  /// Only once the window is there, so this comes again when it is.
  private func giveKeyboard() {
    guard let id = focused, let pane = panes[id], pane.viewIfLoaded?.window != nil else { return }
    pane.stage.takeKeys()
    if let typing = typing { pane.stage.setTyping(typing) }
  }
}
