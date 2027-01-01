// The tabs at the bottom

import SwiftUI
import UIKit

struct TabBarWidget: UIViewRepresentable {
  let item: Item
  let widget: Widget

  func makeUIView(context: Context) -> TabBarView { TabBarView(item: item) }
  func updateUIView(_ view: TabBarView, context: Context) { view.show(widget, item.chosen) }

  func sizeThatFits(_ proposal: ProposedViewSize, uiView: TabBarView, context: Context) -> CGSize? {
    proposal.replacingUnspecifiedDimensions()
  }
}

@MainActor final class TabBarView: UIView, Keeper, UITabBarDelegate {
  private let item: Item
  private let bar = UITabBar()
  private var choices: [Choice] = []
  private var value: String = ""
  private var shown: [String] = []

  init(item: Item) {
    self.item = item
    super.init(frame: .zero)
    bar.delegate = self
    addSubview(bar)
    item.keeper = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  func show(_ widget: Widget, _ chosen: String?) {
    choices = widget.choices(withSeparators: false)
    value = chosen ?? widget.text("value")
    let state: [String] = [widget.text("options"), widget.text("icons")]
    if state != shown {
      shown = state
      bar.items = choices.enumerated().map { (index: Int, choice: Choice) -> UITabBarItem in
        let image: UIImage? = choice.symbol.flatMap { UIImage(systemName: $0) }
        return UITabBarItem(title: choice.label, image: image, tag: index)
      }
    }
    let badges: [String] = widget.text("badges").components(separatedBy: "\n")
    for (index, tab) in (bar.items ?? []).enumerated() {
      let badge: String = badges.indices.contains(index) ? badges[index] : ""
      tab.badgeValue = badge.isEmpty ? nil : badge
    }
    select()
    tell()
  }

  private func select() {
    let index: Int? = choices.firstIndex { $0.value == value }
    bar.selectedItem = index.flatMap { bar.items?[$0] }
  }

  func tabBar(_ tabBar: UITabBar, didSelect tab: UITabBarItem) {
    guard choices.indices.contains(tab.tag) else { return }
    let new: String = choices[tab.tag].value
    // Pressing the one that is chosen means something as well, such as going back to its first page.
    Act(item: item).change("value", new)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    bar.frame = bounds
    tell()
  }

  /// UIKit knows how high it is, with the space for the bar below it. It is above the pages, which end below it.
  func tell() {
    guard window != nil, let around = item.parent?.place, around.width > 0 else { return }
    let height: CGFloat = bar.sizeThatFits(around.size).height
    item.put(
      CGRect(x: around.minX, y: around.maxY - height, width: around.width, height: height))
  }
}
