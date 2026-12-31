import SwiftUI

struct FontChooser: View {
  @EnvironmentObject var host: Host
  let n: Node
  let changed: (FontChoice) -> Void
  @State private var choice: FontChoice
  #if os(iOS)
    @State private var choosing = false
  #else
    @State private var panel = FontPanel()
  #endif
  init(n: Node, initial: FontChoice? = nil, changed: @escaping (FontChoice) -> Void = { _ in }) {
    self.n = n
    self.changed = changed
    _choice = State(initialValue: initial ?? FontChoice(n))
  }
  var body: some View {
    VStack(spacing: 18) {
      if n.fontPart("preview") {
        Text(choice.name).font(choice.font(choice.size)).lineLimit(2).minimumScaleFactor(0.25)
          .frame(maxWidth: .infinity, maxHeight: 120)
      }
      if n.fontPart("size") {
        Stepper("\(Int(choice.size)) pt", value: $choice.size, in: 1...512)
      }
      if n.fontPart("style") {
        HStack {
          Toggle(isOn: $choice.bold) { Label("Bold", systemImage: "bold") }
          Toggle(isOn: $choice.italic) { Label("Italic", systemImage: "italic") }
        }.toggleStyle(.button).labelStyle(.iconOnly)
      }
      #if os(iOS)
        Button("Choose Font…") { choosing = true }
          .sheet(isPresented: $choosing) {
            SystemFonts(n: n) { font in
              choice.family = font.familyName
              if n.fontPart("style") {
                choice.bold = font.fontDescriptor.symbolicTraits.contains(.traitBold)
                choice.italic = font.fontDescriptor.symbolicTraits.contains(.traitItalic)
              }
              choosing = false
            }
          }
      #else
        Button("Choose Font…") { panel.open(choice, for: n) { choice = $0 } }
          .onDisappear { panel.close() }
      #endif
      if n.has("modal") {
        HStack {
          Button("Cancel", role: .cancel) { host.event(n, "close") }.keyboardShortcut(.cancelAction)
          Spacer()
          Button("Choose") { choice.send(to: n, via: host) }.keyboardShortcut(.defaultAction)
        }
      } else if n.kind == "font-well" {
        Button("Done") { host.requestedFont = nil }
      }
    }.padding()
      .onChange(of: choice) { _, next in
        if !n.has("modal") {
          next.send(to: n, via: host)
          changed(next)
        }
      }
  }
}

#if os(iOS)
  struct SystemFonts: UIViewControllerRepresentable {
    let n: Node
    let select: (UIFont) -> Void
    final class Delegate: NSObject, UIFontPickerViewControllerDelegate {
      let select: (UIFont) -> Void
      init(_ select: @escaping (UIFont) -> Void) { self.select = select }
      func fontPickerViewControllerDidPickFont(_ picker: UIFontPickerViewController) {
        if let descriptor = picker.selectedFontDescriptor {
          select(UIFont(descriptor: descriptor, size: 0))
        }
      }
      func fontPickerViewControllerDidCancel(_ picker: UIFontPickerViewController) {
        picker.dismiss(animated: true)
      }
    }
    func makeCoordinator() -> Delegate { Delegate(select) }
    func makeUIViewController(context: Context) -> UIFontPickerViewController {
      let config = UIFontPickerViewController.Configuration()
      config.includeFaces = n.fontPart("style")
      if n["category"] == "monospace" { config.filteredTraits = .traitMonoSpace }
      let picker = UIFontPickerViewController(configuration: config)
      picker.delegate = context.coordinator
      return picker
    }
    func updateUIViewController(_ picker: UIFontPickerViewController, context: Context) {}
  }
#else
  struct FloatingFont: View {
    @EnvironmentObject var host: Host
    let n: Node
    var initial: FontChoice? = nil
    var changed: (FontChoice) -> Void = { _ in }
    @State private var panel = FontPanel()
    var body: some View {
      Color.clear.frame(width: 0, height: 0)
        .onAppear { [host] in
          panel.dismiss = { [weak host] in
            if n.kind == "font-dialog" {
              host?.event(n, "close")
            } else if host?.requestedFont == n.id {
              host?.requestedFont = nil
            }
          }
          panel.open(initial ?? FontChoice(n), for: n) { [weak host] value in
            guard let host else { return }
            value.send(to: n, via: host)
            changed(value)
          }
        }
        .onDisappear { panel.close() }
    }
  }
  @MainActor final class FontPanel: NSObject {
    private static weak var owner: FontPanel?
    var dismiss: (() -> Void)?
    var select: ((FontChoice) -> Void)?
    var font = NSFont.systemFont(ofSize: 14)
    weak var previous: AnyObject?
    func open(_ choice: FontChoice, for n: Node, _ update: @escaping (FontChoice) -> Void) {
      if let prior = Self.owner, prior !== self { prior.closed() }
      Self.owner = self
      select = { value in
        if n["category"] == "monospace", let font = NSFont(name: value.family, size: value.size),
          !font.isFixedPitch
        {
          return
        }
        update(value)
      }
      let manager = NSFontManager.shared
      font =
        choice.family == "monospace"
        ? NSFont.monospacedSystemFont(ofSize: choice.size, weight: .regular)
        : NSFont(name: choice.family, size: choice.size) ?? NSFont.systemFont(ofSize: choice.size)
      if choice.bold { font = manager.convert(font, toHaveTrait: .boldFontMask) }
      if choice.italic { font = manager.convert(font, toHaveTrait: .italicFontMask) }
      if manager.target !== self { previous = manager.target as AnyObject? }
      manager.target = self
      manager.setSelectedFont(font, isMultiple: false)
      if let panel = manager.fontPanel(true) {
        NotificationCenter.default.removeObserver(
          self, name: NSWindow.willCloseNotification, object: panel)
        NotificationCenter.default.addObserver(
          self, selector: #selector(closed), name: NSWindow.willCloseNotification, object: panel)
      }
      manager.orderFrontFontPanel(nil)
    }
    @objc func changeFont(_ manager: NSFontManager) {
      font = manager.convert(font)
      let traits = manager.traits(of: font)
      select?(
        FontChoice(
          family: font.familyName ?? font.fontName, size: font.pointSize,
          bold: traits.contains(.boldFontMask), italic: traits.contains(.italicFontMask)))
    }
    @objc func closed() {
      let action = dismiss
      close()
      action?()
    }
    func close() {
      NotificationCenter.default.removeObserver(self)
      let manager = NSFontManager.shared
      if manager.target === self {
        manager.fontPanel(false)?.orderOut(nil)
        manager.target = previous
      }
      if Self.owner === self { Self.owner = nil }
      select = nil
      dismiss = nil
    }
  }
#endif
