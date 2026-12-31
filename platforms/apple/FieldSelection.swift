import SwiftUI

extension Node {
  var password: Bool {
    has("secure") || self["type"] == "password" || self["purpose"] == "password"
  }
  var readOnly: Bool { has("read-only") || has("readonly") }
  var submitKey: SubmitLabel {
    switch self["enter"] {
    case "go": return .go
    case "send": return .send
    case "next": return .next
    case "done": return .done
    case "search": return .search
    default: return self["purpose"] == "search" ? .search : .return
    }
  }
}

struct FieldSelection: Equatable {
  let id = UUID()
  let start: Int?
  let end: Int?
  init?(_ props: Object) {
    if let a = Int(props["from"] as? String ?? ""), let b = Int(props["to"] as? String ?? "") {
      start = min(a, b)
      end = max(a, b)
    } else {
      guard props["from"] == nil, props["to"] == nil,
        props["by"] == nil || props["by"] as? String == "all"
      else { return nil }
      start = nil
      end = nil
    }
  }
  func bounds(in text: String) -> Range<String.Index>? {
    guard let start, let end else { return text.startIndex..<text.endIndex }
    guard let range = Offsets(text).range(start, end) else { return nil }
    return Range(range, in: text)
  }
}

@available(iOS 18, macOS 15, *)
struct SelectableField: View {
  @EnvironmentObject var host: Host
  let n: Node
  @Binding var text: String
  @State private var selection: TextSelection?
  var body: some View {
    let pending = host.fieldSelections[n.id]
    TextField(n["placeholder"], text: $text, selection: $selection)
      .task(id: pending?.id) {
        guard let pending else { return }
        await Task.yield()
        guard !Task.isCancelled, host.fieldSelections[n.id] == pending else { return }
        host.fieldSelections[n.id] = nil
        if let bounds = pending.bounds(in: text) { selection = TextSelection(range: bounds) }
      }
  }
}
