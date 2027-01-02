// A `navigation-view`: two panes of AppKit, or only one page if there is no space for more

import AppKit
import SwiftUI

struct SplitWidget: View {
  let item: Item
  let widget: Widget
  @Environment(\.accessibilityReduceMotion) private var isStill

  var body: some View {
    let shown: String = item.shownPage
    if shown == "both" {
      SplitPanes(
        item: item, widget: widget, kind: kind, chosen: item.chosen, side: item.page("sidebar"),
        reach: item.reach, content: item.page("content")
      )
      .padding(.top, -item.reach)
      // AppKit can't change what kind of pane one is.
      .id(kind)
    } else {
      ZStack {
        if let page = item.page(shown) {
          IslandView(item: page)
            .id(page.id)
            .transition(isStill ? .opacity : .move(edge: edge(shown)))
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .clipped()
      .animation(.snappy, value: shown)
    }
  }

  private var kind: SplitController.Kind {
    if item.hasPanesInSidebar { return .list }
    return widget.text("side") == "right" ? .inspector : .sidebar
  }

  /// The engine has the first page at the left in all languages.
  private func edge(_ shown: String) -> Edge { shown == item.firstPage ? .leading : .trailing }
}

private struct SplitPanes: NSViewControllerRepresentable {
  let item: Item
  let widget: Widget
  let kind: SplitController.Kind
  let chosen: String?
  let side: Item?
  let reach: CGFloat
  let content: Item?

  func makeNSViewController(context: Context) -> SplitController {
    SplitController(item: item, kind: kind, isRight: widget.text("side") == "right")
  }

  func updateNSViewController(_ controller: SplitController, context: Context) {
    controller.show(widget, chosen: chosen, side: side, content: content)
    controller.reach = reach
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, nsViewController: SplitController, context: Context
  ) -> CGSize? {
    proposal.replacingUnspecifiedDimensions()
  }
}

/// Says when someone begins to drag the line, and when they have let go.
@MainActor final class SplitView: NSSplitView {
  var onDrag: (Bool) -> Void = { _ in }

  override func mouseDown(with event: NSEvent) {
    onDrag(true)
    // This usually returns once the button is up.
    super.mouseDown(with: event)
    if NSEvent.pressedMouseButtons & 1 == 0 { onDrag(false) }
  }

  override func mouseUp(with event: NSEvent) {
    super.mouseUp(with: event)
    onDrag(false)
  }
}

@MainActor final class PageController: NSViewController {
  private let host = NSHostingView(rootView: IslandView(item: nil))
  var onLayout: () -> Void = {}
  /// How much of it is below a toolbar, where our layout has nothing
  var reach: CGFloat = 0 {
    didSet {
      if reach != oldValue { placeHost() }
    }
  }
  /// A closed sidebar is gone at once, but one sees it until it is out of sight.
  var page: Item? {
    didSet {
      if page !== oldValue { host.rootView = IslandView(item: page) }
    }
  }

  /// The view around it takes the pointers that SwiftUI has nothing for. Otherwise, AppKit would think that they are for the
  /// line between the panes.
  override func loadView() {
    host.sizingOptions = []
    host.safeAreaRegions = []
    let around = NSView()
    host.autoresizingMask = [.width, .height]
    around.addSubview(host)
    view = around
    placeHost()
  }

  private func placeHost() {
    guard isViewLoaded else { return }
    // The view around it has its 0 at the bottom.
    var frame: NSRect = view.bounds
    frame.size.height = max(frame.height - reach, 0)
    if host.frame != frame { host.frame = frame }
  }

  /// Where the page is in the window
  var place: CGRect? { isViewLoaded ? view.stageAround?.place(of: host) : nil }

  /// It can have had no size at first, and then none of it was left for the toolbar.
  override func viewDidLayout() {
    super.viewDidLayout()
    placeHost()
    onLayout()
  }
}

@MainActor final class SplitController: NSSplitViewController, Keeper {
  /// What the sidebar is for AppKit
  enum Kind { case sidebar, list, inspector }

  private let item: Item
  let isRight: Bool
  private let side = PageController()
  private let content = PageController()
  private let sideItem: NSSplitViewItem
  private var watch: NSKeyValueObservation?
  private var widget = Widget(name: "navigation-view", props: [:])
  private var isClosed = false
  /// How wide the sidebar should be, and whether it isn't yet
  private var width: CGFloat = 0
  private var isNewWidth = false
  private var isDragged = false
  var reach: CGFloat = 0 {
    didSet {
      guard reach != oldValue else { return }
      for pane in [side, content] { pane.reach = reach }
      tell()
    }
  }

  init(item: Item, kind: Kind, isRight: Bool) {
    self.item = item
    self.isRight = isRight
    switch kind {
    case .sidebar: sideItem = NSSplitViewItem(sidebarWithViewController: side)
    case .list: sideItem = NSSplitViewItem(contentListWithViewController: side)
    case .inspector: sideItem = NSSplitViewItem(inspectorWithViewController: side)
    }
    super.init(nibName: nil, bundle: nil)
    let split = SplitView()
    split.isVertical = true
    split.dividerStyle = .thin
    split.onDrag = { [weak self] (isDragged: Bool) in self?.drag(isDragged) }
    splitView = split
    // Our code decides when there is only space for one.
    sideItem.canCollapseFromWindowResize = false
    let other = NSSplitViewItem(viewController: content)
    for pane in isRight ? [other, sideItem] : [sideItem, other] { addSplitViewItem(pane) }
    side.onLayout = { [weak self] in self?.tell() }
    content.onLayout = { [weak self] in self?.tell() }
    watch = sideItem.observe(\.isCollapsed, options: [.new]) { [weak self] (_, _) in
      MainActor.assumeIsolated { self?.collapseChanged() }
    }
    item.keeper = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  func show(_ widget: Widget, chosen: String?, side: Item?, content: Item?) {
    self.widget = widget
    if let side = side { self.side.page = side }
    if let content = content { self.content.page = content }
    isClosed = chosen == "true" || (widget.has("collapsed") && chosen != "false")
    sideItem.canCollapse = widget.has("collapsible") || isClosed
    if sideItem.isCollapsed != isClosed {
      if view.window == nil {
        sideItem.isCollapsed = isClosed
      } else {
        sideItem.animator().isCollapsed = isClosed
      }
    }
    guard !isDragged else { return }
    let wanted: Double = chosen.flatMap { Double($0) } ?? widget.number("sidebar-width") ?? 240
    let new = CGFloat(wanted)
    if new != width {
      width = new
      isNewWidth = true
    }
    let canResize: Bool = widget.has("resizable")
    let least: Double = canResize ? widget.number("min-sidebar-width") ?? wanted : wanted
    let most: Double = canResize ? widget.number("max-sidebar-width") ?? wanted : wanted
    sideItem.maximumThickness = NSSplitViewItem.unspecifiedDimension
    sideItem.minimumThickness = CGFloat(min(least, wanted))
    sideItem.maximumThickness = CGFloat(max(most, wanted))
    applyWidth()
  }

  /// That is only possible once it has a size itself.
  private func applyWidth() {
    let all: CGFloat = splitView.bounds.width
    guard isNewWidth, !isClosed, !sideItem.isCollapsed, all > width else { return }
    isNewWidth = false
    // The first one of them is at the right if lines begin there.
    let other: CGFloat = all - width - splitView.dividerThickness
    splitView.setPosition(isRight != isTurned ? other : width, ofDividerAt: 0)
  }

  override func viewDidLayout() {
    super.viewDidLayout()
    applyWidth()
    tell()
  }

  private func drag(_ isDragged: Bool) {
    guard self.isDragged != isDragged else { return }
    self.isDragged = isDragged
    let now: CGFloat = side.view.frame.width.rounded()
    guard !isDragged, !sideItem.isCollapsed, now > 0, abs(now - width) >= 1 else { return }
    width = now
    Act(item: item).change("sidebar-width", String(Double(now)))
  }

  /// Someone has closed it with its edge, or opened it. If that was us, it is what we want already.
  private func collapseChanged() {
    let isNow: Bool = sideItem.isCollapsed
    guard isNow != isClosed else { return }
    isClosed = isNow
    Act(item: item).change("collapsed", isNow ? "true" : "false")
  }

  private var isTurned: Bool { NSApp.userInterfaceLayoutDirection == .rightToLeft }

  /// Where the line between both is in the window, if there is one
  var edge: CGFloat? {
    guard !isClosed, !sideItem.isCollapsed, item.shownPage == "both" else { return nil }
    let first: NSView = isRight ? content.view : side.view
    // It can be in a sidebar that is closed.
    guard !first.isHiddenOrHasHiddenAncestor else { return nil }
    guard let place = first.stageAround?.place(of: first), place.width > 0 else { return nil }
    return isTurned ? place.minX : place.maxX
  }

  func tell() {
    for pane in [side, content] {
      guard let page = pane.page, let place = pane.place, place.width > 0,
        item.shownPage == "both"
      else { continue }
      if pane === side && sideItem.isCollapsed { continue }
      page.put(place)
    }
  }
}
