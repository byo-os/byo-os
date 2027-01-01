// A menu of AppKit with what the engine says. It is changed in place, as it can be open.

import AppKit

enum MenuPart {
  /// One of ours
  case entry(MenuEntry)
  /// One that does something of AppKit, or a line between others
  case fixed(NSMenuItem)
}

/// The number of an item or menu, and what has happened to it
typealias MenuTeller = @MainActor (NodeID, String) -> Void

@MainActor final class LiveMenu: NSObject, NSMenuDelegate, NSMenuItemValidation {
  let menu = NSMenu()
  private let tell: MenuTeller
  /// The item that it is in, which hears that it is open
  var owner: NodeID?
  /// Before it opens
  var onUpdate: () -> Void = {}
  private var isOpen = false
  private var entries: [NodeID: MenuEntry] = [:]
  private var items: [NodeID: NSMenuItem] = [:]
  private var menus: [NodeID: LiveMenu] = [:]
  private var arranged: [NSMenuItem] = []
  /// AppKit doesn't open a menu without anything in it, and some are only filled then.
  private let nothing = NSMenuItem(title: " ", action: nil, keyEquivalent: "")

  init(tell: @escaping MenuTeller) {
    self.tell = tell
    super.init()
    menu.delegate = self
  }

  static func parts(_ entries: [MenuEntry]) -> [MenuPart] {
    entries.map { (entry: MenuEntry) -> MenuPart in .entry(entry) }
  }

  /// What AppKit has put into it by itself
  var others: [NSMenuItem] {
    let own: Set<ObjectIdentifier> = Set(arranged.map { ObjectIdentifier($0) })
    return menu.items.filter { !own.contains(ObjectIdentifier($0)) }
  }

  func show(_ parts: [MenuPart]) {
    var wanted: [NSMenuItem] = []
    var ids: Set<NodeID> = []
    for part in parts {
      switch part {
      case .fixed(let item): wanted.append(item)
      case .entry(let entry):
        ids.insert(entry.id)
        wanted.append(item(for: entry))
      }
    }
    if wanted.isEmpty { wanted = [nothing] }
    LiveMenu.arrange(wanted, before: arranged, in: menu)
    arranged = wanted
    for id in Array(items.keys) where !ids.contains(id) {
      items[id] = nil
      menus[id] = nil
      entries[id] = nil
    }
    // AppKit only asks by itself which are disabled when it opens.
    if isOpen { menu.update() }
  }

  /// Have these in this order. Those of AppKit stay where they are.
  static func arrange(_ wanted: [NSMenuItem], before old: [NSMenuItem], in menu: NSMenu) {
    let isSame: Bool = wanted.count == old.count && zip(wanted, old).allSatisfy { $0 === $1 }
    if isSame { return }
    let ids: Set<ObjectIdentifier> = Set(wanted.map { ObjectIdentifier($0) })
    for item in old where !ids.contains(ObjectIdentifier(item)) && item.menu === menu {
      menu.removeItem(item)
    }
    var start = 0
    for item in wanted {
      let now: [NSMenuItem] = menu.items
      let next: Int? = now.indices.first { (index: Int) -> Bool in
        index >= start && ids.contains(ObjectIdentifier(now[index]))
      }
      if let next = next, now[next] === item {
        start = next + 1
        continue
      }
      item.menu?.removeItem(item)
      let place: Int = min(start, menu.numberOfItems)
      menu.insertItem(item, at: place)
      start = place + 1
    }
  }

  private func item(for entry: MenuEntry) -> NSMenuItem {
    let id: NodeID = entry.id
    if let known = items[id] {
      if entries[id] == entry { return known }
      if known.isSeparatorItem == entry.isSeparator {
        entries[id] = entry
        fill(known, entry)
        return known
      }
      // Its submenu can only be in one item.
      known.submenu = nil
      menus[id] = nil
    }
    let new: NSMenuItem =
      entry.isSeparator
      ? NSMenuItem.separator() : NSMenuItem(title: "", action: nil, keyEquivalent: "")
    new.representedObject = NSNumber(value: id)
    items[id] = new
    entries[id] = entry
    fill(new, entry)
    return new
  }

  private func fill(_ item: NSMenuItem, _ entry: MenuEntry) {
    if entry.isSeparator { return }
    let label: String = entry.text("label")
    if item.title != label { item.title = label }
    item.state = entry.has("checked") ? .on : .off
    // They are shown as the engine hears them.
    item.allowsAutomaticKeyEquivalentLocalization = false
    MenuKeys.show(entry.text("keys"), at: item)
    // Before macOS 26, menus have no icons.
    if hasGlass {
      let name: String? = symbol(entry.text("icon"))
      item.image = name.flatMap { NSImage(systemSymbolName: $0, accessibilityDescription: nil) }
    }
    // AppKit has all with a submenu enabled.
    if entry.has("submenu") && !entry.has("disabled") {
      let more: LiveMenu = menus[entry.id] ?? LiveMenu(tell: tell)
      menus[entry.id] = more
      more.owner = entry.id
      more.menu.title = label
      more.show(LiveMenu.parts(entry.items))
      if item.submenu !== more.menu { item.submenu = more.menu }
      return
    }
    if item.submenu != nil { item.submenu = nil }
    menus[entry.id] = nil
    item.target = self
    item.action = #selector(choose(_:))
  }

  private func entry(of item: NSMenuItem) -> MenuEntry? {
    guard let number = item.representedObject as? NSNumber else { return nil }
    return entries[number.uint64Value]
  }

  @objc private func choose(_ item: NSMenuItem) {
    if let chosen = entry(of: item) { tell(chosen.id, "press") }
  }

  func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
    guard let asked = entry(of: menuItem) else { return true }
    return !asked.has("disabled")
  }

  func menuNeedsUpdate(_ menu: NSMenu) { onUpdate() }

  func menuWillOpen(_ menu: NSMenu) {
    isOpen = true
    if let owner = owner { tell(owner, "open-menu") }
  }

  func menuDidClose(_ menu: NSMenu) { isOpen = false }
}
