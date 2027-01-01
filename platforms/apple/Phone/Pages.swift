// A `navigation-view`: pages that come from the side and can be swiped back, or two columns next to each other

import SwiftUI
import UIKit

struct SplitWidget: View {
  let item: Item
  let widget: Widget

  var body: some View {
    let shown: String = item.shownPage
    let (side, content): (Item?, Item?) = (item.page("sidebar"), item.page("content"))
    if shown == "both" {
      Columns(item: item, widget: widget, side: side, content: content).ignoresSafeArea()
    } else {
      let isReversed: Bool = item.firstPage == "content"
      Stack(
        item: item, widget: widget, first: isReversed ? content : side,
        second: isReversed ? side : content, isSecond: shown != item.firstPage
      )
      .ignoresSafeArea()
    }
  }
}

/// One with elements of ours in it
@MainActor final class PageController: UIViewController {
  private let host = UIHostingController(rootView: IslandView(item: nil))
  private let color: UIColor
  var onLayout: () -> Void = {}
  /// One that is closed or goes away is gone at once, but one sees it until it is out of sight.
  var page: Item? {
    didSet {
      if page !== oldValue { host.rootView = IslandView(item: page) }
    }
  }

  init(color: UIColor) {
    self.color = color
    super.init(nibName: nil, bundle: nil)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override func loadView() { view = TouchView(frame: .zero) }

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = color
    host.sizingOptions = []
    host.safeAreaRegions = []
    addChild(host)
    host.view.backgroundColor = .clear
    host.view.frame = view.bounds
    host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    view.addSubview(host.view)
    host.didMove(toParent: self)
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    onLayout()
  }
}

private struct Stack: UIViewControllerRepresentable {
  let item: Item
  let widget: Widget
  let first: Item?
  let second: Item?
  let isSecond: Bool

  func makeUIViewController(context: Context) -> StackController { StackController(item: item) }

  func updateUIViewController(_ controller: StackController, context: Context) {
    controller.show(widget, first: first, second: second, isSecond: isSecond)
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, uiViewController: StackController, context: Context
  ) -> CGSize? {
    proposal.replacingUnspecifiedDimensions()
  }
}

/// The bars are in the pages, so each comes and goes with its own.
@MainActor final class StackController: UINavigationController, UINavigationControllerDelegate,
  UIGestureRecognizerDelegate
{
  private let item: Item
  private let first = PageController(color: .systemBackground)
  private let second = PageController(color: .systemBackground)
  private var isSecond = false
  private var canGoBack = false

  init(item: Item) {
    self.item = item
    super.init(nibName: nil, bundle: nil)
    setNavigationBarHidden(true, animated: false)
    delegate = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override func viewDidLoad() {
    super.viewDidLoad()
    // Without its bar, UIKit would leave swiping out.
    interactivePopGestureRecognizer?.delegate = self
  }

  func show(_ widget: Widget, first: Item?, second: Item?, isSecond: Bool) {
    if let first = first { self.first.page = first }
    if let second = second { self.second.page = second }
    self.isSecond = isSecond
    canGoBack = widget.has("can-go-back")
    settle()
  }

  /// Only one page can move at a time. What has changed since comes after that.
  private func settle() {
    guard transitionCoordinator == nil else { return }
    let wanted: [UIViewController] = isSecond ? [first, second] : [first]
    guard viewControllers != wanted else { return }
    setViewControllers(wanted, animated: !viewControllers.isEmpty && viewIfLoaded?.window != nil)
  }

  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    canGoBack && viewControllers.count > 1 && transitionCoordinator == nil
  }

  func navigationController(
    _ controller: UINavigationController, didShow page: UIViewController, animated: Bool
  ) {
    // All on the page was somewhere else while it moved.
    item.session?.tellPlaces()
    if page === first && isSecond {
      // Someone has swiped. If the app doesn't want that, the page comes back.
      isSecond = false
      Act(item: item).goBack(to: item.firstPage)
    } else {
      // UIKit still thinks that it moves until this returns.
      DispatchQueue.main.async { [weak self] in
        MainActor.assumeIsolated { self?.settle() }
      }
    }
  }
}

private struct Columns: UIViewControllerRepresentable {
  let item: Item
  let widget: Widget
  let side: Item?
  let content: Item?

  func makeUIViewController(context: Context) -> ColumnsController {
    ColumnsController(item: item)
  }

  func updateUIViewController(_ controller: ColumnsController, context: Context) {
    controller.show(widget, side: side, content: content)
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, uiViewController: ColumnsController, context: Context
  ) -> CGSize? {
    proposal.replacingUnspecifiedDimensions()
  }
}

@MainActor final class ColumnsController: UISplitViewController, Keeper {
  private let item: Item
  private let side = PageController(color: ColumnsController.back)
  private let content = PageController(color: .systemBackground)
  private var isClosed = false

  init(item: Item) {
    self.item = item
    super.init(style: .doubleColumn)
    // Our code decides when there is only space for one, also on a phone on its side.
    traitOverrides.horizontalSizeClass = .regular
    preferredSplitBehavior = .tile
    presentsWithGesture = false
    displayModeButtonVisibility = .never
    setViewController(ColumnsController.bare(side), for: .primary)
    setViewController(ColumnsController.bare(content), for: .secondary)
    side.onLayout = { [weak self] in self?.tell() }
    content.onLayout = { [weak self] in self?.tell() }
    item.keeper = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  /// The system has the sidebar on glass, or else in this color.
  private static var back: UIColor {
    #if compiler(>=6.2)
      if #available(iOS 26, *) { return .clear }
    #endif
    return .secondarySystemBackground
  }

  /// UIKit would put each into a controller that has a bar. Ours are in the pages.
  private static func bare(_ page: PageController) -> UINavigationController {
    let around = UINavigationController(rootViewController: page)
    around.setNavigationBarHidden(true, animated: false)
    return around
  }

  func show(_ widget: Widget, side: Item?, content: Item?) {
    if let side = side { self.side.page = side }
    if let content = content { self.content.page = content }
    primaryEdge = widget.text("side") == "right" ? .trailing : .leading
    let width = CGFloat(widget.number("sidebar-width") ?? 240)
    let canResize: Bool = widget.has("resizable")
    let least: CGFloat = widget.number("min-sidebar-width").map { CGFloat($0) } ?? width
    let most: CGFloat = widget.number("max-sidebar-width").map { CGFloat($0) } ?? width
    minimumPrimaryColumnWidth = canResize ? min(least, width) : width
    maximumPrimaryColumnWidth = canResize ? max(most, width) : width
    if preferredPrimaryColumnWidth != width { preferredPrimaryColumnWidth = width }
    isClosed = widget.has("collapsed")
    let mode: UISplitViewController.DisplayMode = isClosed ? .secondaryOnly : .oneBesideSecondary
    guard preferredDisplayMode != mode else { return }
    if viewIfLoaded?.window == nil {
      preferredDisplayMode = mode
    } else {
      UIView.animate(withDuration: 0.3) {
        self.preferredDisplayMode = mode
        self.view.layoutIfNeeded()
      }
    }
  }

  func tell() {
    guard item.shownPage == "both" else { return }
    for pane in [side, content] {
      guard let page = pane.page, let view = pane.viewIfLoaded, view.window != nil,
        let stage = view.stageAround, view.bounds.width > 0
      else { continue }
      if pane === side && isClosed { continue }
      page.put(view.convert(view.bounds, to: stage))
    }
  }
}
