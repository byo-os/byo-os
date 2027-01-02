// A window and what the engine wants of it

import AppKit

/// A window of ours, and none that AppKit has made, such as for a file dialog
protocol HostWindow: NSWindow {}

/// Without a title bar, windows of AppKit get no keys otherwise.
final class OrdinaryWindow: NSWindow, HostWindow {
  override var canBecomeKey: Bool { true }
  override var canBecomeMain: Bool { sheetParent == nil }
}

/// Something next to the windows of the app, such as colors. It is above them, and only there while the app is used. The window
/// that it is for stays the main one.
final class PanelWindow: NSPanel, HostWindow {
  override var canBecomeKey: Bool { true }
  override var canBecomeMain: Bool { false }
}

@MainActor final class Pane: NSObject, NSWindowDelegate {
  let id: NodeID
  let window: NSWindow
  let stage: Stage
  private(set) var state: WindowState
  private(set) var isShown = false
  private let item: Item
  private weak var session: Session?
  /// Whether the keyboard is for this window now
  var onKey: (Bool) -> Void = { _ in }
  private var lastState: [Bool] = [false, false, false]
  private var lastCover: [Double] = [0, 0, 0, 0, 0]
  private let bar: WindowBar
  /// The title bar is higher with a toolbar in it.
  private var barWatch: NSKeyValueObservation?

  init(state: WindowState, item: Item, session: Session) {
    id = state.id
    self.state = state
    self.item = item
    self.session = session
    let rect = NSRect(origin: .zero, size: Pane.usable(state.wanted))
    let style: NSWindow.StyleMask = Pane.style(state)
    if state.isPanel {
      let panel = PanelWindow(
        contentRect: rect, styleMask: style, backing: .buffered, defer: false)
      panel.isFloatingPanel = true
      panel.hidesOnDeactivate = true
      window = panel
    } else {
      window = OrdinaryWindow(
        contentRect: rect, styleMask: style, backing: .buffered, defer: false)
    }
    stage = Stage(id: state.id, item: item, session: session)
    bar = WindowBar(id: state.id, stage: stage, window: window, session: session)
    super.init()
    window.isReleasedWhenClosed = false
    window.tabbingMode = .disallowed
    window.collectionBehavior = state.isResizable ? [.fullScreenPrimary] : [.fullScreenAuxiliary]
    window.contentView = stage
    window.makeFirstResponder(stage)
    window.delegate = self
    barWatch = window.observe(\.contentLayoutRect, options: [.new]) { [weak self] (_, _) in
      MainActor.assumeIsolated { self?.tellCover() }
    }
    apply(state, isNew: true)
  }

  private static func usable(_ size: CGSize) -> CGSize {
    CGSize(width: max(size.width, 1), height: max(size.height, 1))
  }

  private static func style(_ state: WindowState) -> NSWindow.StyleMask {
    var style: NSWindow.StyleMask = [.titled, .closable]
    if state.canMinimize { style.insert(.miniaturizable) }
    if state.decorations == "none" { style = [.borderless] }
    if state.decorations == "overlay" { style.insert(.fullSizeContentView) }
    if state.isResizable { style.insert(.resizable) }
    // It has a smaller title bar. What is in that of the app needs one of the usual size.
    if state.isPanel && state.decorations == nil { style.insert(.utilityWindow) }
    return style
  }

  func apply(_ new: WindowState) { apply(new, isNew: false) }

  private func apply(_ new: WindowState, isNew: Bool) {
    let old: WindowState = state
    state = new
    let hasOther: Bool =
      old.decorations != new.decorations || old.isResizable != new.isResizable
      || old.canMinimize != new.canMinimize
    if !isNew && hasOther {
      var style: NSWindow.StyleMask = Pane.style(new)
      // AppKit has this in there, and only it may change it.
      if window.styleMask.contains(.fullScreen) { style.insert(.fullScreen) }
      window.styleMask = style
    }
    showTitle()
    if new.min.count == 2 { window.contentMinSize = CGSize(width: new.min[0], height: new.min[1]) }
    if new.max.count == 2 {
      let far = Double(CGFloat.greatestFiniteMagnitude)
      window.contentMaxSize = CGSize(width: new.max[0] ?? far, height: new.max[1] ?? far)
    }
    if new.isNewSize && !isNew && !window.styleMask.contains(.fullScreen) { resize(new.wanted) }
    tellSize()
  }

  /// Without a toolbar of its own, the app draws what is below the title bar.
  private func showTitle() {
    let isOverlay: Bool = state.decorations == "overlay"
    let title: String = bar.title ?? state.title
    if window.title != title { window.title = title }
    // Otherwise, it would also cover the top of a sidebar, and have a line below it.
    if window.titlebarAppearsTransparent != isOverlay {
      window.titlebarAppearsTransparent = isOverlay
    }
    let isHidden: Bool = isOverlay && bar.title == nil
    let visibility: NSWindow.TitleVisibility = isHidden ? .hidden : .visible
    if window.titleVisibility != visibility { window.titleVisibility = visibility }
  }

  /// After each frame
  func settle() {
    bar.update(isAllowed: state.decorations == "overlay")
    showTitle()
    bar.tell()
    tellCover()
  }

  /// Its top stays where it is.
  private func resize(_ size: CGSize) {
    let content = NSRect(origin: .zero, size: Pane.usable(size))
    var frame: NSRect = window.frameRect(forContentRect: content)
    frame.origin.x = window.frame.minX
    frame.origin.y = window.frame.maxY - frame.height
    window.setFrame(frame, display: true, animate: false)
  }

  var hasContent: Bool { !item.children.isEmpty }

  func show(parent: Pane?, after last: Pane?) {
    isShown = true
    if let parent = parent, state.isModal {
      parent.window.beginSheet(window, completionHandler: nil)
    } else {
      place(over: parent, after: last)
      window.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
    }
    tellSize()
  }

  private func place(over parent: Pane?, after last: Pane?) {
    guard let other = parent ?? last else {
      window.center()
      return
    }
    let around: NSRect = other.window.frame
    if parent != nil {
      let x: CGFloat = around.midX - window.frame.width / 2
      let y: CGFloat = around.midY - window.frame.height / 2
      window.setFrameOrigin(NSPoint(x: x, y: y))
    } else {
      window.setFrameTopLeftPoint(NSPoint(x: around.minX + 24, y: around.maxY - 24))
    }
  }

  func close() {
    barWatch = nil
    window.delegate = nil
    if let parent = window.sheetParent { parent.endSheet(window) }
    window.orderOut(nil)
    window.close()
  }

  func ask(_ what: String) {
    let isFull: Bool = window.styleMask.contains(.fullScreen)
    switch what {
    case "minimize": window.miniaturize(nil)
    case "maximize":
      if !isFull && !window.isZoomed { window.zoom(nil) }
    case "fullscreen":
      if !isFull { window.toggleFullScreen(nil) }
    case "restore":
      if window.isMiniaturized {
        window.deminiaturize(nil)
      } else if isFull {
        window.toggleFullScreen(nil)
      } else if state.isResizable && window.isZoomed {
        window.zoom(nil)
      }
    case "raise":
      if window.isMiniaturized { window.deminiaturize(nil) }
      window.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
    case "move": stage.drag()
    // AppKit resizes at the edges by itself.
    default: break
    }
  }

  // What has happened to it

  func windowShouldClose(_ sender: NSWindow) -> Bool {
    session?.send(Input.close(id))
    return false
  }

  func windowDidResize(_ notification: Notification) {
    tellSize()
    // The content has to have its size when the window does.
    session?.update()
  }

  func windowDidChangeBackingProperties(_ notification: Notification) { tellSize() }

  /// After each event. Nobody tells when a toolbar has moved what is in it.
  func windowDidUpdate(_ notification: Notification) {
    bar.tell()
    session?.tellPlaces()
  }

  func windowDidBecomeKey(_ notification: Notification) {
    session?.send(Input.focus(id, true))
    onKey(true)
  }

  func windowDidResignKey(_ notification: Notification) {
    session?.send(Input.focus(id, false))
    onKey(false)
  }

  func windowDidMiniaturize(_ notification: Notification) { tellState() }
  func windowDidDeminiaturize(_ notification: Notification) { tellState() }
  func windowDidEnterFullScreen(_ notification: Notification) { tellSize() }
  func windowDidExitFullScreen(_ notification: Notification) { tellSize() }

  private func tellSize() {
    let size: CGSize = stage.bounds.size
    session?.send(Input.resize(id, size, scale: window.backingScaleFactor))
    tellState()
    tellCover()
  }

  private func tellState() {
    let isFull: Bool = window.styleMask.contains(.fullScreen)
    // AppKit says that those with a fixed size are always zoomed.
    let isZoomed: Bool = isShown && state.isResizable && !isFull && window.isZoomed
    let now: [Bool] = [isFull, isZoomed, window.isMiniaturized]
    guard now != lastState else { return }
    lastState = now
    var input = Input("state", window: id)
    input.isFullscreen = isFull
    input.isMaximized = isZoomed
    input.isMinimized = window.isMiniaturized
    session?.send(input)
  }

  /// The buttons of the window, if they are on top of the content
  private func tellCover() {
    var (height, width): (Double, Double) = (0, 0)
    var isAtRight = false
    let isFull: Bool = window.styleMask.contains(.fullScreen)
    // The buttons go away there, and a toolbar doesn't.
    if state.decorations == "overlay", isFull, bar.isShown {
      height = Double(window.frame.height - window.contentLayoutRect.height)
    }
    if state.decorations == "overlay", !isFull,
      let first = window.standardWindowButton(.closeButton),
      let last = window.standardWindowButton(.zoomButton)
    {
      height = Double(window.frame.height - window.contentLayoutRect.height)
      // As much space after them as before them
      isAtRight = first.frame.minX > last.frame.minX
      width =
        isAtRight
        ? Double(2 * window.frame.width - last.frame.minX - first.frame.maxX)
        : Double(last.frame.maxX + first.frame.minX)
    }
    let corners: [Double] = isAtRight ? [0, width, 0, 0] : [width, 0, 0, 0]
    guard [height] + corners != lastCover else { return }
    lastCover = [height] + corners
    session?.send(Input.covered(id, area: [height, 0, 0, 0], corners: corners))
  }

  func picture() -> Data? {
    // A toolbar isn't in the content.
    let view: NSView = bar.isShown ? stage.superview ?? stage : stage
    guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return nil }
    view.cacheDisplay(in: view.bounds, to: bitmap)
    return bitmap.representation(using: .png, properties: [:])
  }
}
