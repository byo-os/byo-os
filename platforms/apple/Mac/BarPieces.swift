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
    update()
  }

  /// A pop-up button gets its glass from the toolbar, as all buttons do. What is drawn by us has none around it.
  func update() {
    let parts: [Item] = item.look.widget == nil ? item.children : [item]
    let isButton: Bool = parts.count == 1 && parts[0].look.widget?.name == "select"
    if bar.isBordered != isButton { bar.isBordered = isButton }
  }

  func tell() { island.tell() }
}

/// To the page before this one
@MainActor final class BackPiece: NSObject, BarPiece {
  let bar: NSToolbarItem
  private let toolbar: Item

  init(_ id: NSToolbarItem.Identifier, toolbar: Item) {
    bar = NSToolbarItem(itemIdentifier: id)
    self.toolbar = toolbar
    super.init()
    let name: String = NSLocalizedString("Back", comment: "")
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
