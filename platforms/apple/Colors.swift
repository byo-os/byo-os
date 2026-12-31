import SwiftUI

extension Node {
  var colorGroup: String { self["group"].isEmpty ? id : self["group"] }
  var isColorControl: Bool {
    kind == "color-well" || kind == "color-dialog" || kind == "color-picker"
  }
}

extension Color {
  // BYO writes unpremultiplied sRGB, with opacity in the last byte.
  func pickerValue(alpha: Bool) -> String {
    let rgb = resolve(in: EnvironmentValues())
    func byte(_ value: Float) -> Int {
      guard value.isFinite else { return 0 }
      return Int((min(1, max(0, value)) * 255).rounded())
    }
    let hex = String(format: "#%02x%02x%02x", byte(rgb.red), byte(rgb.green), byte(rgb.blue))
    return alpha ? hex + String(format: "%02x", byte(rgb.opacity)) : hex
  }
}

extension Host {
  func pickerColor(_ n: Node) -> Color {
    Color.resolve(colorValues[n.colorGroup] ?? n["value"]) ?? .black
  }

  func updateColor(_ n: Node, _ color: Color, continuous: Bool = false) {
    guard let live = nodes[n.id], live.isColorControl, !live.has("disabled") else { return }
    let value = color.pickerValue(alpha: live.has("alpha"))
    if colorValues[live.colorGroup] != value { colorValues[live.colorGroup] = value }
    if live.has("modal") {
      event(live, "select", ["value": value])
    } else {
      control(live, continuous ? 2 : 3, value)
    }
  }

  func closeColor(_ n: Node) {
    if requestedColor == n.id { requestedColor = nil }
    if n.kind == "color-dialog" { event(n, "close") }
  }

  var activeColor: Node? {
    if let id = requestedColor, let well = nodes[id], well.kind == "color-well",
      !well.has("disabled")
    {
      return well
    }
    return roots.reversed().compactMap { nodes[$0] }.first {
      $0.kind == "color-dialog" && !$0.hidden && !$0.has("modal")
    }
  }
}

struct Swatch: View {
  @EnvironmentObject var host: Host
  let n: Node
  @FocusState private var focused: Bool
  var body: some View {
    ColorPicker(
      n.title, selection: Binding(get: { host.pickerColor(n) }, set: { host.updateColor(n, $0) }),
      supportsOpacity: n.has("alpha")
    )
    .labelsHidden().accessibilityLabel(n.title).help(n.title)
    .focused($focused)
    .onChange(of: host.focused, initial: true) { _, id in if id == n.id { focused = true } }
  }
}

struct ChooseColor: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var draft: Color?
  var body: some View {
    let choice = Binding(get: { draft ?? host.pickerColor(n) }, set: { draft = $0 })
    VStack {
      #if os(iOS)
        ColorPickerSurface(n: n, selected: choice)
      #else
        ColorPicker(n.title, selection: choice, supportsOpacity: n.has("alpha")).labelsHidden()
      #endif
      HStack {
        Button("Cancel", role: .cancel) { host.closeColor(n) }.keyboardShortcut(.cancelAction)
        Spacer()
        Button("Choose") { host.updateColor(n, choice.wrappedValue) }.keyboardShortcut(
          .defaultAction)
      }.padding()
    }
  }
}

struct ColorPresentation: ViewModifier {
  @EnvironmentObject var host: Host
  func body(content: Content) -> some View {
    #if os(macOS)
      content.background {
        if let n = host.activeColor {
          PanelWell(host: host, n: n).id(n.id).frame(width: 0, height: 0)
        }
      }
    #else
      content.sheet(
        item: Binding(
          get: { host.activeColor },
          set: { next in
            if next == nil, let n = host.activeColor { host.closeColor(n) }
          })
      ) { item in
        ColorPickerSurface(n: item, selected: nil).environmentObject(host)
      }
    #endif
  }
}

#if os(iOS)
  struct ColorPickerSurface: UIViewControllerRepresentable {
    @EnvironmentObject var host: Host
    let n: Node
    let selected: Binding<Color>?
    @MainActor final class Delegate: NSObject, UIColorPickerViewControllerDelegate {
      weak var host: Host?
      let n: Node
      let selected: Binding<Color>?
      var last: String?
      var pending: Color?
      init(_ host: Host, _ n: Node, _ selected: Binding<Color>?) {
        self.host = host
        self.n = n
        self.selected = selected
      }
      func colorPickerViewController(
        _ picker: UIColorPickerViewController, didSelect color: UIColor, continuously: Bool
      ) {
        let choice = Color(uiColor: color)
        last = choice.pickerValue(alpha: n.has("alpha"))
        if let selected {
          selected.wrappedValue = choice
          return
        }
        pending = continuously ? choice : nil
        host?.updateColor(n, choice, continuous: continuously)
      }
      func finish() {
        if let pending {
          host?.updateColor(n, pending)
          self.pending = nil
        }
      }
      func colorPickerViewControllerDidFinish(_ picker: UIColorPickerViewController) {
        finish()
        if selected == nil { host?.closeColor(n) }
      }
    }
    func makeCoordinator() -> Delegate { Delegate(host, n, selected) }
    func makeUIViewController(context: Context) -> UIColorPickerViewController {
      let picker = UIColorPickerViewController()
      picker.title = n.title
      picker.delegate = context.coordinator
      return picker
    }
    func updateUIViewController(_ picker: UIColorPickerViewController, context: Context) {
      let item = host.nodes[n.id] ?? n
      picker.supportsAlpha = item.has("alpha")
      let color = selected?.wrappedValue ?? host.pickerColor(item)
      let value = color.pickerValue(alpha: item.has("alpha"))
      if context.coordinator.last != value {
        context.coordinator.last = value
        picker.selectedColor = UIColor(color)
      }
    }
    static func dismantleUIViewController(
      _ picker: UIColorPickerViewController, coordinator: Delegate
    ) {
      picker.delegate = nil
      coordinator.finish()
    }
  }
#else
  // Let AppKit arbitrate ownership of its shared panel. Activating another
  // well deactivates this one without replacing the panel's delegate.
  struct PanelWell: NSViewRepresentable {
    let host: Host
    let n: Node
    final class Well: NSColorWell {
      weak var host: Host?
      var item: Node?
      var closing = false
      var observing = false
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, !observing, let item else { return }
        observing = true
        let panel = NSColorPanel.shared
        NotificationCenter.default.addObserver(
          self, selector: #selector(closed), name: NSWindow.willCloseNotification, object: panel)
        panel.showsAlpha = item.has("alpha")
        activate(true)
        panel.orderFront(nil)
      }
      @objc func changed() {
        guard let item, !closing else { return }
        host?.updateColor(item, Color(nsColor: color))
      }
      @objc func closed() {
        guard !closing, let item else { return }
        closing = true
        host?.closeColor(item)
      }
      override func deactivate() {
        let owned = isActive
        super.deactivate()
        if owned { closed() }
      }
    }
    func makeNSView(context: Context) -> Well {
      let well = Well()
      well.host = host
      well.item = n
      well.target = well
      well.action = #selector(Well.changed)
      well.color = NSColor(host.pickerColor(n))
      return well
    }
    func updateNSView(_ well: Well, context: Context) {
      well.item = n
      let color = host.pickerColor(n)
      if Color(nsColor: well.color).pickerValue(alpha: true) != color.pickerValue(alpha: true) {
        well.color = NSColor(color)
      }
    }
    static func dismantleNSView(_ well: Well, coordinator: ()) {
      NotificationCenter.default.removeObserver(well)
      well.closing = true
      if well.isActive {
        well.deactivate()
        NSColorPanel.shared.orderOut(nil)
      }
    }
  }
#endif
