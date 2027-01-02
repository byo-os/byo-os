// Toolbars at the top and bottom of the screen, which are bars of UIKit. All others stay where our layout has them.

import SwiftUI
import UIKit

extension Item {
  /// After each frame, for a toolbar. One on a page that isn't there now stays as it was, as that page may be seen going.
  func findBar(in size: CGSize) {
    guard look.widget?.name == "toolbar", !isOnAwayPage else { return }
    let place: CGRect = self.place
    guard place.width > 0, place.height > 0, size.height > 0 else { return }
    let new: BarPlace
    if abs(place.minY) < 1 {
      new = .top
    } else if abs(place.maxY - size.height) < 1 {
      new = .bottom
    } else {
      new = .here
    }
    guard new != bar else { return }
    bar = new
    if new == .here { for child in children { child.giveBack() } }
  }

  /// What the page before the one that this is on is called
  fileprivate var titleBefore: String {
    var next: Item? = parent
    while let item = next {
      if let widget = item.look.widget, widget.name == "navigation-view" {
        return widget.text(item.firstPage == "content" ? "title" : "sidebar-title")
      }
      next = item.parent
    }
    return ""
  }
}

struct EdgeBar: UIViewRepresentable {
  let item: Item
  let widget: Widget
  let isTop: Bool

  func makeUIView(context: Context) -> EdgeBarView { EdgeBarView(item: item, isTop: isTop) }
  func updateUIView(_ view: EdgeBarView, context: Context) { view.update() }

  func sizeThatFits(_ proposal: ProposedViewSize, uiView: EdgeBarView, context: Context)
    -> CGSize?
  {
    proposal.replacingUnspecifiedDimensions()
  }
}

@MainActor final class EdgeBarView: UIView, Keeper, UINavigationBarDelegate, UIToolbarDelegate {
  private let item: Item
  private let top: UINavigationBar?
  private let bottom: UIToolbar?
  private let page = UINavigationItem()
  private var pieces: [NodeID: UIBarButtonItem] = [:]
  /// Which things there are, and in which place
  private var shown: [String] = []
  private var title: UIView?

  init(item: Item, isTop: Bool) {
    self.item = item
    top = isTop ? UINavigationBar() : nil
    bottom = isTop ? nil : UIToolbar()
    super.init(frame: .zero)
    if let top = top {
      top.delegate = self
      top.items = [page]
      addSubview(top)
    }
    if let bottom = bottom {
      bottom.delegate = self
      addSubview(bottom)
    }
    item.keeper = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  /// So the bar goes on to the edge of the screen, below the status bar.
  func position(for bar: any UIBarPositioning) -> UIBarPosition {
    top == nil ? .bottom : .topAttached
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    if let top = top {
      let height: CGFloat = top.sizeThatFits(bounds.size).height
      top.frame = CGRect(x: 0, y: bounds.height - height, width: bounds.width, height: height)
    }
    if let bottom = bottom {
      let height: CGFloat = bottom.sizeThatFits(bounds.size).height
      bottom.frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
    }
    tell()
  }

  /// After each frame, and whenever its own props have changed
  func update() {
    guard let widget = item.look.widget else { return }
    page.title = widget.props["title"]
    setBack(widget.has("back"))
    guard let parts = BarPart.all(in: item) else { return }
    let names: [String] = parts.map { (part: BarPart) -> String in
      switch part {
      case .button(let item): return "button \(item.id)"
      case .group(let item): return "group \(item.id)"
      case .view(let item, let isFlexible): return "view \(item.id) \(isFlexible)"
      case .space: return "space"
      case .flexibleSpace: return "flexible"
      }
    }
    for part in parts { refresh(part) }
    let state: [String] = names + [widget.text("title").isEmpty ? "" : "title"]
    guard state != shown else { return }
    shown = state
    arrange(parts, hasTitle: !widget.text("title").isEmpty)
    setNeedsLayout()
  }

  /// The button of the system needs a page that it leads to.
  private func setBack(_ isOn: Bool) {
    guard let top = top, isOn != ((top.items?.count ?? 0) > 1) else { return }
    guard isOn else {
      top.items = [page]
      return
    }
    let before = UINavigationItem()
    let name: String = item.titleBefore
    if !name.isEmpty { before.backButtonTitle = name }
    top.items = [before, page]
  }

  func navigationBar(_ bar: UINavigationBar, shouldPop item: UINavigationItem) -> Bool {
    Act(item: self.item).goBack()
    // The app says whether there is another page now.
    return false
  }

  private func refresh(_ part: BarPart) {
    guard let piece = pieces[part.item.id] else { return }
    (piece.customView as? BarButton)?.update()
    (piece.customView as? BarGroup)?.update()
    style(piece, part.item)
  }

  private func style(_ piece: UIBarButtonItem, _ item: Item) {
    #if compiler(>=6.2)
      if #available(iOS 26, *) {
        piece.style = item.look.widget?.text("tone") == "accent" ? .prominent : .plain
      }
    #endif
  }

  private func piece(_ part: BarPart) -> UIBarButtonItem {
    if let known = pieces[part.item.id] { return known }
    let view: UIView
    switch part {
    case .space: return UIBarButtonItem.fixedSpace(max(part.item.rect.width, 8))
    case .flexibleSpace: return UIBarButtonItem.flexibleSpace()
    case .button(let item): view = BarButton(item: item)
    case .group(let item): view = BarGroup(item: item)
    case .view(let item, let isFlexible): view = Island(item: item, isFlexible: isFlexible)
    }
    let new = UIBarButtonItem(customView: view)
    #if compiler(>=6.2)
      // It is drawn by us, so there is no glass around it.
      if #available(iOS 26, *), view is Island { new.hidesSharedBackground = true }
    #endif
    style(new, part.item)
    return new
  }

  private func arrange(_ parts: [BarPart], hasTitle: Bool) {
    var kept: [NodeID: UIBarButtonItem] = [:]
    var start: [UIBarButtonItem] = []
    var end: [UIBarButtonItem] = []
    var middle: UIView?
    // What is before the title or the space that is left is at the start. With a title of the page, all is after it.
    var isAfter: Bool = hasTitle
    for part in parts {
      if top != nil {
        if case .flexibleSpace = part {
          isAfter = true
          continue
        }
        if case .view(let view, isFlexible: true) = part, middle == nil, !hasTitle {
          middle = (title as? Island)?.item === view ? title : Island(item: view, isFlexible: true)
          isAfter = true
          continue
        }
      }
      let new: UIBarButtonItem = piece(part)
      if new.customView != nil { kept[part.item.id] = new }
      if isAfter { end.append(new) } else { start.append(new) }
    }
    pieces = kept
    title = middle
    page.titleView = middle
    page.leftItemsSupplementBackButton = true
    page.leftBarButtonItems = start
    // UIKit counts these from the edge.
    page.rightBarButtonItems = end.reversed()
    bottom?.items = start + end
  }

  /// The daemon goes by the width of the row for what there is space for. What the bar has itself is before that.
  private func makeRoom() {
    guard let top = top, let widget = item.look.widget, let row = item.children.first else { return }
    let name: String = widget.text("title")
    guard widget.has("back") || !name.isEmpty else {
      row.put(nil)
      return
    }
    let font: UIFont = UIFont.preferredFont(forTextStyle: .headline)
    var used: CGFloat = (name as NSString).size(withAttributes: [.font: font]).width
    // A long one is cut off.
    used = min(used, top.bounds.width / 3)
    // Its button is as wide as it is high.
    if widget.has("back") { used += top.bounds.height }
    let margins: UIEdgeInsets = top.layoutMargins
    let place: CGRect = item.place
    let start: CGFloat = widget.has("rtl") ? 0 : used
    row.put(
      CGRect(
        x: place.minX + margins.left + start, y: place.minY + top.frame.minY,
        width: max(0, top.bounds.width - margins.left - margins.right - used),
        height: top.bounds.height))
  }

  func tell() {
    guard window != nil else { return }
    makeRoom()
    for piece in pieces.values { (piece.customView as? Keeper)?.tell() }
    (title as? Keeper)?.tell()
  }
}
