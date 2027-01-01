// The content of a window. Widgets get the fingers that are on them, and the engine all others.

import UIKit

@MainActor final class Stage: UIView, UIGestureRecognizerDelegate {
  private let id: NodeID
  private let item: Item
  private weak var session: Session?
  private var fingers: [UITouch: UInt64] = [:]
  private var lastFinger: UInt64 = 0
  /// Where a finger or the mouse was last
  private(set) var lastPlace: CGPoint = .zero
  /// The button of a mouse that is down
  private var button: String?
  private let pan = UIPanGestureRecognizer()
  private var swiping: UInt64 = 0
  private lazy var typing: TypingView = TypingView(stage: self)
  /// What the engine has said last, if that is about this window
  private var field: Typing?

  init(id: NodeID, item: Item, session: Session) {
    self.id = id
    self.item = item
    self.session = session
    super.init(frame: .zero)
    isMultipleTouchEnabled = true
    addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hover(_:))))
    let wheel = UIPanGestureRecognizer(target: self, action: #selector(scroll(_:)))
    wheel.allowedScrollTypesMask = .all
    // Only wheels and touchpads
    wheel.allowedTouchTypes = []
    addGestureRecognizer(wheel)
    pan.addTarget(self, action: #selector(swipe(_:)))
    pan.delegate = self
    addGestureRecognizer(pan)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  private func front(at point: CGPoint) -> Widget? { item.front(at: point)?.look.widget }

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    guard let found = super.hitTest(point, with: event) else { return nil }
    if item.front(at: point)?.hasControl(at: point) == true { return found }
    // What the system has made gets its fingers itself, except for those on what we draw in it.
    var next: UIView? = found
    while let view = next, view !== self {
      if view is TouchView { return view }
      if view is UIBarPositioning || view is UITabBar || view is UICollectionView { return found }
      next = view.superview
    }
    return self
  }

  /// How much of it is covered at the bottom
  var coveredBottom: CGFloat = 0

  // Fingers, and the mouse

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    for touch in touches {
      lastPlace = touch.location(in: self)
      if touch.type == .indirectPointer {
        let isRight: Bool = event?.buttonMask.contains(.secondary) ?? false
        let name: String = isRight ? "right" : "left"
        button = name
        session?.send(Input.pointer(id, touch.location(in: self)))
        session?.send(Input.button(id, name, down: true))
      } else {
        lastFinger += 1
        fingers[touch] = lastFinger
        session?.send(Input.touch(id, finger: lastFinger, .start, touch.location(in: self)))
      }
    }
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { tell(touches, .move) }
  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { tell(touches, .end) }
  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    tell(touches, .cancel)
  }

  private func tell(_ touches: Set<UITouch>, _ phase: Phase) {
    for touch in touches {
      let place: CGPoint = touch.location(in: self)
      lastPlace = place
      if touch.type == .indirectPointer {
        session?.send(Input.pointer(id, place))
        if phase != .move, let name = button {
          button = nil
          session?.send(Input.button(id, name, down: false))
        }
      } else if let finger = fingers[touch] {
        if phase != .move { fingers[touch] = nil }
        session?.send(Input.touch(id, finger: finger, phase, place))
        if phase == .end { showKeyboard(at: place) }
      }
    }
  }

  /// What a widget is in can be scrolled with a finger that began on it, unless the widget itself is dragged.
  override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    guard recognizer === pan else { return super.gestureRecognizerShouldBegin(recognizer) }
    guard let widget = front(at: start(pan)), widget.isControl else { return false }
    return widget.name != "slider"
  }

  /// Where the finger was put down
  private func start(_ pan: UIPanGestureRecognizer) -> CGPoint {
    let place: CGPoint = pan.location(in: self)
    let way: CGPoint = pan.translation(in: self)
    return CGPoint(x: place.x - way.x, y: place.y - way.y)
  }

  @objc private func swipe(_ pan: UIPanGestureRecognizer) {
    let place: CGPoint = pan.location(in: self)
    switch pan.state {
    case .began:
      lastFinger += 1
      swiping = lastFinger
      session?.send(Input.touch(id, finger: swiping, .start, start(pan)))
      session?.send(Input.touch(id, finger: swiping, .move, place))
    case .changed: session?.send(Input.touch(id, finger: swiping, .move, place))
    case .ended: session?.send(Input.touch(id, finger: swiping, .end, place))
    case .cancelled, .failed: session?.send(Input.touch(id, finger: swiping, .cancel, place))
    default: break
    }
  }

  @objc private func hover(_ pointer: UIHoverGestureRecognizer) {
    switch pointer.state {
    case .began, .changed: session?.send(Input.pointer(id, pointer.location(in: self)))
    case .ended, .cancelled:
      // It is also over if the button goes down.
      if button == nil { session?.send(Input.leave(id)) }
    default: break
    }
  }

  @objc private func scroll(_ pan: UIPanGestureRecognizer) {
    let way: CGPoint = pan.translation(in: self)
    pan.setTranslation(.zero, in: self)
    let phase: Phase
    switch pan.state {
    case .began: phase = .start
    case .changed: phase = .move
    case .ended: phase = .end
    case .cancelled, .failed: phase = .cancel
    default: return
    }
    session?.send(Input.pointer(id, pan.location(in: self)))
    session?.send(
      Input.scroll(
        id, x: way.x, y: way.y, isExact: true, scale: max(traitCollection.displayScale, 1),
        phase: phase))
  }

  // Keys

  override var canBecomeFirstResponder: Bool { true }

  func takeKeys() {
    if !typing.isFirstResponder { becomeFirstResponder() }
  }

  func setTyping(_ new: Typing) {
    let item: Item? = new.isOn ? new.node.flatMap { session?.find($0) } : nil
    guard let place = item?.place, item?.root.id == id else {
      field = nil
      typing.reset()
      if typing.isFirstResponder { becomeFirstResponder() }
      return
    }
    if field?.node != new.node { typing.reset() }
    field = new
    if typing.superview == nil { addSubview(typing) }
    // Lists of words are next to it.
    typing.frame = place
    typing.show(new)
  }

  func moveCaret(_ new: Typing) {
    guard field != nil, let place = new.node.flatMap({ session?.find($0) })?.place else { return }
    field = new
    typing.frame = place
    typing.caret = new.caret?.rect
  }

  /// Someone has put the keyboard away, and touches the field again, which has the focus already.
  private func showKeyboard(at place: CGPoint) {
    guard let field = field, !typing.isFirstResponder, let node = field.node,
      session?.find(node)?.place.contains(place) == true
    else { return }
    setTyping(field)
  }

  func send(_ input: Input) { session?.send(input) }

  func sendKey(_ key: Key, isDown: Bool) {
    session?.send(Input.key(id, key, down: isDown))
  }

  // While `typing` has the keyboard, it has seen these already, and has only passed on what isn't for us.

  override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if typing.isFirstResponder || !tell(presses, isDown: true) {
      super.pressesBegan(presses, with: event)
    }
  }

  override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if typing.isFirstResponder || !tell(presses, isDown: false) {
      super.pressesEnded(presses, with: event)
    }
  }

  override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if typing.isFirstResponder || !tell(presses, isDown: false) {
      super.pressesCancelled(presses, with: event)
    }
  }

  /// Whether they are keys of a keyboard
  @discardableResult func tell(_ presses: Set<UIPress>, isDown: Bool) -> Bool {
    let keys: [UIKey] = presses.compactMap { $0.key }
    for key in keys { sendKey(Keys.named(key), isDown: isDown) }
    return !keys.isEmpty
  }
}
