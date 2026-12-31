import SwiftUI

// Keep the displayed label separate from the target. A proxy can point to
// an existing item or embed another menu with additional local commands.
struct PopupItem {
  let node: Node
  let children: [PopupItem]
  let disabled: Bool
  var separator: Bool { node["type"] == "separator" }
}

extension Host {
  func popupItems(_ root: Node) -> [PopupItem] {
    func expand(_ parent: Node, _ path: Set<String>, _ disabled: Bool) -> [PopupItem] {
      guard !path.contains(parent.id), path.count < 32 else { return [] }
      let visited = path.union([parent.id])
      let reference =
        parent.kind == "popup" ? parent["menu"] : parent["type"] == "menu" ? parent["from"] : ""
      var result: [PopupItem] = []
      if let ref = nodes[reference], visible(ref) {
        result = expand(ref, visited, disabled || ref.has("disabled"))
      }
      for child in children(parent) where child.kind == "menu-item" {
        guard
          let target = child["type"] == "item" && child.has("from") ? nodes[child["from"]] : child,
          target.kind == "menu-item", visible(target), !visited.contains(target.id)
        else { continue }
        let inactive = disabled || child.has("disabled") || target.has("disabled")
        result.append(
          PopupItem(node: target, children: expand(target, visited, inactive), disabled: inactive))
      }
      return result
    }
    return expand(root, [], false)
  }

  func synchronizePopup() {
    let candidate = roots.reversed().compactMap { nodes[$0] }.first {
      $0.kind == "popup" && !$0.hidden
    }
    if popup?.source.id != candidate?.id {
      popup = candidate.map { PopupSession(self, $0) }
    }
  }
}

@MainActor final class PopupSession: NSObject, Identifiable {
  weak var host: Host?
  let source: Node
  var finished = false
  var shown = false
  var anchor = CGRect.zero
  #if os(macOS)
    weak var menu: NSMenu?
  #else
    weak var button: PopupButton?
  #endif
  init(_ host: Host, _ root: Node) {
    self.host = host
    source = root
  }
  var items: [PopupItem] {
    guard let host, let root = host.nodes[source.id] else { return [] }
    return host.popupItems(root)
  }
  func place(in bounds: CGRect) -> CGRect {
    #if os(iOS)
      if let marker = host?.popupMarkers[source["at"]]?.allObjects.first(where: {
        $0.window != nil && !$0.bounds.isEmpty
      }),
        let window = marker.window
      {
        return marker.convert(marker.bounds, to: window)
      }
    #endif
    if let rect = host?.popupRects[source["at"]], !rect.isEmpty { return rect }
    let x = source.number("x", bounds.midX)
    let y = source.number("y", bounds.midY)
    return CGRect(
      x: max(bounds.minX, min(bounds.maxX - 1, x)), y: max(bounds.minY, min(bounds.maxY - 1, y)),
      width: 1, height: 1)
  }
  func properties() -> Object {
    var props: Object = [:]
    for key in ["seat", "window"] where source.has(key) { props[key] = source[key] }
    if source.has("at") && anchor.width > 1 {
      props["from"] = [anchor.minX, anchor.minY, anchor.width, anchor.height].map {
        String(Int($0.rounded()))
      }.joined(separator: " ")
    }
    return props
  }
  func choose(_ id: String) {
    guard !finished, let host, host.popup === self else { return }
    func enabled(_ children: [PopupItem]) -> Node? {
      for item in children where !item.disabled && !item.separator {
        if item.node.id == id && item.children.isEmpty { return item.node }
        if let result = enabled(item.children) { return result }
      }
      return nil
    }
    guard let item = enabled(items) else { return }
    if item["standard"] == "paste" { host.refreshClipboard() }
    host.event(item, "activate", properties())
    close(done: true)
  }
  func close(done: Bool = false) {
    guard !finished, let host, host.popup === self else { return }
    finished = true
    host.event(source, "close", ["reason": done ? "done" : "dismissed"])
  }
}

// Coordinates are in the hosting window, also for controls in native toolbars.
#if os(iOS)
  // SwiftUI can translate a toolbar Button to a UIBarButtonItem, leaving
  // its background in a detached measuring view. Keep a real UIKit source
  // for menus that arrive asynchronously from the controller.
  struct MenuTrigger: UIViewRepresentable {
    let host: Host
    let node: Node
    final class Trigger: UIButton {
      weak var host: Host?
      var key = ""
      @objc func open() {
        guard let host, let source = host.nodes[key] else { return }
        if let window { host.popupRects[key] = convert(bounds, to: window) }
        host.control(source, 0)
      }
    }
    func makeUIView(context: Context) -> Trigger {
      let button = Trigger(type: .system)
      button.addTarget(button, action: #selector(Trigger.open), for: .primaryActionTriggered)
      return button
    }
    func updateUIView(_ view: Trigger, context: Context) {
      view.host = host
      view.key = node.id
      var config = UIButton.Configuration.plain()
      config.image = node.symbol.flatMap { UIImage(systemName: $0) }
      if config.image == nil { config.title = node.title }
      view.configuration = config
      view.accessibilityLabel = node.title
      view.accessibilityIdentifier = node.id
      view.isEnabled = !node.has("disabled")
      if host.popupMarkers[node.id] == nil { host.popupMarkers[node.id] = .weakObjects() }
      host.popupMarkers[node.id]?.add(view)
    }
  }
#endif
struct PopupAnchor: ViewModifier {
  @EnvironmentObject var host: Host
  let n: Node
  @ViewBuilder func body(content: Content) -> some View {
    if host.panel?["at"] == n.id {
      content.anchorPreference(key: PanelBounds.self, value: .bounds) { $0 }
    } else if n.kind == "button" || n.has("opens-menu") || host.popup?.source["at"] == n.id {
      content.onGeometryChange(
        for: CGRect.self, of: { $0.frame(in: .global) },
        action: { rect in
          if !rect.isEmpty && (host.popupRects[n.id] == nil || rect.origin != .zero) {
            host.popupRects[n.id] = rect
          }
        })
    } else {
      content
    }
  }
}

struct PopupLayer: ViewModifier {
  @EnvironmentObject var host: Host
  func body(content: Content) -> some View {
    content.overlay(alignment: .topLeading) {
      if let session = host.popup {
        GeometryReader { proxy in
          let frame = proxy.frame(in: .global)
          let rect = session.place(in: frame)
          #if os(iOS)
            // A toolbar can move between SwiftUI layout and UIKit menu
            // presentation. Let one coordinate system position the trigger.
            PopupSurface(session: session, anchor: rect)
              .frame(width: proxy.size.width, height: proxy.size.height)
              .id(ObjectIdentifier(session))
          #else
            PopupSurface(session: session, anchor: rect)
              .frame(width: rect.width, height: rect.height)
              .position(x: rect.midX - frame.minX, y: rect.midY - frame.minY)
              .id(ObjectIdentifier(session))
          #endif
        }
      }
    }
  }
}

#if os(macOS)
  extension PopupSession: NSMenuDelegate {
    func build(_ items: [PopupItem], title: String = "") -> NSMenu {
      let menu = NSMenu(title: title)
      menu.autoenablesItems = false
      menu.delegate = self
      for item in items {
        if item.separator {
          menu.addItem(.separator())
          continue
        }
        let n = item.node
        let entry = NSMenuItem(title: n.title, action: #selector(selected(_:)), keyEquivalent: "")
        entry.target = self
        entry.representedObject = n.id
        entry.isEnabled = !item.disabled
        entry.state = n.has("checked") ? .on : .off
        if let name = n.symbol {
          entry.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
        }
        if let shortcut = n.shortcut {
          entry.keyEquivalent = String(shortcut.key.character)
          var mask: NSEvent.ModifierFlags = []
          if shortcut.modifiers.contains(.command) { mask.insert(.command) }
          if shortcut.modifiers.contains(.shift) { mask.insert(.shift) }
          if shortcut.modifiers.contains(.option) { mask.insert(.option) }
          if shortcut.modifiers.contains(.control) { mask.insert(.control) }
          entry.keyEquivalentModifierMask = mask
        }
        if !item.children.isEmpty || n["type"] == "menu" {
          entry.submenu = build(item.children, title: n.title)
        }
        menu.addItem(entry)
      }
      return menu
    }
    func menuWillOpen(_ menu: NSMenu) {
      guard let parent = menu.supermenu,
        let id = parent.items.first(where: { $0.submenu === menu })?.representedObject as? String,
        let node = host?.nodes[id]
      else { return }
      host?.event(node, "open-menu", properties())
    }
    @objc func selected(_ sender: NSMenuItem) {
      if let id = sender.representedObject as? String { choose(id) }
    }
  }
  struct PopupSurface: NSViewRepresentable {
    let session: PopupSession
    let anchor: CGRect
    final class Anchor: NSView {
      weak var session: PopupSession?
      private var scheduled = false
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        presentWhenAttached()
      }
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
      func presentWhenAttached() {
        guard window != nil, !scheduled, let session, !session.shown, !session.finished else {
          return
        }
        scheduled = true
        // SwiftUI may attach a measuring view after updateNSView, or
        // replace it before this turn. Only present from a mounted anchor.
        DispatchQueue.main.async { [weak self, weak session] in
          guard let self else { return }
          self.scheduled = false
          guard let session, self.session === session, self.window != nil,
            !session.shown, !session.finished, session.host?.popup === session
          else { return }
          self.present(session)
        }
      }
      private func present(_ session: PopupSession) {
        guard session.host?.popup === session
        else { return }
        let menu = session.build(session.items, title: session.source.title)
        guard menu.items.count > 0 else {
          session.close()
          return
        }
        menu.minimumWidth = max(
          session.source.number("min-width"),
          session.source.has("match-width") ? bounds.width : 0)
        session.menu = menu
        session.shown = true
        menu.popUp(
          positioning: nil, at: NSPoint(x: 0, y: isFlipped ? bounds.height : 0), in: self)
        session.close()
      }
    }
    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ view: Anchor, context: Context) {
      session.anchor = anchor
      view.session = session
      view.presentWhenAttached()
    }
  }
#else
  final class PopupButton: UIButton, UIEditMenuInteractionDelegate {
    var editMenu: UIEditMenuInteraction?
    func editMenuInteraction(
      _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
      suggestedActions: [UIMenuElement]
    ) -> UIMenu? { menu }
    func editMenuInteraction(
      _ interaction: UIEditMenuInteraction,
      willPresentMenuFor configuration: UIEditMenuConfiguration,
      animator: UIEditMenuInteractionAnimating
    ) { session?.shown = true }
    func editMenuInteraction(
      _ interaction: UIEditMenuInteraction,
      willDismissMenuFor configuration: UIEditMenuConfiguration,
      animator: UIEditMenuInteractionAnimating
    ) {
      animator.addCompletion { [weak session] in session?.close() }
    }
    func dismiss() {
      editMenu?.dismissMenu()
      contextMenuInteraction?.dismissMenu()
    }
    weak var session: PopupSession?
    var attempted = false
    override func didMoveToWindow() {
      super.didMoveToWindow()
      schedule()
    }
    func schedule() {
      guard window != nil, !attempted else { return }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in
        guard let self, let session, window != nil, !bounds.isEmpty, menu != nil,
          !attempted, !session.shown, !session.finished, session.host?.popup === session
        else { return }
        // UIKit can move toolbar content while dismissing the keyboard.
        // Resolve the source in window coordinates just before presentation.
        if let window, let parent = superview {
          let target = session.place(in: window.bounds)
          if target.width > 1 || session.source.has("x") {
            session.anchor = target
            frame = parent.convert(target, from: window)
          }
        }
        // A detached measuring copy must never own the presented menu.
        session.button = self
        attempted = true
        if #available(iOS 17.4, *) {
          performPrimaryAction()
        } else {
          let interaction = UIEditMenuInteraction(delegate: self)
          editMenu = interaction
          addInteraction(interaction)
          interaction.presentEditMenu(
            with: UIEditMenuConfiguration(
              identifier: nil, sourcePoint: CGPoint(x: bounds.midX, y: bounds.maxY)))
        }
      }
    }
    override func contextMenuInteraction(
      _ interaction: UIContextMenuInteraction,
      willDisplayMenuFor configuration: UIContextMenuConfiguration,
      animator: UIContextMenuInteractionAnimating?
    ) {
      super.contextMenuInteraction(
        interaction, willDisplayMenuFor: configuration, animator: animator)
      session?.shown = true
    }
    override func contextMenuInteraction(
      _ interaction: UIContextMenuInteraction, willEndFor configuration: UIContextMenuConfiguration,
      animator: UIContextMenuInteractionAnimating?
    ) {
      super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
      // UIKit begins dismissing before invoking the selected UIAction.
      if let animator {
        animator.addCompletion { [weak session] in session?.close() }
      } else {
        DispatchQueue.main.async { [weak session] in session?.close() }
      }
    }
  }
  extension PopupSession {
    func build(_ items: [PopupItem], title: String = "") -> UIMenu {
      var groups: [[UIMenuElement]] = [[]]
      for item in items {
        if item.separator {
          if groups.last?.isEmpty == false { groups.append([]) }
          continue
        }
        let n = item.node
        let icon = n.symbol.flatMap { UIImage(systemName: $0) }
        var attributes: UIMenuElement.Attributes = []
        if item.disabled { attributes.insert(.disabled) }
        if n.has("danger") { attributes.insert(.destructive) }
        let element: UIMenuElement
        if !item.children.isEmpty || n["type"] == "menu" {
          let lazy = UIDeferredMenuElement.uncached { [weak self] complete in
            guard let self, let host = self.host else {
              complete([])
              return
            }
            host.event(n, "open-menu", self.properties())
            let entries = host.popupItems(host.nodes[n.id] ?? n)
            complete(self.build(entries).children)
          }
          let submenu = UIMenu(title: n.title, image: icon, children: [lazy])
          if item.disabled {
            element = UIAction(title: n.title, image: icon, attributes: .disabled) { _ in }
          } else {
            element = submenu
          }
        } else {
          element = UIAction(
            title: n.title, image: icon, attributes: attributes,
            state: n.has("checked") ? .on : .off
          ) { [weak self] _ in self?.choose(n.id) }
        }
        groups[groups.count - 1].append(element)
      }
      let children: [UIMenuElement] =
        groups.count == 1
        ? groups[0]
        : groups.filter { !$0.isEmpty }.map { UIMenu(options: .displayInline, children: $0) }
      return UIMenu(title: title, children: children)
    }
  }
  struct PopupSurface: UIViewRepresentable {
    let session: PopupSession
    let anchor: CGRect
    final class AnchorView: UIView {
      let trigger = PopupButton(type: .system)
      override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hit = super.hitTest(point, with: event)
        return hit === self ? nil : hit
      }
      override func layoutSubviews() {
        super.layoutSubviews()
        guard let window, let session = trigger.session else { return }
        trigger.frame = convert(session.anchor, from: window)
        trigger.schedule()
      }
    }
    func makeUIView(context: Context) -> AnchorView {
      let parent = AnchorView()
      let button = parent.trigger
      parent.addSubview(button)
      button.session = session
      button.showsMenuAsPrimaryAction = true
      button.isAccessibilityElement = false
      return parent
    }
    func updateUIView(_ view: AnchorView, context: Context) {
      let button = view.trigger
      guard !button.attempted, !session.shown, !session.finished else { return }
      session.anchor = anchor
      view.setNeedsLayout()
      button.menu = session.build(session.items, title: session.source.title)
      button.schedule()
    }
    static func dismantleUIView(_ view: AnchorView, coordinator: ()) {
      let button = view.trigger
      button.dismiss()
      button.menu = nil
    }
  }
#endif
