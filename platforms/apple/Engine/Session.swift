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

  private func apply(_ frame: Frame) {
    for new in frame.fonts {
      if let data = engine.fontData(new.id) { Assets.shared.add(new.id, data, new.thing) }
    }
    for new in frame.images { Assets.shared.pictures[new.id] = engine.takePicture(new.id) }
    for state in frame.windows { windows?.apply(state, item(state.id)) }
    for element in frame.changed { item(element.id).take(element) }
    for id in frame.removed { items[id] = nil }
    for id in frame.closed {
      windows?.close(id)
      items[id] = nil
    }
    for asked in frame.asked { windows?.ask(asked.window, asked.what) }
    for id in frame.unused { Assets.shared.pictures[id] = nil }
    windows?.finish(frame)
  }
}
