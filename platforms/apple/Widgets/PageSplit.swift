// The two pages of a `navigation-view`

import CoreGraphics

extension Item {
  func page(_ slot: String) -> Item? { children.first { $0.slot == slot } }

  /// The page that there is to see, or `both`
  var shownPage: String {
    guard let widget = look.widget else { return "" }
    let shows: String = widget.text("shows")
    // Someone has gone back, and the app hasn't said anything yet.
    if shows != "both", let chosen = chosen, ["sidebar", "content"].contains(chosen) { return chosen }
    return shows
  }

  /// Whether it is only the background of all of a sidebar that is next to a page. The system has a material for that.
  var isBackOfSidebar: Bool {
    var next: Item = self
    while let above = next.parent, above.look.widget == nil || above.look.widget?.name == "navigation-view" {
      if next.slot == "sidebar" { return above.look.widget != nil && above.shownPage == "both" }
      let (own, all): (CGSize, CGSize) = (next.rect.size, above.rect.size)
      guard abs(own.width - all.width) < 1, abs(own.height - all.height) < 1 else { return false }
      next = above
    }
    return false
  }

  /// Whether its sidebar has two panes itself, such as folders and what is in one. Then only the first of them is a sidebar for
  /// the system, and the other one a list.
  var hasPanesInSidebar: Bool {
    func isIn(_ item: Item) -> Bool {
      guard let widget = item.look.widget else { return item.children.contains(where: isIn) }
      return widget.name == "navigation-view" && item.shownPage == "both"
    }
    return page("sidebar").map(isIn) ?? false
  }

  /// The one that the other one is above
  var firstPage: String { look.widget?.text("first") == "content" ? "content" : "sidebar" }

  /// While there is only space for one, it fills all of it, as our layout says. The other one has to be out of the way.
  func settlePages() {
    guard look.widget?.name == "navigation-view" else { return }
    let shown: String = shownPage
    guard shown != "both" else { return }
    for name in ["sidebar", "content"] {
      guard let page = page(name) else { continue }
      if name == shown { page.put(nil) } else { page.putAway(rect.size) }
    }
  }
}
