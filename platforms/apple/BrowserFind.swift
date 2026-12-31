import SwiftUI
import WebKit

#if os(macOS)
  // AppKit supplies the find bar and WebKit implements the search client.
  // Keep both in the same tab so the bar resizes the page it searches.
  final class BrowserSurface: NSView, NSTextFinderBarContainer {
    let page: BrowserTab
    let finder = NSTextFinder()
    var findBarView: NSView? {
      didSet {
        oldValue?.removeFromSuperview()
        updateBar()
      }
    }
    var isFindBarVisible = false {
      didSet { updateBar() }
    }
    // AppKit supplies a bar before it decides whether to show it. Attaching
    // that view early makes NSTextFinder think it is already on screen.
    private func updateBar() {
      if let bar = findBarView {
        if isFindBarVisible {
          if bar.superview !== self { addSubview(bar) }
        } else {
          bar.removeFromSuperview()
        }
      }
      needsLayout = true
    }
    init(_ page: BrowserTab) {
      self.page = page
      super.init(frame: .zero)
      addSubview(page)
      finder.client = page
      finder.findBarContainer = self
      finder.isIncrementalSearchingEnabled = true
    }
    required init?(coder: NSCoder) { nil }
    func findBarViewDidChangeHeight() { needsLayout = true }
    override func layout() {
      super.layout()
      let height = isFindBarVisible ? findBarView?.frame.height ?? 0 : 0
      if let bar = findBarView, isFindBarVisible {
        bar.frame = NSRect(x: 0, y: bounds.maxY - height, width: bounds.width, height: height)
      }
      page.frame = NSRect(x: 0, y: 0, width: bounds.width, height: max(0, bounds.height - height))
    }
  }

  struct BrowserCanvas: NSViewRepresentable {
    let web: BrowserTab
    func makeNSView(context: Context) -> BrowserSurface { BrowserSurface(web) }
    func updateNSView(_ view: BrowserSurface, context: Context) {}
    static func dismantleNSView(_ view: BrowserSurface, coordinator: Void) {
      view.finder.client = nil
      view.finder.findBarContainer = nil
    }
  }
#else
  typealias BrowserCanvas = WebCanvas
#endif

extension BrowserTab {
  enum FindAction { case show, next, previous, close }
  func findOnPage(_ action: FindAction) {
    #if os(macOS)
      guard let surface = superview as? BrowserSurface else { return }
      switch action {
      case .show:
        window?.makeFirstResponder(self)
        surface.finder.performAction(.showFindInterface)
      case .next: surface.finder.performAction(.nextMatch)
      case .previous: surface.finder.performAction(.previousMatch)
      case .close:
        if surface.isFindBarVisible { surface.finder.performAction(.hideFindInterface) }
      }
    #else
      guard let findInteraction else { return }
      switch action {
      case .show: findInteraction.presentFindNavigator(showingReplace: false)
      case .next: findInteraction.findNext()
      case .previous: findInteraction.findPrevious()
      case .close:
        if findInteraction.isFindNavigatorVisible { findInteraction.dismissFindNavigator() }
      }
    #endif
  }
}
