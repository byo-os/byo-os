// The content of a window. Widgets get the left button of the mouse, and the engine everything else.

import AppKit
import SwiftUI

@MainActor final class Stage: NSView {
  private let id: NodeID
  private let item: Item
  private weak var session: Session?
  private let content: NSHostingView<RootView>
  /// What a window is dragged with
  private var lastPress: NSEvent?
  /// Those that the engine thinks are down
  private var down: Set<String> = []
  /// What input methods talk to
  private lazy var composer = Composer(stage: self)
  /// What the engine has said last, if something in this window takes text now
  private var field: Typing?

  init(id: NodeID, item: Item, session: Session) {
    self.id = id
    self.item = item
    self.session = session
    content = NSHostingView(rootView: RootView(item: item))
    super.init(frame: NSRect(x: 0, y: 0, width: 1, height: 1))
    // The engine knows how large everything is.
    content.sizingOptions = []
    content.safeAreaRegions = []
    content.frame = bounds
    content.autoresizingMask = [.width, .height]
    addSubview(content)
    let options: NSTrackingArea.Options = [
      .activeInActiveApp, .inVisibleRect, .mouseEnteredAndExited, .mouseMoved, .cursorUpdate,
    ]
    addTrackingArea(NSTrackingArea(rect: .zero, options: options, owner: self, userInfo: nil))
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override var isFlipped: Bool { true }
  override var acceptsFirstResponder: Bool { true }
  override var mouseDownCanMoveWindow: Bool { false }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  /// `point` is one of the view that this is in.
  override func hitTest(_ point: NSPoint) -> NSView? {
    let place: NSPoint = convert(point, from: superview)
    guard bounds.contains(place) else { return nil }
    return receiver(at: place, super.hitTest(point) ?? self)
  }

  /// Whether the view that AppKit has found at a place gets what happens there, or we do. What is in a toolbar of the window
  /// also asks this.
  func receiver(at place: CGPoint, _ found: NSView) -> NSView {
    let front: Item? = item.front(at: place)
    if let type = NSApp.currentEvent?.type {
      // Lists of AppKit scroll by themselves.
      if type == .scrollWheel, front?.isIn("source-list") == true { return found }
      let others: [NSEvent.EventType] = [
        .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp, .scrollWheel, .magnify,
      ]
      if others.contains(type) { return self }
    }
    // The line between two panes, and the bar at the side of a list
    if found is NSSplitView || found is NSScroller { return found }
    guard let front = front, front.hasControl(at: place), let widget = front.look.widget,
      !Stage.opensMenu(widget)
    else { return self }
    return found
  }

  /// Where a view is here, also if the system has put it into another window, as with toolbars of those that fill the screen
  func place(_ rect: NSRect, of view: NSView) -> CGRect? {
    guard let own = window, let other = view.window else { return nil }
    let there: NSRect = view.convert(rect, to: nil)
    if other === own { return convert(there, from: nil) }
    return convert(own.convertFromScreen(other.convertToScreen(there)), from: nil)
  }

  func place(of view: NSView) -> CGRect? { place(view.bounds, of: view) }

  /// It is pressed as soon as the button is down, which buttons of the system don't do.
  private static func opensMenu(_ widget: Widget) -> Bool {
    widget.name == "button" && widget.has("opens-menu") && !widget.has("disabled")
  }

  // The mouse

  private func point(_ event: NSEvent) -> CGPoint {
    guard let other = event.window, let own = window, other !== own else {
      return convert(event.locationInWindow, from: nil)
    }
    let there = NSRect(origin: event.locationInWindow, size: .zero)
    return convert(own.convertFromScreen(other.convertToScreen(there)).origin, from: nil)
  }

  private func move(_ event: NSEvent) { session?.send(Input.pointer(id, point(event))) }

  private func press(_ event: NSEvent, _ button: String, isDown: Bool) {
    move(event)
    if isDown { down.insert(button) } else { down.remove(button) }
    session?.send(Input.button(id, button, down: isDown))
  }

  override func mouseDown(with event: NSEvent) {
    lastPress = event
    if let found = item.front(at: point(event)), let widget = found.look.widget,
      Stage.opensMenu(widget)
    {
      Act(item: found).press()
      return
    }
    let isRight: Bool = event.modifierFlags.contains(.control)
    press(event, isRight ? "right" : "left", isDown: true)
  }

  override func mouseUp(with event: NSEvent) {
    // One that was pressed with Control is still the right one.
    if down.contains("left") {
      press(event, "left", isDown: false)
    } else if down.contains("right") {
      press(event, "right", isDown: false)
    }
  }

  override func rightMouseDown(with event: NSEvent) { press(event, "right", isDown: true) }
  override func rightMouseUp(with event: NSEvent) { press(event, "right", isDown: false) }

  override func otherMouseDown(with event: NSEvent) { other(event, isDown: true) }
  override func otherMouseUp(with event: NSEvent) { other(event, isDown: false) }

  private func other(_ event: NSEvent, isDown: Bool) {
    switch event.buttonNumber {
    case 2: press(event, "middle", isDown: isDown)
    case 3: press(event, "back", isDown: isDown)
    case 4: press(event, "forward", isDown: isDown)
    default: break
    }
  }

  override func mouseMoved(with event: NSEvent) { move(event) }
  override func mouseDragged(with event: NSEvent) { move(event) }
  override func rightMouseDragged(with event: NSEvent) { move(event) }
  override func otherMouseDragged(with event: NSEvent) { move(event) }
  override func mouseEntered(with event: NSEvent) { move(event) }

  override func mouseExited(with event: NSEvent) {
    // While something is dragged, it still belongs to us.
    if down.isEmpty { session?.send(Input.leave(id)) }
  }

  override func scrollWheel(with event: NSEvent) {
    // The engine goes on by itself after the fingers are gone.
    guard event.momentumPhase.isEmpty else { return }
    var phase: Phase = .move
    if event.phase.contains(.began) || event.phase.contains(.mayBegin) { phase = .start }
    if event.phase.contains(.ended) { phase = .end }
    if event.phase.contains(.cancelled) { phase = .cancel }
    move(event)
    session?.send(
      Input.scroll(
        id, x: event.scrollingDeltaX, y: event.scrollingDeltaY,
        isExact: event.hasPreciseScrollingDeltas, scale: window?.backingScaleFactor ?? 1,
        phase: phase))
  }

  /// The window follows the pointer until the button is up, which AppKit doesn't always tell us.
  func drag() {
    guard let event = lastPress, NSEvent.pressedMouseButtons & 1 != 0 else { return }
    window?.performDrag(with: event)
    let timer = Timer(timeInterval: 0.05, repeats: true) { [weak self] (timer: Timer) in
      guard NSEvent.pressedMouseButtons & 1 == 0 else { return }
      timer.invalidate()
      MainActor.assumeIsolated { self?.letGo() }
    }
    RunLoop.main.add(timer, forMode: .common)
  }

  private func letGo() {
    guard down.contains("left") else { return }
    down.remove("left")
    session?.send(Input.button(id, "left", down: false))
  }

  /// Where the mouse is now, also if nobody has told us
  var pointer: CGPoint? {
    window.map { convert($0.mouseLocationOutsideOfEventStream, from: nil) }
  }

  /// Something of AppKit gets all that the mouse does from now on.
  func letGoOfAll() {
    for button in down { session?.send(Input.button(id, button, down: false)) }
    down = []
  }

  /// The mouse is for us again, and can be somewhere else by now.
  func findPointer() {
    if let place = pointer, bounds.contains(place) {
      session?.send(Input.pointer(id, place))
    } else {
      session?.send(Input.leave(id))
    }
  }

  func sendKey(_ key: Key, isDown: Bool, isRepeated: Bool) {
    session?.send(Input.key(id, key, down: isDown, isRepeated: isRepeated))
  }

  // Text

  /// Without one, all keys are only keys.
  override var inputContext: NSTextInputContext? { field == nil ? nil : composer.context }

  func setTyping(_ typing: Typing) {
    let item: Item? = typing.isOn ? typing.node.flatMap { session?.find($0) } : nil
    let new: Typing? = item?.root.id == id ? typing : nil
    guard new != nil || field != nil else { return }
    let old: Typing? = field
    field = new
    if let new = new, new.isSameField(old) {
      // The caret has moved, which it also does while something isn't finished.
      composer.context.invalidateCharacterCoordinates()
      return
    }
    if new?.node != old?.node { composer.reset() }
    if new != nil {
      composer.setSecret(typing.purpose == "password")
      if let window = window, window.firstResponder !== self { window.makeFirstResponder(self) }
    }
    // AppKit only asks for the context again then.
    NSApp.updateWindows()
  }

  /// What an input method makes of a key
  func compose(_ event: NSEvent) -> Composer.Answer {
    guard field != nil else { return .nothing }
    let isShortcut: Bool = !event.modifierFlags.isDisjoint(with: [.command, .control])
    if isShortcut && !composer.hasMarkedText() { return .nothing }
    return composer.handle(event)
  }

  func send(_ input: Input) { session?.send(input) }

  /// Where the caret is on the screen, or else the whole field. What an input method shows is below that.
  var caretPlace: NSRect {
    guard let window = window, let field = field, let node = field.node,
      let place = session?.find(node)?.place
    else { return .zero }
    let caret: CGRect? = field.caret?.rect.offsetBy(dx: place.minX, dy: place.minY)
    return window.convertToScreen(convert(caret ?? place, to: nil))
  }

  // What the pointer looks like

  override func cursorUpdate(with event: NSEvent) { Pointer.shared.cursor.set() }

  func updateCursor() {
    guard let window = window, window.isKeyWindow else { return }
    let place: NSPoint = convert(window.mouseLocationOutsideOfEventStream, from: nil)
    if bounds.contains(place) { Pointer.shared.cursor.set() }
  }
}

/// The cursors of the system for those of CSS
@MainActor final class Pointer {
  static let shared = Pointer()
  private(set) var cursor: NSCursor = .arrow

  func set(_ name: String) {
    switch name {
    case "pointer": cursor = .pointingHand
    case "text": cursor = .iBeam
    case "vertical-text": cursor = .iBeamCursorForVerticalLayout
    case "crosshair", "cell": cursor = .crosshair
    case "grab", "move", "all-scroll": cursor = .openHand
    case "grabbing": cursor = .closedHand
    case "not-allowed", "no-drop": cursor = .operationNotAllowed
    case "copy": cursor = .dragCopy
    case "alias": cursor = .dragLink
    case "context-menu": cursor = .contextualMenu
    case "col-resize", "ew-resize", "e-resize", "w-resize": cursor = .resizeLeftRight
    case "row-resize", "ns-resize", "n-resize", "s-resize": cursor = .resizeUpDown
    case "none": cursor = Pointer.hidden
    // There is none for corners before macOS 15.
    default: cursor = .arrow
    }
  }

  private static let hidden: NSCursor = NSCursor(
    image: NSImage(size: NSSize(width: 1, height: 1)), hotSpot: .zero)
}
