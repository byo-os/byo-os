import SwiftUI

struct FontChoice: Equatable {
  var family: String
  var size: CGFloat
  var bold: Bool
  var italic: Bool
  init(family: String, size: CGFloat, bold: Bool, italic: Bool) {
    self.family = family
    self.size = min(512, max(1, size))
    self.bold = bold
    self.italic = italic
  }
  init(_ n: Node) {
    family = n["family"]
    if family.isEmpty && n["category"] == "monospace" { family = "monospace" }
    size = min(512, max(1, n.number("size", 14)))
    bold = n.number("weight", 400) >= 600
    italic = n.has("italic")
  }
  var name: String {
    family.isEmpty ? "System" : family == "monospace" ? "Monospaced" : family
  }
  func font(_ points: CGFloat) -> Font {
    let base: Font =
      family.isEmpty
      ? .system(size: points)
      : family == "monospace"
        ? .system(size: points, design: .monospaced) : .custom(family, size: points)
    let weighted = bold ? base.bold() : base
    return italic ? weighted.italic() : weighted
  }
  @MainActor func send(to node: Node, via host: Host) {
    guard !node.has("disabled") else { return }
    let action = node.has("modal") ? "select" : "change"
    let weight = bold ? 700 : 400
    if node.kind == "font-dialog" {
      host.control(node, 22, json([action, family, Double(size), weight, italic] as [Any]))
    } else {
      var fields: Object = ["family": family]
      if node.fontPart("size") { fields["size"] = String(Int(size.rounded())) }
      if node.fontPart("style") {
        fields["weight"] = String(weight)
        if italic { fields["italic"] = true }
        fields["style"] = bold ? (italic ? "Bold Italic" : "Bold") : (italic ? "Italic" : "Regular")
      }
      host.event(node, action, fields)
    }
  }
}

extension Node {
  func fontPart(_ part: String) -> Bool {
    props["parts"] == nil || self["parts"].split(separator: " ").contains(Substring(part))
  }
  var floatingFont: Bool {
    #if os(macOS)
      kind == "font-dialog" && !has("modal")
    #else
      false
    #endif
  }
}

struct FontWell: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var chosen: FontChoice?
  @FocusState private var focused: Bool
  var body: some View {
    let choice = chosen ?? FontChoice(n)
    Button {
      host.requestedFont = host.requestedFont == n.id ? nil : n.id
    } label: {
      HStack {
        Text(choice.name).font(choice.font(14)).lineLimit(1)
        if n.fontPart("size") {
          Text(choice.size.formatted()).foregroundStyle(.secondary)
        }
      }
    }
    .accessibilityLabel(n.title)
    .accessibilityValue(choice.name + " " + choice.size.formatted())
    .focused($focused)
    .onChange(of: host.focused, initial: true) { _, id in if id == n.id { focused = true } }
    .onChange(of: FontChoice(n)) { _, value in chosen = value }
    #if os(iOS)
      .sheet(
        isPresented: Binding(
          get: { host.requestedFont == n.id }, set: { if !$0 { host.requestedFont = nil } })
      ) {
        FontChooser(n: n, initial: choice) { chosen = $0 }
        .presentationDetents([.medium, .large])
      }
    #else
      .background {
        if host.requestedFont == n.id {
          FloatingFont(n: n, initial: choice) { chosen = $0 }
        }
      }
    #endif
  }
}
