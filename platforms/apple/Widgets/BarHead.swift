// The button to go back and the title of a toolbar that isn't one of the system

import SwiftUI

struct BarHead: View {
  let item: Item
  let widget: Widget
  /// How far the row was from both ends before there was something at its start
  @State private var around: [CGFloat]?
  @State private var width: CGFloat = 0
  @State private var button: CGFloat = 0

  private static let back = Widget(
    name: "button",
    props: [
      "toolbar": "", "icon": "sf:chevron.backward",
      "label": NSLocalizedString("Back", comment: ""),
    ])
  private static let gap: CGFloat = 8

  private var title: String { widget.text("title") }
  private var hasHead: Bool { widget.has("back") || !title.isEmpty }

  var body: some View {
    if hasHead {
      HStack(spacing: BarHead.gap) {
        if widget.has("back") {
          BubbleButton(widget: BarHead.back, press: { Act(item: item).goBack() })
            .onGeometryChange(for: CGFloat.self) { (proxy: GeometryProxy) -> CGFloat in
              proxy.size.width
            } action: { (new: CGFloat) in
              button = new
              makeRoom()
            }
        }
        if !title.isEmpty {
          Text(verbatim: title).font(.headline).lineLimit(1).accessibilityAddTraits(.isHeader)
        }
      }
      .fixedSize()
      .onGeometryChange(for: CGFloat.self) { (proxy: GeometryProxy) -> CGFloat in
        proxy.size.width
      } action: { (new: CGFloat) in
        width = new
        makeRoom()
      }
      .padding(.leading, around?.first ?? item.children.first?.rect.minX ?? 0)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
      .onChange(of: item.rect) { makeRoom() }
      .onDisappear {
        item.ownButton = nil
        item.children.first?.put(nil)
      }
    } else {
      Color.clear.allowsHitTesting(false).accessibilityHidden(true)
    }
  }

  /// What the app has in it begins after that.
  private func makeRoom() {
    guard let row = item.children.first, item.rect.width > 0 else { return }
    let ends: [CGFloat] = around ?? [row.rect.minX, item.rect.width - row.rect.maxX]
    around = ends
    let isBack: Bool = widget.has("back")
    item.ownButton =
      isBack ? CGRect(x: ends[0], y: 0, width: button, height: item.rect.height) : nil
    let start: CGFloat = ends[0] + width + BarHead.gap
    row.put(
      Placed(
        x: Double(start), y: Double(row.rect.minY),
        width: Double(max(0, item.rect.width - start - ends[1])), height: Double(row.rect.height)))
  }
}
