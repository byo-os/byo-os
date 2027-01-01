// Menus that open where the pointer is, or below a button

import AppKit

@MainActor final class ContextMenus: NSObject {
  @MainActor private final class Opened {
    let id: NodeID
    let live: LiveMenu
    var hasPressed = false
    /// We have closed it, and not someone who uses it.
    var isCancelled = false
    /// The engine doesn't have it any more.
    var isGone = false

    init(id: NodeID, live: LiveMenu) {
      self.id = id
      self.live = live
    }
  }

  private weak var host: MacHost?
  private var next: MenuState?
  private var shown: Opened?
  /// Those that we have said are closed. The engine can still have them for a while.
  private var closed: Set<NodeID> = []
  private static let gap: CGFloat = 4

  init(host: MacHost) {
    self.host = host
    super.init()
  }

  /// One is new, or something in it is different.
  func take(_ state: MenuState) {
    if closed.contains(state.id) { return }
    if let shown = shown, shown.id == state.id {
      if !shown.isCancelled { shown.live.show(LiveMenu.parts(state.items)) }
      return
    }
    next = state
    if let shown = shown { cancel(shown) } else { showSoon() }
  }

  func drop(_ id: NodeID) {
    closed.remove(id)
    if next?.id == id { next = nil }
    guard let shown = shown, shown.id == id else { return }
    shown.isGone = true
    cancel(shown)
  }

  private func cancel(_ menu: Opened) {
    menu.isCancelled = true
    menu.live.menu.cancelTracking()
  }

  /// It stays open for as long as someone wants, and the engine has to go on then. It can't during an update.
  private func showSoon() {
    RunLoop.main.perform(inModes: [.common]) {
      MainActor.assumeIsolated { self.show() }
    }
  }

  private func send(_ id: NodeID, _ event: String, _ props: [[String]] = []) {
    host?.session?.send(Input.widget(id, event, props))
  }

  private func show() {
    guard shown == nil, let state = next else { return }
    next = nil
    guard let stage = host?.stage(of: state.window) else {
      closed.insert(state.id)
      send(state.id, "close")
      return
    }
    let live = LiveMenu { [weak self] (id: NodeID, event: String) in
      if event == "press" { self?.shown?.hasPressed = true }
      self?.send(id, event)
    }
    live.show(LiveMenu.parts(state.items))
    let opened = Opened(id: state.id, live: live)
    shown = opened
    // All that the mouse does from now on is for the menu.
    stage.letGoOfAll()
    let corner: NSPoint = place(of: state, live.menu, in: stage)
    // This comes back once it is closed.
    let isChosen: Bool = live.menu.popUp(positioning: nil, at: corner, in: stage)
    let press: CGPoint? = isChosen || opened.isCancelled ? nil : pressElsewhere(stage)
    host?.menuIsClosed()
    stage.findPointer()
    if isChosen && !opened.hasPressed {
      // What was chosen comes before that.
      RunLoop.main.perform(inModes: [.common]) {
        MainActor.assumeIsolated { self.finish(opened, nil) }
      }
    } else {
      finish(opened, press)
    }
  }

  private func finish(_ opened: Opened, _ press: CGPoint?) {
    shown = nil
    if !opened.isGone {
      closed.insert(opened.id)
      var props: [[String]] = []
      if let press = press {
        props = [["client-x", String(Double(press.x))], ["client-y", String(Double(press.y))]]
      }
      send(opened.id, "close", props)
    }
    if next != nil { showSoon() }
  }

  /// Where in the window someone has pressed, if that has closed it
  private func pressElsewhere(_ stage: Stage) -> CGPoint? {
    let kinds: [NSEvent.EventType] = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
    let isDown: Bool = NSApp.currentEvent.map { kinds.contains($0.type) } ?? false
    guard isDown || NSEvent.pressedMouseButtons != 0, let place = stage.pointer,
      stage.bounds.contains(place)
    else { return nil }
    return place
  }

  /// Its top left corner
  private func place(of state: MenuState, _ menu: NSMenu, in stage: Stage) -> NSPoint {
    let at: CGRect = state.at.rect
    if state.has("at-pointer"), let pointer = stage.pointer { return pointer }
    guard at.width > 0 || at.height > 0 else { return at.origin }
    let gap: CGFloat = ContextMenus.gap
    let below = NSPoint(x: at.minX, y: at.maxY + gap)
    guard let window = stage.window, let screen = window.screen else { return below }
    let around: NSRect = window.convertToScreen(stage.convert(at, to: nil))
    let space: NSRect = screen.visibleFrame
    let height: CGFloat = menu.size.height + gap
    let fitsBelow: Bool = around.minY - height >= space.minY
    let fitsAbove: Bool = around.maxY + height <= space.maxY
    return fitsBelow || !fitsAbove ? below : NSPoint(x: at.minX, y: at.minY - height)
  }
}
