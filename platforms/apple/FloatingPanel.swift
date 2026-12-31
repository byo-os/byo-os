import SwiftUI

struct PanelBounds: PreferenceKey {
  static var defaultValue: Anchor<CGRect>? { nil }
  static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
    value = nextValue() ?? value
  }
}

extension Host {
  func synchronizePanel() {
    panel = roots.reversed().compactMap { nodes[$0] }.first {
      $0.kind == "floating-panel" && !$0.hidden
        && (!$0.has("parent") || $0["parent"] == window?.id)
    }
  }
}

struct PanelLayer: ViewModifier {
  @EnvironmentObject var host: Host
  func body(content: Content) -> some View {
    content.overlayPreferenceValue(PanelBounds.self) { bounds in
      if let panel = host.panel {
        GeometryReader { proxy in
          let rect = bounds.map { proxy[$0] } ?? fallback(panel, proxy)
          PanelTrigger(panel: panel)
            .frame(width: max(1, rect.width), height: max(1, rect.height))
            .position(x: rect.midX, y: rect.midY)
            .id(panel.id)
        }
      }
    }
  }
  private func fallback(_ panel: Node, _ proxy: GeometryProxy) -> CGRect {
    let values = panel["anchor"].split(separator: " ").compactMap { Double($0) }.filter(\.isFinite)
    if values.count == 4 {
      let frame = proxy.frame(in: .global)
      return CGRect(
        x: values[0] - frame.minX, y: values[1] - frame.minY, width: max(1, values[2]),
        height: max(1, values[3]))
    }
    let position = panel["place"]
    return CGRect(
      x: position == "top-right" ? proxy.size.width : proxy.size.width / 2,
      y: position.hasPrefix("top")
        ? 0 : position == "bottom" ? proxy.size.height : proxy.size.height / 2,
      width: 1, height: 1)
  }
}

private struct PanelTrigger: View {
  @EnvironmentObject var host: Host
  let panel: Node
  @State private var showing = false
  var body: some View {
    Color.clear
      .onAppear { showing = true }
      .popover(
        isPresented: Binding(
          get: { showing },
          set: { value in
            if showing && !value && host.panel?.id == panel.id { host.event(panel, "close") }
            showing = value
          })
      ) {
        FloatingBody(id: panel.id).environmentObject(host)
      }
  }
}

private struct FloatingBody: View {
  @EnvironmentObject var host: Host
  let id: String
  var body: some View {
    if let panel = host.nodes[id] {
      let width = max(1, panel.number("width", 340))
      let height = panel.has("height") ? CGFloat(max(1, panel.number("height"))) : nil
      let limit = CGFloat(max(1, panel.number("max-height", 480)))
      let close = Button("Close", systemImage: "xmark") { host.event(panel, "close") }
        .keyboardShortcut(.cancelAction)
      Group {
        #if os(iOS)
          NavigationStack {
            Box(node: panel)
              .navigationTitle(panel.title)
              .navigationBarTitleDisplayMode(.inline)
              .toolbar { ToolbarItem(placement: .cancellationAction) { close } }
          }
          .frame(
            width: host.phone ? nil : CGFloat(width),
            height: host.phone ? nil : (height ?? limit) + 56
          )
          .presentationDetents([.height((height ?? limit) + 56), .large])
          .presentationDragIndicator(.visible)
        #else
          VStack(spacing: 0) {
            HStack {
              Text(verbatim: panel.title).font(.headline)
              Spacer()
              close.labelStyle(.iconOnly)
            }.padding(.horizontal).padding(.top, 12).padding(.bottom, 4)
            Box(node: panel).frame(height: height).frame(maxHeight: height ?? limit)
          }
          .frame(width: width)
        #endif
      }
      .interactiveDismissDisabled(!panel.has("transient"))
    }
  }
}
