// Menus that open next to something, or where a finger is. UIKit only opens those of a button, so each gets one that nobody
// sees, where it belongs.

import UIKit

@available(iOS 17.4, *)
@MainActor final class Menus {
  private weak var host: PhoneHost?
  private var next: MenuState?
  private var shown: MenuAnchor?
  /// Those that we have said are closed. The engine can still have them for a while.
  private var closed: Set<NodeID> = []

  init(host: PhoneHost) { self.host = host }

  func take(_ all: [MenuState], gone: [NodeID]) {
    for id in gone { drop(id) }
    for state in all where !state.isBar { take(state) }
  }

  /// One is new, or something in it is different.
  private func take(_ state: MenuState) {
    if closed.contains(state.id) { return }
    if let shown = shown, shown.content.id == state.id {
      shown.change(state)
      return
    }
    next = state
    if let shown = shown { shown.cancel() } else { showSoon() }
  }

  private func drop(_ id: NodeID) {
    closed.remove(id)
    if next?.id == id { next = nil }
    if let shown = shown, shown.content.id == id {
      shown.isGone = true
      shown.cancel()
    }
  }

  /// The engine is still busy with what has opened it.
  private func showSoon() {
    DispatchQueue.main.async { [weak self] in
      MainActor.assumeIsolated { self?.show() }
    }
  }

  private func show() {
    guard shown == nil, let state = next else { return }
    next = nil
    guard let stage = host?.stage(of: state.window) else {
      closed.insert(state.id)
      send(state.id, "close")
      return
    }
    let anchor = MenuAnchor(state) { [weak self] (id: NodeID, event: String) in
      self?.send(id, event)
    }
    anchor.onEnd = { [weak self, weak anchor] in
      if let anchor = anchor { self?.finish(anchor) }
    }
    shown = anchor
    anchor.open(in: stage)
  }

  private func finish(_ anchor: MenuAnchor) {
    guard shown === anchor else { return }
    shown = nil
    anchor.removeFromSuperview()
    if !anchor.isGone {
      closed.insert(anchor.content.id)
      send(anchor.content.id, "close")
    }
    if next != nil { showSoon() }
  }

  private func send(_ id: NodeID, _ event: String) {
    host?.session?.send(Input.widget(id, event, []))
  }
}

@available(iOS 17.4, *)
@MainActor private final class MenuAnchor: UIButton {
  private(set) var content: MenuState
  private let tell: (NodeID, String) -> Void
  var onEnd: () -> Void = {}
  /// The engine doesn't have it any more.
  var isGone = false
  private var isOpen = false
  private var hasEnded = false
  /// Submenus that someone has opened, and that the app has still to fill
  private var waiting: [NodeID: ([UIMenuElement]) -> Void] = [:]

  init(_ state: MenuState, tell: @escaping (NodeID, String) -> Void) {
    content = state
    self.tell = tell
    super.init(frame: .zero)
    showsMenuAsPrimaryAction = true
    preferredMenuElementOrder = .fixed
    isAccessibilityElement = false
    menu = UIMenu(children: elements(state.items))
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  func open(in stage: Stage) {
    let at: CGRect = content.at.rect
    let isPoint: Bool = at.width <= 0 && at.height <= 0
    var place = CGRect(
      x: at.minX, y: at.minY, width: max(at.width, 1), height: max(at.height, 1))
    if content.has("at-pointer") {
      place = CGRect(origin: stage.lastPlace, size: CGSize(width: 1, height: 1))
    } else if isPoint {
      place.size = CGSize(width: 1, height: 1)
    }
    frame = place
    stage.addSubview(self)
    layoutIfNeeded()
    performPrimaryAction()
    // UIKit doesn't say if it can't open one, such as during another one.
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
      MainActor.assumeIsolated {
        if let self = self, !self.isOpen { self.end() }
      }
    }
  }

  func cancel() {
    if isOpen { contextMenuInteraction?.dismissMenu() } else { end() }
  }

  func change(_ new: MenuState) {
    let old: MenuState = content
    content = new
    guard new.items != old.items else { return }
    fill(new.items)
    let all = UIMenu(children: elements(new.items))
    menu = all
    guard isOpen else { return }
    contextMenuInteraction?.updateVisibleMenu { (visible: UIMenu) -> UIMenu in
      // It is called for the one in front, which can be a submenu.
      MenuAnchor.find(visible.identifier, in: all) ?? visible
    }
  }

  private static func find(_ id: UIMenu.Identifier, in menu: UIMenu) -> UIMenu? {
    for case let more as UIMenu in menu.children {
      if more.identifier == id { return more }
      if let found = find(id, in: more) { return found }
    }
    return id.rawValue.hasPrefix("byo-") ? nil : menu
  }

  /// Whoever waits for what is in a submenu gets it.
  private func fill(_ entries: [MenuEntry]) {
    for entry in entries {
      if !entry.items.isEmpty, let answer = waiting.removeValue(forKey: entry.id) {
        answer(elements(entry.items))
      }
      fill(entry.items)
    }
  }

  /// What is between two lines is a menu in its place.
  private func elements(_ entries: [MenuEntry]) -> [UIMenuElement] {
    let groups: [[MenuEntry]] = entries.split { $0.isSeparator }.map { Array($0) }
    if groups.count < 2 { return (groups.first ?? []).map { element($0) } }
    return groups.map { (group: [MenuEntry]) -> UIMenuElement in
      let id = UIMenu.Identifier("byo-group-\(group.first?.id ?? 0)")
      return UIMenu(
        identifier: id, options: .displayInline, children: group.map { element($0) })
    }
  }

  private func element(_ entry: MenuEntry) -> UIMenuElement {
    let image: UIImage? = symbol(entry.text("icon")).flatMap { UIImage(systemName: $0) }
    let id: NodeID = entry.id
    if entry.has("submenu") && !entry.has("disabled") {
      return UIMenu(
        title: entry.text("label"), image: image, identifier: UIMenu.Identifier("byo-\(id)"),
        children: entry.items.isEmpty ? [later(id)] : elements(entry.items))
    }
    var attributes: UIMenuElement.Attributes = []
    if entry.has("disabled") { attributes.insert(.disabled) }
    if entry.has("danger") { attributes.insert(.destructive) }
    return UIAction(
      title: entry.text("label"), image: image, attributes: attributes,
      state: entry.has("checked") ? .on : .off
    ) { [weak self] (_: UIAction) in
      self?.tell(id, "press")
    }
  }

  /// Apps may only fill a submenu once it is open.
  private func later(_ id: NodeID) -> UIMenuElement {
    UIDeferredMenuElement.uncached { [weak self] (answer: @escaping ([UIMenuElement]) -> Void) in
      guard let self = self else {
        answer([])
        return
      }
      self.waiting[id] = answer
      self.tell(id, "open-menu")
    }
  }

  override func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction,
    willDisplayMenuFor configuration: UIContextMenuConfiguration,
    animator: (any UIContextMenuInteractionAnimating)?
  ) {
    super.contextMenuInteraction(
      interaction, willDisplayMenuFor: configuration, animator: animator)
    isOpen = true
  }

  /// What was chosen comes before the end of this.
  override func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction,
    willEndFor configuration: UIContextMenuConfiguration,
    animator: (any UIContextMenuInteractionAnimating)?
  ) {
    super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
    isOpen = false
    if let animator = animator {
      animator.addCompletion { [weak self] in self?.end() }
    } else {
      end()
    }
  }

  private func end() {
    guard !hasEnded else { return }
    hasEnded = true
    for answer in waiting.values { answer([]) }
    waiting = [:]
    onEnd()
  }
}
