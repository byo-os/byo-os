// The rows of a list in a sidebar

import SwiftUI

struct SourceRow: Equatable {
  let item: Item
  let widget: Widget
  /// What the app has instead of the icon, and instead of the label
  let start: Item?
  let field: Item?
  /// What it has at the end
  let more: [Item]

  /// Those that there are to see. Reading all of it here has SwiftUI call again if anything of it changes.
  @MainActor static func all(in list: Item) -> [SourceRow] {
    list.children.compactMap { (item: Item) -> SourceRow? in
      guard let widget = item.look.widget, widget.name == "source-item" else { return nil }
      let start: Item? = item.children.first { $0.slot == "start" && !$0.children.isEmpty }
      let field: Item? = item.children.first { $0.slot == "label" && !$0.children.isEmpty }
      let more: [Item] = item.children.filter { $0.slot == nil && $0.hasContent }
      return SourceRow(item: item, widget: widget, start: start, field: field, more: more)
    }
  }

  static func == (a: SourceRow, b: SourceRow) -> Bool {
    a.item === b.item && a.widget == b.widget && a.start === b.start && a.field === b.field
      && a.more.count == b.more.count && zip(a.more, b.more).allSatisfy { $0 === $1 }
  }

  var isHeading: Bool { widget.has("heading") }
  /// Only some space between two groups
  var isGap: Bool { isHeading && widget.text("label").isEmpty && !widget.has("collapsible") }
  var isEditing: Bool { widget.has("editing") }
  var isSelected: Bool { widget.has("selected") && !isEditing }
  var level: Int { max(0, Int(widget.number("level") ?? 0)) }
}

/// Something in a row that stands out
struct BadgeView: View {
  let text: String

  var body: some View {
    Text(verbatim: text)
      .font(.caption.weight(.semibold))
      .monospacedDigit()
      .lineLimit(1)
      .foregroundStyle(Color.white)
      .padding(.horizontal, 6)
      .padding(.vertical, 1)
      .background(Color.accentColor, in: Capsule())
      .fixedSize()
  }
}
