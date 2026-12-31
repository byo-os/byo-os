import SwiftUI

extension Node {
  var mixedCheck: Bool { kind == "checkbox" && self["checked"] == "mixed" }
}

extension Host {
  func checkBinding(_ field: Node) -> Binding<Bool> {
    // Read while SwiftUI is tracking the enclosing view. A platform
    // switch may evaluate its Binding getter outside that observation.
    let checked =
      field.property("checked") == nil
      ? field.live?.local == "true" : !field.mixedCheck && field.has("checked")
    return Binding {
      checked
    } set: { value in
      guard let current = self.nodes[field.id], current.kind == field.kind,
        !current.has("disabled")
      else { return }
      let next = current.mixedCheck || value
      if current.property("checked") == nil { current.live?.local = String(next) }
      self.control(current, 3, String(next))
    }
  }
}

struct CheckControl<Caption: View>: View {
  @EnvironmentObject var host: Host
  let field: Node
  @ViewBuilder let caption: () -> Caption

  #if os(iOS)
    // Standalone checklist controls share a row with the text they mark.
    // Keep the row action independent from the native toggle.
    private var checklistLabel: String? {
      guard field.kind == "checkbox", field.title.isEmpty else { return nil }
      var current = field
      while let parent = current.parent.flatMap({ host.nodes[$0] }) {
        if parent.kind == "list-item" {
          if !field.spokenTitle.isEmpty { return field.spokenTitle }
          func label(_ node: Node) -> String? {
            if node.kind == "text", node.title.contains(where: { $0.isLetter || $0.isNumber }) {
              return node.title
            }
            for id in node.children {
              if let child = host.nodes[id], host.visible(child), let text = label(child) {
                return text
              }
            }
            return nil
          }
          return label(parent)
        }
        guard ["view", "slot"].contains(parent.kind) else { break }
        current = parent
      }
      return nil
    }
  #endif
  var body: some View {
    let binding = host.checkBinding(field)
    Group {
      #if os(macOS)
        if field.kind == "checkbox" {
          // SwiftUI presents the native mixed state for disagreeing sources.
          // Only the writable source represents a protocol event.
          let sources = field.mixedCheck ? [binding, .constant(true)] : [binding]
          Toggle(sources: sources, isOn: \.self, label: caption).toggleStyle(.checkbox)
        } else {
          Toggle(isOn: binding, label: caption).toggleStyle(.switch)
        }
      #else
        // UISwitch is binary. Describe the partial group next to its switch.
        if let title = checklistLabel {
          let symbol =
            field.mixedCheck
            ? "minus.circle.fill" : (binding.wrappedValue ? "checkmark.circle.fill" : "circle")
          Toggle(isOn: binding) {
            Image(systemName: symbol).font(.title2)
              .foregroundStyle(
                binding.wrappedValue || field.mixedCheck ? Color.accentColor : Color.secondary
              )
              .frame(width: 44, height: 44).contentShape(Rectangle())
          }.toggleStyle(.button).buttonStyle(.plain).accessibilityLabel(Text(verbatim: title))
        } else if field.mixedCheck {
          Toggle(isOn: binding) {
            HStack {
              caption()
              Image(systemName: "minus.square").accessibilityHidden(true)
            }
          }.accessibilityValue("Mixed")
        } else {
          Toggle(isOn: binding, label: caption)
        }
      #endif
    }
    .disabled(field.has("disabled")).accessibilityIdentifier(field.id)
  }
}
