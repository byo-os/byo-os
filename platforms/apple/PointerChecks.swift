#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  @MainActor extension Library {
    func checkPointer() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      #if os(macOS)
        let activity = ProcessInfo.processInfo.beginActivity(
          options: .userInitiated, reason: "Testing pointer delivery")
        defer { ProcessInfo.processInfo.endActivity(activity) }
      #endif
      open("minefield")
      let game = current
      #if os(macOS)
        typealias ViewType = NSView
        var root: NSView? { game.desktopWindow?.contentView }
      #else
        typealias ViewType = UIView
        var root: UIView? { sceneWindow }
      #endif
      func surface(_ key: String, _ view: ViewType?) -> PointerView? {
        guard let view, !view.isHidden else { return nil }
        if let p = view as? PointerView, p.stream.host === game, p.stream.key == key,
          p.window != nil, !p.bounds.isEmpty
        {
          return p
        }
        for subview in view.subviews {
          if let p = surface(key, subview) { return p }
        }
        return nil
      }
      func sprite(_ id: String) -> String { game.nodes[id]?["background-image"] ?? "" }
      func at(_ id: String) -> CGPoint {
        guard let node = game.nodes[id] else { return .zero }
        return CGPoint(
          x: node.number("left") + node.number("width") / 2,
          y: node.number("top") + node.number("height") / 2)
      }
      guard
        await wait({
          surface("field", root) != nil && surface("face", root) != nil && !sprite("c-40").isEmpty
        })
      else { return "pointer surface " + game.issue + " " + sprite("c-40") }
      // The controller first paints at 1x and replaces the entire sprite
      // cache after the stage resize settles. A cache change is not a press.
      func ready(_ id: String) -> Bool {
        guard let node = game.nodes[id], let image = game.images.get(node) else { return false }
        #if os(macOS)
          let scale = root?.window?.backingScaleFactor ?? 1
        #else
          let scale = root?.traitCollection.displayScale ?? 1
        #endif
        return abs(CGFloat(image.width) - (node.number("width") * scale).rounded()) <= 1
      }
      // A resize can match the backing scale before the controller rebuilds
      // its sprites (200 ms after resizing). Require a stable geometry and
      // sprite generation for at least that interval before taking a baseline.
      var previousBoard: ObjectIdentifier?
      var previousFace: ObjectIdentifier?
      var previousSize = CGSize.zero
      var previousPoint = CGPoint.zero
      var previousSprites: [String] = []
      var stableSince = ContinuousClock.now
      guard
        await wait({
          guard let field = surface("field", root), let face = surface("face", root),
            let spec = game.nodes["field"], ready("face"), ready("c-40"),
            sprite("c-39") == sprite("c-40"), field.bounds.contains(at("c-40")),
            abs(field.bounds.width - spec.number("width")) < 1,
            abs(field.bounds.height - spec.number("height")) < 1
          else {
            previousBoard = nil
            return false
          }
          let sprites = [sprite("face"), sprite("c-40"), sprite("mines-2")]
          if previousBoard != ObjectIdentifier(field) || previousFace != ObjectIdentifier(face)
            || previousSize != field.bounds.size || previousPoint != at("c-40")
            || sprites != previousSprites
          {
            previousBoard = ObjectIdentifier(field)
            previousFace = ObjectIdentifier(face)
            previousSize = field.bounds.size
            previousPoint = at("c-40")
            previousSprites = sprites
            stableSince = .now
          }
          return stableSince.duration(to: .now) >= .milliseconds(250)
        })
      else {
        return "pointer backing scale "
          + ["face", "c-40"].compactMap { id in
            guard let node = game.nodes[id] else { return nil }
            return "\(node.number("width"))pt=\(game.images.get(node)?.width ?? 0)px"
          }.joined(separator: " ")
      }
      guard let board = surface("field", root), let face = surface("face", root) else {
        return "board"
      }
      let closed = sprite("c-40")
      let counter = sprite("mines-2")
      let smile = sprite("face")
      func press(_ view: PointerView, _ point: CGPoint, down: Bool, right: Bool = false) {
        #if os(macOS)
          let type: NSEvent.EventType =
            down
            ? (right ? .rightMouseDown : .leftMouseDown) : (right ? .rightMouseUp : .leftMouseUp)
          guard let window = view.window,
            let e = NSEvent.mouseEvent(
              with: type, location: view.convert(point, to: nil), modifierFlags: [],
              timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
              context: nil, eventNumber: 0, clickCount: 1, pressure: down ? 1 : 0)
          else { return }
          if right {
            if down { view.rightMouseDown(with: e) } else { view.rightMouseUp(with: e) }
          } else {
            if down { view.mouseDown(with: e) } else { view.mouseUp(with: e) }
          }
        #else
          let p = PointerSample(
            point: point, client: view.convert(point, to: view.window), kind: "touch", id: 3,
            buttons: down ? 1 : 0)
          if down { view.begin(p) } else { view.finish(p, taps: 1, cancelled: false) }
        #endif
      }
      let middle = at("c-40")
      guard board.bounds.contains(middle), middle != .zero else {
        return "board layout \(middle) \(board.bounds)"
      }
      press(board, middle, down: true)
      guard
        await wait({
          sprite("face") != smile && sprite("c-40") != closed && sprite("c-39") == closed
        })
      else {
        return
          "pointer press held=\(board.stream.held.count) live=\(surface("field",root) === board) face=\(smile)/\(sprite("face")) cell=\(closed)/\(sprite("c-40")) neighbor=\(sprite("c-39")) center=\(middle)/\(at("c-40"))"
      }
      let pressedFace = sprite("face")
      let pressedCell = sprite("c-40")
      let buttons = board.stream.held.count
      board.stream.cancel()
      guard await wait({ sprite("face") == smile && sprite("c-40") == closed }) else {
        return
          "pointer cancellation held=\(buttons) live=\(surface("field",root) === board) face=\(smile)/\(pressedFace)/\(sprite("face")) cell=\(closed)/\(pressedCell)/\(sprite("c-40")) neighbor=\(sprite("c-39")) center=\(middle)/\(at("c-40"))"
      }
      let first = at("c-0")
      press(board, first, down: true, right: true)
      #if os(iOS)
        try? await Task.sleep(for: .milliseconds(650))
      #endif
      press(board, first, down: false, right: true)
      guard await wait({ sprite("c-0") != closed && sprite("mines-2") != counter }) else {
        return "flag or counter"
      }
      let flag = sprite("c-0")
      press(board, middle, down: true)
      press(board, middle, down: false)
      guard
        await wait({ sprite("c-40") != closed && sprite("face") == smile && sprite("c-0") == flag })
      else { return "reveal or flag retention" }
      if let window = board.window {
        try? await Task.sleep(for: .milliseconds(450))
        #if os(macOS)
          if let path = environment["BYO_POINTER_CAPTURE"], let view = window.contentView,
            let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
          {
            view.cacheDisplay(in: view.bounds, to: bitmap)
            try? bitmap.representation(using: .png, properties: [:])?.write(
              to: URL(fileURLWithPath: path))
          }
        #else
          let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
          }
          try? image.pngData()?.write(
            to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-pointer.png"))
        #endif
      }
      let point = CGPoint(x: face.bounds.midX, y: face.bounds.midY)
      press(face, point, down: true)
      press(face, point, down: false)
      guard
        await wait({
          sprite("c-0") == closed && sprite("c-40") == closed && sprite("mines-2") == counter
        })
      else { return "restart" }
      return nil
    }
  }
#endif
