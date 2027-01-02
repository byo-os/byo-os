// A list in a sidebar as UIKit has it. It only draws and scrolls: the engine gets all fingers as well, so choosing, holding and
// swiping are the same as in our own lists.

import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

struct SourceList: UIViewRepresentable {
  let item: Item
  let widget: Widget
  let rows: [SourceRow]

  func makeCoordinator() -> SourceCollection {
    SourceCollection(item: item, isAlone: widget.has("alone"))
  }

  func makeUIView(context: Context) -> UICollectionView { context.coordinator.view }

  func updateUIView(_ view: UICollectionView, context: Context) {
    context.coordinator.show(widget, rows)
  }

  func sizeThatFits(_ proposal: ProposedViewSize, uiView: UICollectionView, context: Context)
    -> CGSize?
  {
    proposal.replacingUnspecifiedDimensions()
  }
}

/// Gives all fingers to the engine, and never does anything with them itself.
@MainActor final class Follower: UIGestureRecognizer {
  private var fingers: Set<UITouch> = []

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    fingers.formUnion(touches)
    view?.stageAround?.touchesBegan(touches, with: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
    view?.stageAround?.touchesMoved(touches.intersection(fingers), with: event)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
    view?.stageAround?.touchesEnded(touches.intersection(fingers), with: event)
    letGo(touches)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
    view?.stageAround?.touchesCancelled(touches.intersection(fingers), with: event)
    letGo(touches)
  }

  private func letGo(_ touches: Set<UITouch>) {
    fingers.subtract(touches)
    if fingers.isEmpty { state = .failed }
  }

  /// The list scrolls, so they aren't for what is in it any more.
  func stop() {
    if !fingers.isEmpty { view?.stageAround?.touchesCancelled(fingers, with: nil) }
    fingers = []
  }
}

@MainActor final class SourceListCell: UICollectionViewListCell {
  /// A screen reader has chosen it.
  var onChoose: () -> Void = {}

  override func accessibilityActivate() -> Bool {
    onChoose()
    return true
  }
}

/// What the app has instead of the label. It is where the label would be, and has all the space that is left.
private struct FieldContent: UIContentConfiguration {
  let field: Item
  let margins: NSDirectionalEdgeInsets

  func makeContentView() -> any UIView & UIContentView { FieldContentView(self) }
  func updated(for state: any UIConfigurationState) -> FieldContent { self }
}

@MainActor private final class FieldContentView: UIView, UIContentView {
  private var island: Island?
  var configuration: any UIContentConfiguration {
    didSet { show() }
  }

  init(_ content: FieldContent) {
    configuration = content
    super.init(frame: .zero)
    show()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  private func show() {
    guard let content = configuration as? FieldContent else { return }
    directionalLayoutMargins = content.margins
    if island?.item === content.field { return }
    island?.removeFromSuperview()
    let island = Island(item: content.field, isFlexible: true)
    self.island = island
    island.translatesAutoresizingMaskIntoConstraints = false
    addSubview(island)
    let around: UILayoutGuide = layoutMarginsGuide
    NSLayoutConstraint.activate([
      island.leadingAnchor.constraint(equalTo: around.leadingAnchor),
      island.trailingAnchor.constraint(equalTo: around.trailingAnchor),
      island.topAnchor.constraint(equalTo: around.topAnchor),
      island.bottomAnchor.constraint(equalTo: around.bottomAnchor),
    ])
  }
}

@MainActor final class SourceCollection: NSObject, Keeper, UICollectionViewDelegate,
  UIGestureRecognizerDelegate
{
  private let item: Item
  private var isAlone: Bool
  private var widget = Widget(name: "source-list", props: [:])
  private var rows: [NodeID: SourceRow] = [:]
  /// What begins with a heading is a section.
  private var sections: [[SourceRow]] = []
  private let follower = Follower()
  private(set) lazy var view: UICollectionView = makeView()
  private lazy var source: UICollectionViewDiffableDataSource<Int, NodeID> = makeSource()

  init(item: Item, isAlone: Bool) {
    self.item = item
    self.isAlone = isAlone
    super.init()
    item.keeper = self
  }

  private func makeView() -> UICollectionView {
    let layout = UICollectionViewCompositionalLayout {
      [weak self] (index: Int, environment: NSCollectionLayoutEnvironment)
        -> NSCollectionLayoutSection? in
      self?.section(index, environment)
    }
    let view = UICollectionView(frame: .zero, collectionViewLayout: layout)
    view.backgroundColor = .clear
    view.allowsMultipleSelection = true
    view.delegate = self
    // Our layout knows what is above it.
    view.contentInsetAdjustmentBehavior = .never
    follower.cancelsTouchesInView = false
    follower.delaysTouchesEnded = false
    follower.delegate = self
    view.addGestureRecognizer(follower)
    view.panGestureRecognizer.addTarget(self, action: #selector(scrolls(_:)))
    let hold = UILongPressGestureRecognizer(target: self, action: #selector(holds(_:)))
    hold.cancelsTouchesInView = false
    hold.delegate = self
    view.addGestureRecognizer(hold)
    return view
  }

  private func section(_ index: Int, _ environment: NSCollectionLayoutEnvironment)
    -> NSCollectionLayoutSection
  {
    var look = UICollectionLayoutListConfiguration(
      appearance: isAlone ? .insetGrouped : .sidebar)
    look.backgroundColor = .clear
    let hasHeading: Bool = sections.indices.contains(index) && sections[index].first?.isHeading == true
    look.headerMode = hasHeading ? .firstItemInSection : .none
    return NSCollectionLayoutSection.list(using: look, layoutEnvironment: environment)
  }

  private func makeSource() -> UICollectionViewDiffableDataSource<Int, NodeID> {
    let cells = UICollectionView.CellRegistration<SourceListCell, NodeID> {
      [weak self] (cell: SourceListCell, _: IndexPath, id: NodeID) in
      self?.fill(cell, id)
    }
    return UICollectionViewDiffableDataSource<Int, NodeID>(collectionView: view) {
      (view: UICollectionView, path: IndexPath, id: NodeID) -> UICollectionViewCell? in
      view.dequeueConfiguredReusableCell(using: cells, for: path, item: id)
    }
  }

  func show(_ new: Widget, _ next: [SourceRow]) {
    let (old, before): (Widget, [NodeID: SourceRow]) = (widget, rows)
    widget = new
    rows = [:]
    sections = []
    for row in next {
      rows[row.item.id] = row
      if row.isHeading || sections.isEmpty { sections.append([]) }
      // One without a name only begins something new.
      if !row.isGap { sections[sections.count - 1].append(row) }
    }
    sections.removeAll { $0.isEmpty }
    var snapshot = NSDiffableDataSourceSnapshot<Int, NodeID>()
    for (index, section) in sections.enumerated() {
      snapshot.appendSections([index])
      snapshot.appendItems(section.map { $0.item.id }, toSection: index)
    }
    let changed: [NodeID] = snapshot.itemIdentifiers.filter { (id: NodeID) -> Bool in
      guard let old = before[id] else { return false }
      return old != rows[id]
    }
    snapshot.reconfigureItems(changed)
    let isNew: Bool = before.isEmpty
    source.apply(snapshot, animatingDifferences: !isNew && view.window != nil)
    if isAlone != new.has("alone") {
      isAlone = new.has("alone")
      view.collectionViewLayout.invalidateLayout()
    }
    select(next)
    if old.text("selected") != new.text("selected"), let first = next.first(where: { $0.isSelected }),
      let path = source.indexPath(for: first.item.id)
    {
      view.scrollToItem(at: path, at: [], animated: !isNew)
    }
    view.accessibilityLabel = item.aria["aria-label"]
    tell()
  }

  private func select(_ rows: [SourceRow]) {
    let wanted = Set(rows.filter { $0.isSelected }.compactMap { source.indexPath(for: $0.item.id) })
    let now = Set(view.indexPathsForSelectedItems ?? [])
    for path in now.subtracting(wanted) { view.deselectItem(at: path, animated: false) }
    for path in wanted.subtracting(now) {
      view.selectItem(at: path, animated: false, scrollPosition: [])
    }
  }

  private func fill(_ cell: SourceListCell, _ id: NodeID) {
    guard let row = rows[id] else { return }
    let widget: Widget = row.widget
    var look: UIListContentConfiguration
    if row.isHeading {
      look = isAlone ? .groupedHeader() : .sidebarHeader()
    } else {
      look = isAlone ? .cell() : .sidebarCell()
    }
    look.text = row.isEditing ? nil : widget.text("label")
    if !widget.text("detail").isEmpty && !row.isEditing { look.secondaryText = widget.text("detail") }
    if row.start == nil, let name = symbol(widget.text("icon")) { look.image = UIImage(systemName: name) }
    if widget.has("disabled") {
      look.textProperties.color = .tertiaryLabel
      look.imageProperties.tintColor = .tertiaryLabel
    }
    if let field = row.field {
      cell.contentConfiguration = FieldContent(field: field, margins: look.directionalLayoutMargins)
    } else {
      cell.contentConfiguration = look
    }
    cell.indentationLevel = row.level
    cell.accessories = accessories(row)
    let list: Item = item
    let index: String = widget.text("index")
    let isOff: Bool = widget.has("disabled")
    cell.onChoose = { if !isOff { Act(item: list).select(index) } }
    var traits: UIAccessibilityTraits = row.isHeading ? .header : .button
    if widget.has("disabled") { traits.insert(.notEnabled) }
    cell.accessibilityTraits = traits
    let isTarget: Bool = widget.has("highlighted")
    cell.configurationUpdateHandler = {
      (cell: UICollectionViewCell, state: UICellConfigurationState) in
      var back: UIBackgroundConfiguration = cell.defaultBackgroundConfiguration().updated(for: state)
      if isTarget { back.backgroundColor = .systemFill }
      cell.backgroundConfiguration = back
    }
  }

  private func accessories(_ row: SourceRow) -> [UICellAccessory] {
    let widget: Widget = row.widget
    var all: [UICellAccessory] = []
    func add(_ view: UIView, _ placement: UICellAccessory.Placement) {
      let look = UICellAccessory.CustomViewConfiguration(customView: view, placement: placement)
      all.append(.customView(configuration: look))
    }
    if let start = row.start {
      add(Island(item: start, isFlexible: false), .leading(displayed: .always))
    }
    if !widget.text("badge").isEmpty {
      let text: String = widget.text("badge")
      let look = UIHostingConfiguration { BadgeView(text: text) }.margins(.all, 0)
      let badge: UIView = look.makeContentView()
      badge.sizeToFit()
      add(badge, .trailing(displayed: .always))
    }
    if !widget.text("count").isEmpty { all.append(.label(text: widget.text("count"))) }
    for more in row.more { add(Island(item: more, isFlexible: false), .trailing(displayed: .always)) }
    if widget.has("collapsible") {
      let isClosed: Bool = widget.has("collapsed")
      let arrow = UIImageView(
        image: UIImage(systemName: isClosed ? "chevron.forward" : "chevron.down"))
      arrow.preferredSymbolConfiguration = UIImage.SymbolConfiguration(scale: .small)
      arrow.isAccessibilityElement = true
      arrow.accessibilityLabel = isClosed ? Words.collapsed : Words.expanded
      add(arrow, .trailing(displayed: .always))
    }
    // On a page of its own, each leads to another page.
    if isAlone && !row.isHeading { all.append(.disclosureIndicator()) }
    return all
  }

  /// Also those that one can't see now, as they mustn't be where others are
  func tell() {
    guard view.window != nil, let stage = view.stageAround else { return }
    let covered: CGFloat = stage.bounds.height - stage.coveredBottom
    let below: CGFloat = max(0, view.convert(view.bounds, to: stage).maxY - covered)
    if view.contentInset.bottom != below { view.contentInset.bottom = below }
    for row in rows.values {
      guard let path = source.indexPath(for: row.item.id),
        let place = view.layoutAttributesForItem(at: path)?.frame
      else {
        // Only some space, which is part of what is next to it here
        row.item.putAway(.zero)
        continue
      }
      row.item.put(view.convert(place, to: stage))
    }
    for cell in view.visibleCells { tell(in: cell) }
  }

  private func tell(in view: UIView) {
    if let island = view as? Island {
      island.tell()
    } else {
      for part in view.subviews { tell(in: part) }
    }
  }

  func scrollViewDidScroll(_ scrollView: UIScrollView) { tell() }

  /// The engine has heard of the finger, and the app says what is selected.
  func collectionView(_ view: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool { false }
  func collectionView(_ view: UICollectionView, shouldDeselectItemAt path: IndexPath) -> Bool {
    false
  }

  func collectionView(_ view: UICollectionView, shouldHighlightItemAt path: IndexPath) -> Bool {
    guard let id = source.itemIdentifier(for: path), let row = rows[id] else { return false }
    return !row.isHeading && !row.widget.has("disabled")
  }

  func gestureRecognizer(
    _ recognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool {
    true
  }

  /// What we draw in a row gives its fingers to the engine itself, or is a control.
  func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    guard recognizer === follower else { return true }
    var next: UIView? = touch.view
    while let found = next, found !== view {
      if found is TouchView { return false }
      next = found.superview
    }
    return true
  }

  @objc private func scrolls(_ pan: UIPanGestureRecognizer) {
    if pan.state == .began { follower.stop() }
  }

  /// What someone holds can be dragged, so the list doesn't scroll until they let go.
  @objc private func holds(_ press: UILongPressGestureRecognizer) {
    switch press.state {
    case .began: view.panGestureRecognizer.isEnabled = false
    case .ended, .cancelled, .failed: view.panGestureRecognizer.isEnabled = true
    default: break
    }
  }
}
