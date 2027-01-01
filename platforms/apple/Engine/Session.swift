// Has the engine and all elements, and says when there is an update. Windows are up to the platform.

import CoreGraphics
import Foundation

@MainActor protocol Windows: AnyObject {
  /// A window is new or has to be different.
  func apply(_ state: WindowState, _ item: Item)
  func close(_ id: NodeID)
  func ask(_ id: NodeID, _ what: String)
  /// Everything of a frame is there now.
  func finish(_ frame: Frame)
}

@MainActor final class Session {
  private let engine: Engine
  private weak var windows: Windows?
  private let measures = Measures()
  private let clock = Clock()
  private var items: [NodeID: Item] = [:]
  /// Those with something in them that the platform can have in something of its own
  private(set) var containers: [NodeID: Item] = [:]
  /// What the platform has put somewhere. What is hidden is still there when it comes back.
  private var places: [NodeID: Placed] = [:]
  /// How many frames there were. What depends on what the engine says to something has to wait for the next one.
  private(set) var frames = 0
  private var isUpdating = false
  private var isAsked = false
  private var timer: Timer?
  /// What the engine knows of the system
  private var surroundings: Surroundings?
  /// The orchestrator is gone.
  var onEnd: () -> Void = {}

  init(engine: Engine, windows: Windows) {
    self.engine = engine
    self.windows = windows
    engine.onWake = { [weak self] in self?.updateSoon() }
    engine.onMeasure = { [measures] widget in measures.measure(widget) }
    clock.onFrame = { [weak self] in self?.update() }
  }

  func send(_ input: Input) {
    engine.input(input)
    updateSoon()
  }

  func updateSoon() {
    // While something moves, the next frame comes by itself.
    guard !isAsked, !clock.isRunning else { return }
    isAsked = true
    DispatchQueue.main.async {
      MainActor.assumeIsolated {
        self.isAsked = false
        self.update()
      }
    }
  }

  func update() {
    // A window that gets another size during an update says so at once.
    guard !isUpdating else {
      updateSoon()
      return
    }
    isUpdating = true
    let frame = engine.update()
    if let frame = frame { apply(frame) }
    isUpdating = false
    if engine.isOver {
      clock.stop()
      onEnd()
      return
    }
    if frame?.isMoving == true { clock.start() } else { clock.stop() }
    timer?.invalidate()
    timer = nil
    guard let next = engine.next else { return }
    let new = Timer(timeInterval: next, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.updateSoon() }
    }
    RunLoop.main.add(new, forMode: .common)
    timer = new
  }

  /// The one with this number, which may only be told about later in the same frame
  func item(_ id: NodeID) -> Item {
    if let known = items[id] { return known }
    let new = Item(id: id, session: self)
    items[id] = new
    return new
  }

  func find(_ id: NodeID) -> Item? { items[id] }

  /// Say where something is, or that our layout decides about it, unless that is known.
  func place(_ id: NodeID, _ placed: Placed?) {
    let old: Placed? = places[id]
    if let old = old, let new = placed, old.isSame(new) { return }
    if old == nil && placed == nil { return }
    places[id] = placed
    send(Input.place(id, placed))
  }

  func isPlaced(_ id: NodeID) -> Bool { places[id] != nil }

  /// Something may be somewhere else now.
  func tellPlaces() {
    for item in containers.values { item.keeper?.tell() }
  }

  /// The widget that has the focus of the engine
  var focused: Item? { items.values.first { $0.look.widget?.hasFocus == true } }

  /// The system has other colors or sizes, so widgets can want to be larger or smaller.
  func restyle() {
    measures.forget()
    send(Input.restyle())
  }

  /// Before the first update, and whenever it may have changed
  func tell(_ around: Surroundings) {
    if around == surroundings { return }
    surroundings = around
    send(Input.surroundings(around))
  }

  /// How large a widget wants to be, if it has been measured
  func natural(_ widget: Widget) -> CGSize? { measures.natural(widget) }

  /// Without a symbol for an icon, the daemon puts one of ours there. It is only asked once for each.
  private func tellMissing(_ widget: Widget, of item: Item) {
    let icon: String? = widget.missingIcon
    guard icon != item.missingIcon else { return }
    item.missingIcon = icon
    guard let icon = icon else { return }
    let size: String = String(Double(widget.iconSize))
    send(Input.widget(item.id, "no-icon", [["icon", icon], ["size", size]]))
  }

  private func apply(_ frame: Frame) {
    frames += 1
    for new in frame.fonts {
      if let data = engine.fontData(new.id) { Assets.shared.add(new.id, data, new.thing) }
    }
    for new in frame.images { Assets.shared.pictures[new.id] = engine.takePicture(new.id) }
    for state in frame.windows { windows?.apply(state, item(state.id)) }
    for element in frame.changed {
      let changed: Item = item(element.id)
      changed.take(element)
      let isContainer: Bool = element.look.widget?.isContainer ?? false
      containers[element.id] = isContainer ? changed : nil
      if let widget = element.look.widget { tellMissing(widget, of: changed) }
    }
    for id in frame.removed {
      items[id] = nil
      containers[id] = nil
    }
    for id in frame.closed {
      windows?.close(id)
      items[id] = nil
    }
    for asked in frame.asked { windows?.ask(asked.window, asked.what) }
    for id in frame.unused { Assets.shared.pictures[id] = nil }
    for item in containers.values { item.settlePages() }
    windows?.finish(frame)
    tellPlaces()
  }
}
