import SwiftUI

extension Host {
  func rowReceiver(_ item: Node, in list: Node) -> Node? {
    func listens(_ node: Node) -> Bool {
      node["events"].split(separator: ",").contains("pointerdown")
    }
    if listens(item) { return item }
    for child in children(item) where child.kind == "view" {
      if listens(child) { return child }
      if let overlay = children(child).first(where: listens) { return overlay }
    }
    if listens(list) { return list }
    if let parent = nodes[list.parent ?? ""], listens(parent) { return parent }
    return nil
  }

  func requestRowMenu(_ item: Node, in list: Node, index: Int, at point: CGPoint) {
    guard let receiver = rowReceiver(item, in: list) else { return }
    if list.kind != "source-list" {
      let count = Int(list["count"]) ?? list.children.count
      let selection = ListSelection.binding(self, list, count)
      if !selection.wrappedValue.contains(index) { selection.wrappedValue = [index] }
    }
    // List selection publishes on the next turn. The menu must see that selection.
    DispatchQueue.main.async {
      self.event(
        receiver, "pointerdown",
        [
          "button": "2", "target": item.id, "client-x": String(Int(point.x)),
          "client-y": String(Int(point.y)),
        ])
    }
  }
}

struct RowMenu: ViewModifier {
  @EnvironmentObject var host: Host
  let list: Node
  let item: Node?
  let index: Int
  #if os(iOS)
    @State private var center = CGPoint.zero
  #endif
  @ViewBuilder func body(content: Content) -> some View {
    if let item, !item.has("editing"), !item.has("disabled"),
      host.rowReceiver(item, in: list) != nil
    {
      #if os(macOS)
        content.overlay {
          SecondaryClick { host.requestRowMenu(item, in: list, index: index, at: $0) }
        }
      #else
        content.onGeometryChange(for: CGPoint.self) { proxy in
          let rect = proxy.frame(in: .global)
          return CGPoint(x: rect.midX, y: rect.midY)
        } action: {
          center = $0
        }
        .simultaneousGesture(
          LongPressGesture().onEnded { _ in
            host.requestRowMenu(item, in: list, index: index, at: center)
          })
      #endif
    } else {
      content
    }
  }
}

#if os(macOS)
  private struct SecondaryClick: NSViewRepresentable {
    let action: (CGPoint) -> Void
    final class HitView: NSView {
      var action: ((CGPoint) -> Void)?
      override func hitTest(_ point: NSPoint) -> NSView? {
        guard let event = NSApp.currentEvent,
          event.type == .rightMouseDown
            || (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
        else { return nil }
        return super.hitTest(point)
      }
      override func mouseDown(with event: NSEvent) { rightMouseDown(with: event) }
      override func rightMouseDown(with event: NSEvent) {
        guard let root = window?.contentView else { return }
        let p = root.convert(event.locationInWindow, from: nil)
        action?(CGPoint(x: p.x, y: root.isFlipped ? p.y : root.bounds.height - p.y))
      }
    }
    func makeNSView(context: Context) -> HitView { HitView() }
    func updateNSView(_ view: HitView, context: Context) { view.action = action }
  }
#endif
