// What a toolbar of AppKit has for each thing in one of ours

import AppKit

@MainActor protocol BarPiece: Keeper {
  var bar: NSToolbarItem { get }
  func update()
}

@MainActor final class ButtonPiece: BarPiece {
  let bar: NSToolbarItem
  private let button: BarButton

  init(_ id: NSToolbarItem.Identifier, item: Item, stage: Stage) {
    bar = NSToolbarItem(itemIdentifier: id)
    button = BarButton(item: item, stage: stage)
    bar.view = button
    update()
  }

  func update() {
    button.update()
    button.describe(bar)
  }

  func tell() { button.tell() }
}

/// Buttons that belong together
@MainActor final class GroupPiece: BarPiece {
  private let group: NSToolbarItemGroup
  private let item: Item
  private weak var stage: Stage?
  private var buttons: [BarButton] = []

  var bar: NSToolbarItem { group }

  init(_ id: NSToolbarItem.Identifier, item: Item, stage: Stage) {
    group = NSToolbarItemGroup(itemIdentifier: id)
    self.item = item
    self.stage = stage
    update()
  }

  func update() {
    let wanted: [Item] = item.buttons
    let isSame: Bool =
      wanted.count == buttons.count && zip(wanted, buttons).allSatisfy { $0 === $1.item }
    if !isSame, let stage = stage {
      buttons = wanted.map { BarButton(item: $0, stage: stage) }
      group.subitems = buttons.map { (button: BarButton) -> NSToolbarItem in
        let id = NSToolbarItem.Identifier("\(group.itemIdentifier.rawValue)-\(button.item.id)")
        let part = NSToolbarItem(itemIdentifier: id)
        part.view = button
        return part
      }
    }
    for (button, part) in zip(buttons, group.subitems) {
      button.update()
      button.describe(part)
    }
    group.label = item.look.widget?.spoken ?? ""
  }

  func tell() {
    var all: CGRect = .null
    for button in buttons {
      if let place = stage?.place(of: button) { all = all.union(place) }
    }
    if !all.isNull { item.put(all) }
    for button in buttons { button.tell() }
  }
}

/// What the app has in it otherwise, such as a title
@MainActor final class ViewPiece: BarPiece {
  let bar: NSToolbarItem
  private let item: Item
  private let island: Island

  init(_ id: NSToolbarItem.Identifier, item: Item, isFlexible: Bool, stage: Stage) {
    bar = NSToolbarItem(itemIdentifier: id)
    self.item = item
    island = Island(item: item, isFlexible: isFlexible, stage: stage)
    bar.view = island
  }

  func update() {}
  func tell() { island.tell() }
}

/// A pop-up button, which is that of AppKit itself, so the toolbar has glass around it as around all buttons
@MainActor final class PopUpPiece: BarPiece {
  let bar: NSToolbarItem
  private let item: Item
  private weak var stage: Stage?
  private let button = PopUpButton(isInToolbar: true)
  private let width: NSLayoutConstraint

  init(_ id: NSToolbarItem.Identifier, item: Item, stage: Stage) {
    bar = NSToolbarItem(itemIdentifier: id)
    self.item = item
    self.stage = stage
    width = button.widthAnchor.constraint(equalToConstant: max(item.rect.width, 1))
    width.isActive = true
    bar.view = button
    bar.isBordered = true
    update()
  }

  func update() {
    guard let widget = item.look.widget else { return }
    button.show(widget, chosen: item.chosen, act: Act(item: item))
    let wanted: CGFloat = max(item.rect.width, 1)
    if width.constant != wanted { width.constant = wanted }
    bar.label = widget.spoken
  }

  func tell() {
    // It is as wide as our layout says, so only where it is can be new.
    guard let place = stage?.place(of: button), place.width > 0 else { return }
    item.put(at: place.origin, width: nil, height: nil)
  }
}

/// To the page before this one
@MainActor final class BackPiece: NSObject, BarPiece {
  let bar: NSToolbarItem
  private let toolbar: Item

  init(_ id: NSToolbarItem.Identifier, toolbar: Item) {
    bar = NSToolbarItem(itemIdentifier: id)
    self.toolbar = toolbar
    super.init()
    let name: String = toolbar.look.widget?.text("back") ?? ""
    bar.image = NSImage(systemSymbolName: "chevron.backward", accessibilityDescription: name)
    bar.label = name
    bar.toolTip = name
    bar.isBordered = true
    // It is before the title then.
    bar.isNavigational = true
    bar.target = self
    bar.action = #selector(goBack(_:))
  }

  @objc private func goBack(_ sender: Any?) { Act(item: toolbar).goBack() }

  func update() {}
  func tell() {}
}

/// The line between two panes goes on through the toolbar, so what belongs to each is above it.
@MainActor final class EdgePiece: BarPiece {
  let bar: NSToolbarItem

  init(_ id: NSToolbarItem.Identifier, split: NSSplitView) {
    bar = NSTrackingSeparatorToolbarItem(identifier: id, splitView: split, dividerIndex: 0)
  }

  func update() {}
  func tell() {}
}
