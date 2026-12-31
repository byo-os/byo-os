import Charts
import SwiftUI

private struct ShareSlice: Identifiable {
  let id: String
  let value: Double
  let color: Color
  let label: String
  init?(_ line: Substring) {
    let fields = line.split(separator: " ", maxSplits: 2)
    guard fields.count >= 2, let eq = fields[0].firstIndex(of: "="),
      let amount = Double(fields[0][fields[0].index(after: eq)...]), amount.isFinite, amount >= 0
    else { return nil }
    id = String(fields[0][..<eq])
    value = amount
    label = fields.count == 3 ? String(fields[2]) : id
    let colors: [String: Color] = [
      "blue": .blue, "green": .green, "orange": .orange, "purple": .purple, "pink": .pink,
      "yellow": .yellow, "teal": .teal, "red": .red, "gray": .gray,
    ]
    color = colors[String(fields[1])] ?? .accentColor
  }
}

struct Shares: View {
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    let parts = n["options"].split(separator: "\n").compactMap(ShareSlice.init)
    let total = max(n.number("total"), parts.reduce(0) { $0 + $1.value }, 1)
    VStack(alignment: .leading, spacing: 6) {
      if n.has("label") || n.has("detail") {
        HStack {
          Text(n.title)
          Spacer()
          Text(n["detail"]).foregroundStyle(.secondary)
        }
      }
      Chart(parts) { part in
        BarMark(x: .value(part.label, part.value), y: .value("Group", ""), height: .ratio(1))
          .foregroundStyle(part.color.opacity(!n.has("value") || n["value"] == part.id ? 1 : 0.35))
      }.chartXAxis(.hidden).chartYAxis(.hidden).chartXScale(domain: 0...total)
        .frame(height: n["size"] == "lg" ? 22 : 12)
        .background(.quaternary).clipShape(Capsule())
        .chartXSelection(
          value: Binding<Double?>(
            get: { nil },
            set: { x in
              guard n.has("selectable"), let x else { return }
              var end = 0.0
              let selected =
                parts.first {
                  end += $0.value
                  return x <= end
                }?.id ?? ""
              host.event(n, "change", ["value": selected == n["value"] ? "" : selected])
            }))
      if n.has("legend") {
        ForEach(parts) { part in
          Label {
            Text(part.label)
          } icon: {
            Circle().fill(part.color).frame(width: 9, height: 9)
          }
        }
      }
    }
  }
}
