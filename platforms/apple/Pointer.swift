import SwiftUI

extension Node {
  var inputEvents: Set<String> {
    Set(
      self["events"].split(separator: ",").compactMap {
        $0.split(whereSeparator: \.isWhitespace).first.map(String.init)
      })
  }
}

extension Host {
  // A drawing surface owns the whole hit region. Keep nested controls
  // and scroll containers in the native responder chain.
  func pointerSurface(_ n: Node) -> Bool {
    let events = n.inputEvents
    guard events.contains("pointerdown"), !n.has("draggable"), n.overflowAxis.isEmpty else {
      return false
    }
    func interactive(_ child: Node) -> Bool {
      if child.classes.contains("pointer-events-none") || child.hidden { return false }
      if !["view", "layer", "text", "icon", "image"].contains(child.kind)
        || !child.overflowAxis.isEmpty || child.has("draggable")
      {
        return true
      }
      if !child.inputEvents.isDisjoint(with: [
        "pointerdown", "click", "pointerup", "pointermove", "scroll", "pinch",
      ]) {
        return true
      }
      return child.children.contains { id in nodes[id].map(interactive) ?? false }
    }
    return !n.children.contains { id in nodes[id].map(interactive) ?? false }
  }
}

struct PointerSample {
  var point: CGPoint
  var client: CGPoint
  var kind: String
  var id: Int = 1
  var button: Int = 0
  var buttons: Int = 0
  var flags: EventModifiers = []
  var pressure: CGFloat?
  var fields: Object {
    var props: Object = [
      "x": String(Double(point.x)), "y": String(Double(point.y)),
      "client-x": String(Double(client.x)), "client-y": String(Double(client.y)),
      "button": String(button), "buttons": String(buttons),
      "pointer-type": kind, "pointer-id": String(id),
    ]
    if let pressure { props["pressure"] = String(Double(pressure)) }
    if flags.contains(.command) { props["mod-meta"] = true }
    if flags.contains(.control) { props["mod-ctrl"] = true }
    if flags.contains(.shift) { props["mod-shift"] = true }
    if flags.contains(.option) { props["mod-alt"] = true }
    return props
  }
}

@MainActor final class PointerStream {
  weak var host: Host?
  var key = ""
  var area: CGSize?
  var held: [Int: PointerSample] = [:]
  var start: [Int: CGPoint] = [:]
  var events = Set<String>()
  func connect(_ host: Host, _ node: Node) {
    if self.host !== host || key != node.id || node.has("disabled") { cancel() }
    self.host = host
    key = node.id
    events = node.inputEvents
  }
  func send(_ phase: String, _ sample: PointerSample, _ extra: Object = [:]) {
    guard events.contains(phase), let host, let node = host.nodes[key] else { return }
    var props = sample.fields
    if let size = area {
      props["width"] = String(Double(size.width))
      props["height"] = String(Double(size.height))
    }
    props["target"] = key
    props.merge(extra) { _, new in new }
    host.event(node, phase, props)
  }
  func begin(_ p: PointerSample) {
    held[p.id] = p
    start[p.id] = p.point
    send("pointerdown", p)
  }
  func move(_ p: PointerSample) {
    if held[p.id] != nil { held[p.id] = p }
    if let at = start[p.id], hypot(at.x - p.point.x, at.y - p.point.y) > 8 { start[p.id] = nil }
    send("pointermove", p)
  }
  func finish(_ p: PointerSample, taps: Int = 1, cancelled: Bool = false) {
    guard held[p.id] != nil else { return }
    let click = start[p.id] != nil
    if p.buttons == 0 || cancelled {
      held[p.id] = nil
      start[p.id] = nil
    } else {
      held[p.id] = p
    }
    send(
      cancelled
        ? (events.contains("pointercancel") ? "pointercancel" : "lostpointercapture") : "pointerup",
      p)
    if !cancelled && click {
      send(p.button == 0 ? "click" : "auxclick", p)
      if p.button == 0 && taps == 2 { send("dblclick", p) }
    }
    if p.kind != "mouse" && p.buttons == 0 { send("pointerleave", p) }
  }
  func cancel() {
    for var p in Array(held.values) {
      p.buttons = 0
      finish(p, cancelled: true)
    }
  }
}

#if os(macOS)
  struct PointerSurface: NSViewRepresentable {
    let host: Host
    let node: Node
    func makeNSView(context: Context) -> PointerView { PointerView() }
    func updateNSView(_ view: PointerView, context: Context) {
      view.stream.connect(host, node)
      view.refreshTracking()
    }
    static func dismantleNSView(_ view: PointerView, coordinator: ()) { view.stream.cancel() }
  }

  final class PointerView: NSView {
    let stream = PointerStream()
    private var tracking: NSTrackingArea?
    override var isFlipped: Bool { true }
    override func layout() {
      super.layout()
      stream.area = bounds.size
    }
    func refreshTracking() {
      let needed = !stream.events.isDisjoint(with: ["pointermove", "pointerenter", "pointerleave"])
      guard needed != (tracking != nil) else { return }
      if let tracking {
        removeTrackingArea(tracking)
        self.tracking = nil
      }
      guard !stream.events.isDisjoint(with: ["pointermove", "pointerenter", "pointerleave"]) else {
        return
      }
      let area = NSTrackingArea(
        rect: .zero,
        options: [.activeInKeyWindow, .inVisibleRect, .mouseEnteredAndExited, .mouseMoved],
        owner: self, userInfo: nil)
      addTrackingArea(area)
      tracking = area
    }
    func sample(_ event: NSEvent, button: Int = 0, buttons: Int? = nil) -> PointerSample {
      let point = convert(event.locationInWindow, from: nil)
      var client = point
      if let root = window?.contentView {
        client = root.convert(event.locationInWindow, from: nil)
        if !root.isFlipped { client.y = root.bounds.height - client.y }
      }
      var flags: EventModifiers = []
      let keys = event.modifierFlags
      if keys.contains(.command) { flags.insert(.command) }
      if keys.contains(.option) { flags.insert(.option) }
      if keys.contains(.control) { flags.insert(.control) }
      if keys.contains(.shift) { flags.insert(.shift) }
      return PointerSample(
        point: point, client: client, kind: "mouse", button: button,
        buttons: buttons ?? Int(NSEvent.pressedMouseButtons), flags: flags)
    }
    func mouse(_ event: NSEvent, _ phase: String) {
      // AppKit-created secondary events can carry buttonNumber zero.
      // The event type is definitive for the two standard buttons.
      let native: Int
      switch event.type {
      case .rightMouseDown, .rightMouseUp, .rightMouseDragged: native = 1
      case .leftMouseDown, .leftMouseUp, .leftMouseDragged: native = 0
      default: native = event.buttonNumber
      }
      let button = native == 1 ? 2 : native == 2 ? 1 : native
      let bit = 1 << native
      var mask = stream.held[1]?.buttons ?? 0
      if phase == "down" { mask |= bit }
      if phase == "up" { mask &= ~bit }
      let p = sample(event, button: button, buttons: mask)
      switch phase {
      case "down": stream.begin(p)
      case "up": stream.finish(p, taps: event.clickCount)
      default: stream.move(p)
      }
    }
    override func mouseDown(with e: NSEvent) { mouse(e, "down") }
    override func rightMouseDown(with e: NSEvent) { mouse(e, "down") }
    override func otherMouseDown(with e: NSEvent) { mouse(e, "down") }
    override func mouseUp(with e: NSEvent) { mouse(e, "up") }
    override func rightMouseUp(with e: NSEvent) { mouse(e, "up") }
    override func otherMouseUp(with e: NSEvent) { mouse(e, "up") }
    override func mouseDragged(with e: NSEvent) { mouse(e, "drag") }
    override func rightMouseDragged(with e: NSEvent) { mouse(e, "drag") }
    override func otherMouseDragged(with e: NSEvent) { mouse(e, "drag") }
    override func mouseMoved(with e: NSEvent) { stream.move(sample(e)) }
    override func mouseEntered(with e: NSEvent) { stream.send("pointerenter", sample(e)) }
    override func mouseExited(with e: NSEvent) { stream.send("pointerleave", sample(e)) }
    override func scrollWheel(with e: NSEvent) {
      guard stream.events.contains("scroll") else {
        super.scrollWheel(with: e)
        return
      }
      let scale: CGFloat = e.hasPreciseScrollingDeltas ? 1 : 20
      var fields: Object = [
        "delta-x": String(Double(scale * e.scrollingDeltaX)),
        "delta-y": String(Double(scale * e.scrollingDeltaY)),
      ]
      if !e.phase.isEmpty || !e.momentumPhase.isEmpty {
        let phase = e.momentumPhase.isEmpty ? e.phase : e.momentumPhase
        fields["phase"] =
          !phase.intersection([.ended, .cancelled]).isEmpty
          ? "end" : e.momentumPhase.isEmpty ? "move" : "momentum"
      }
      stream.send("scroll", sample(e), fields)
    }
    override func viewWillMove(toWindow window: NSWindow?) {
      if window == nil { stream.cancel() }
      super.viewWillMove(toWindow: window)
    }
  }
#endif

#if os(iOS)
  struct PointerSurface: UIViewRepresentable {
    let host: Host
    let node: Node
    func makeUIView(context: Context) -> PointerView { PointerView() }
    func updateUIView(_ view: PointerView, context: Context) {
      view.stream.connect(host, node)
      view.configure(node)
    }
    static func dismantleUIView(_ view: PointerView, coordinator: ()) { view.cancelAll() }
  }

  // Keep individual fingers separate for drawing and remote trackpads. UIKit
  // cancels outstanding touches when an enclosing scroll view takes over.
  final class PointerView: UIView {
    let stream = PointerStream()
    override func layoutSubviews() {
      super.layoutSubviews()
      stream.area = bounds.size
    }
    private var contacts: [ObjectIdentifier: Int] = [:]
    private var nextPointer = 1
    private var holds: [Int: Task<Void, Never>] = [:]
    private var direct = false
    private var scale: CGFloat = 1
    private var origin = CGPoint.zero
    private lazy var pan = UIPanGestureRecognizer(
      target: self, action: #selector(scrollGesture(_:)))
    private var inertia: Task<Void, Never>?
    private var selecting = false
    private lazy var pinch = UIPinchGestureRecognizer(target: self, action: #selector(zoom(_:)))
    private lazy var hover = UIHoverGestureRecognizer(target: self, action: #selector(point(_:)))
    func configure(_ node: Node) {
      isMultipleTouchEnabled = true
      direct = node["touch-action"] == "none"
      if pinch.view == nil {
        pan.maximumNumberOfTouches = 1
        pan.allowedScrollTypesMask = .all
        addGestureRecognizer(pan)
        addGestureRecognizer(pinch)
        addGestureRecognizer(hover)
      }
      pan.isEnabled = node["touch-action"] == "scroll" && stream.events.contains("scroll")
      pinch.isEnabled = stream.events.contains("pinch")
      hover.isEnabled = !stream.events.isDisjoint(with: [
        "pointermove", "pointerenter", "pointerleave",
      ])
    }
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
      if recognizer === pan && selecting { return false }
      return super.gestureRecognizerShouldBegin(recognizer)
    }
    private func stopMomentum() {
      inertia?.cancel()
      inertia = nil
    }
    @objc private func scrollGesture(_ gesture: UIPanGestureRecognizer) {
      let point = gesture.location(in: self)
      let sample = PointerSample(
        point: point, client: gesture.location(in: window),
        kind: gesture.numberOfTouches > 0 ? "touch" : "mouse")
      let delta = gesture.translation(in: self)
      gesture.setTranslation(.zero, in: self)
      switch gesture.state {
      case .began:
        beginScroll(sample)
        moveScroll(sample, delta: delta)
      case .changed: moveScroll(sample, delta: delta)
      case .ended: endScroll(sample, velocity: gesture.velocity(in: self))
      default: endScroll(sample, velocity: .zero)
      }
    }
    func beginScroll(_ sample: PointerSample) {
      stopMomentum()
      for hold in holds.values { hold.cancel() }
      holds.removeAll()
      stream.cancel()
    }
    func moveScroll(_ sample: PointerSample, delta: CGPoint, phase: String = "move") {
      stream.send(
        "scroll", sample,
        ["phase": phase, "delta-x": String(Double(delta.x)), "delta-y": String(Double(delta.y))])
    }
    func endScroll(_ sample: PointerSample, velocity: CGPoint) {
      moveScroll(sample, delta: .zero, phase: "end")
      guard hypot(velocity.x, velocity.y) > 80 else { return }
      let factor = UIScrollView.DecelerationRate.normal.rawValue
      inertia = Task { [weak self] in
        var speed = velocity
        var last = CACurrentMediaTime()
        while hypot(speed.x, speed.y) > 20 {
          do { try await Task.sleep(for: .milliseconds(16)) } catch { return }
          guard let self, self.window != nil else { return }
          let now = CACurrentMediaTime()
          let dt = min(now - last, 0.05)
          last = now
          let decay = pow(Double(factor), dt * 1000)
          self.moveScroll(
            sample, delta: CGPoint(x: speed.x * dt, y: speed.y * dt), phase: "momentum")
          speed = CGPoint(x: speed.x * decay, y: speed.y * decay)
        }
      }
    }
    func cancelAll() {
      stopMomentum()
      selecting = false
      for hold in holds.values { hold.cancel() }
      holds.removeAll()
      contacts.removeAll()
      stream.cancel()
    }
    override func didMoveToWindow() {
      super.didMoveToWindow()
      if window == nil { cancelAll() }
    }
    @objc private func point(_ gesture: UIHoverGestureRecognizer) {
      let p = PointerSample(
        point: gesture.location(in: self), client: gesture.location(in: window), kind: "mouse")
      switch gesture.state {
      case .began: stream.send("pointerenter", p)
      case .changed: stream.move(p)
      case .ended, .cancelled: stream.send("pointerleave", p)
      default: break
      }
    }
    @objc private func zoom(_ gesture: UIPinchGestureRecognizer) {
      let phase: String
      switch gesture.state {
      case .began:
        cancelAll()
        phase = "start"
        scale = 1
      case .changed: phase = "move"
      case .ended: phase = "end"
      default: phase = "cancel"
      }
      if gesture.numberOfTouches >= 2 { origin = gesture.location(in: self) }
      let p = PointerSample(point: origin, client: convert(origin, to: window), kind: "touch")
      stream.send(
        "pinch", p,
        [
          "phase": phase, "source": "touch", "scale": String(Double(gesture.scale)),
          "delta": String(Double(gesture.scale / max(0.001, scale))),
        ])
      scale = gesture.scale
    }
    func begin(_ p: PointerSample) {
      stopMomentum()
      selecting = false
      stream.send("pointerenter", p)
      stream.begin(p)
      guard !direct, p.kind == "touch", contacts.count <= 1 else {
        for hold in holds.values { hold.cancel() }
        return
      }
      holds[p.id] = Task { [weak self] in
        do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
        guard let self, stream.start[p.id] != nil, var menu = stream.held[p.id] else { return }
        self.selecting = true
        menu.button = 2
        menu.buttons |= 2
        stream.send("pointerdown", menu)
        menu.buttons &= ~2
        stream.send("pointerup", menu)
        stream.send("auxclick", menu)
        stream.start[p.id] = nil
      }
    }
    func finish(_ p: PointerSample, taps: Int, cancelled: Bool) {
      selecting = false
      holds.removeValue(forKey: p.id)?.cancel()
      stream.finish(p, taps: taps, cancelled: cancelled)
    }
    private func route(_ touches: Set<UITouch>, _ event: UIEvent?, _ phase: UITouch.Phase) {
      for touch in touches {
        let key = ObjectIdentifier(touch)
        if phase == .began {
          guard contacts.count < 98 else { continue }
          repeat {
            nextPointer = nextPointer >= 99 ? 2 : nextPointer + 1
          } while contacts.values.contains(nextPointer)
          contacts[key] = nextPointer
        }
        guard let id = contacts[key] else { continue }
        let kind =
          touch.type == .pencil ? "pen" : touch.type == .indirectPointer ? "mouse" : "touch"
        let flags = event?.modifierFlags ?? []
        var modifiers: EventModifiers = []
        if flags.contains(.command) { modifiers.insert(.command) }
        if flags.contains(.control) { modifiers.insert(.control) }
        if flags.contains(.alternate) { modifiers.insert(.option) }
        if flags.contains(.shift) { modifiers.insert(.shift) }
        let mask = event?.buttonMask.rawValue ?? 0
        let button = stream.held[id]?.button ?? (mask & 2 != 0 ? 2 : mask & 4 != 0 ? 1 : 0)
        let samples =
          phase == .moved && direct ? event?.coalescedTouches(for: touch) ?? [touch] : [touch]
        for sample in samples {
          let p = PointerSample(
            point: sample.preciseLocation(in: self), client: sample.preciseLocation(in: window),
            kind: kind, id: id, button: button,
            buttons: phase == .ended || phase == .cancelled ? 0 : max(1, mask),
            flags: modifiers,
            pressure: sample.maximumPossibleForce > 0
              ? sample.force / sample.maximumPossibleForce : nil)
          switch phase {
          case .began: begin(p)
          case .moved: stream.move(p)
          default:
            contacts[key] = nil
            finish(p, taps: touch.tapCount, cancelled: phase == .cancelled)
          }
        }
      }
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
      route(touches, event, .began)
    }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
      route(touches, event, .moved)
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
      route(touches, event, .ended)
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
      route(touches, event, .cancelled)
    }
  }
#endif

#if os(iOS)
  // A scroll viewport containing a single direct-input surface reserves
  // one finger for drawing. Let UIKit handle two-finger pans and momentum.
  struct DrawingScrollPolicy: UIViewRepresentable {
    final class Marker: UIView {
      weak var owner: UIScrollView?
      private var minimum = 1
      private var delay = true
      func restore() {
        guard let owner else { return }
        owner.panGestureRecognizer.minimumNumberOfTouches = minimum
        owner.delaysContentTouches = delay
        self.owner = nil
      }
      func attach() {
        guard window != nil else {
          restore()
          return
        }
        var ancestor = superview
        while let view = ancestor, !(view is UIScrollView) { ancestor = view.superview }
        guard let scroll = ancestor as? UIScrollView, scroll !== owner else { return }
        restore()
        owner = scroll
        minimum = scroll.panGestureRecognizer.minimumNumberOfTouches
        delay = scroll.delaysContentTouches
        scroll.delaysContentTouches = false
        scroll.panGestureRecognizer.minimumNumberOfTouches = max(2, minimum)
      }
      override func didMoveToWindow() {
        super.didMoveToWindow()
        attach()
      }
    }
    func makeUIView(context: Context) -> Marker { Marker() }
    func updateUIView(_ view: Marker, context: Context) { view.attach() }
    static func dismantleUIView(_ view: Marker, coordinator: ()) { view.restore() }
  }
#endif
