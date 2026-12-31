import SwiftUI

@MainActor final class Activity: Identifiable {
  nonisolated let id = UUID()
  weak var owner: Host?
  var node: Node
  private var sample = ProcessInfo.processInfo.systemUptime
  private var rate: Double?
  private var expiry: Task<Void, Never>?

  init(_ node: Node, _ owner: Host) {
    self.node = node
    self.owner = owner
    update(node)
  }

  var state: String { node["state"] }
  var finished: Bool { state == "done" || state == "failed" }
  var source: String {
    let key = node["app-id"]
    return applicationTitle(
      key.hasPrefix("byo-") ? String(key.dropFirst(4)) : (key.isEmpty ? owner?.name ?? "" : key))
  }
  var title: String { node["title"].isEmpty ? source : node["title"] }
  var done: Double? { Double(node["done"]).flatMap { $0.isFinite && $0 >= 0 ? $0 : nil } }
  var total: Double? { Double(node["total"]).flatMap { $0.isFinite && $0 > 0 ? $0 : nil } }
  var fraction: Double? {
    if state == "done" { return 1 }
    if let done, let total { return min(1, done / total) }
    guard let percent = Double(node["progress"]), percent.isFinite, percent >= 0 else { return nil }
    return min(1, percent / 100)
  }
  var running: Bool { state.isEmpty || state == "running" }
  var actions: [String] {
    var result = node.has("default") ? ["activate"] : []
    if finished { return result + ["close"] }
    let flags = node["can"].split(separator: " ")
    if flags.contains("pause") && (running || state == "paused") {
      result.append(state == "paused" ? "resume" : "pause")
    }
    if flags.contains("cancel") { result.append("cancel") }
    return result
  }
  func update(_ next: Node) {
    let old = done
    let measuring = running && node["unit"] == next["unit"]
    node = next
    let now = ProcessInfo.processInfo.systemUptime
    if !measuring || !running || done != old {
      if measuring, running, let old, let done, done > old, now > sample {
        rate = (done - old) / (now - sample)
      } else {
        rate = nil
      }
      sample = now
    }
    if state == "done" {
      if expiry == nil {
        expiry = Task { [weak self] in
          do { try await Task.sleep(for: .seconds(4)) } catch { return }
          self?.perform("close")
        }
      }
    } else {
      expiry?.cancel()
      expiry = nil
    }
  }

  var detail: String {
    func bytes(_ count: Double) -> String {
      ByteCountFormatter.string(
        fromByteCount: Int64(clamping: UInt64(min(count, Double(Int64.max)))), countStyle: .file)
    }
    var fields: [String] = []
    switch state {
    case "done": return "Completed"
    case "paused": fields.append("Paused")
    case "waiting": fields.append("Waiting")
    case "failed": return "Failed"
    default: break
    }
    if let done, let total {
      if node["unit"] == "bytes" {
        fields.append("\(bytes(done)) of \(bytes(total))")
        if let rate { fields.append("\(bytes(rate))/s") }
      } else {
        fields.append("\(done.formatted()) of \(total.formatted()) " + node["unit"])
      }
    } else if let fraction {
      fields.append(fraction.formatted(.percent))
    }
    let remaining = rate.flatMap { r in total.flatMap { t in done.map { (t - $0) / r } } }
    if running, let seconds = Double(node["eta"]) ?? remaining, seconds > 0, seconds < 315_360_000 {
      let format = DateComponentsFormatter()
      format.unitsStyle = .abbreviated
      format.maximumUnitCount = 2
      format.allowedUnits = [.day, .hour, .minute, .second]
      if let duration = format.string(from: seconds.rounded(.up)) {
        fields.append(duration + " remaining")
      }
    }
    return fields.joined(separator: " · ")
  }
  func perform(_ action: String) {
    let center = Activities.shared
    guard let owner, center.items.contains(where: { $0 === self }), actions.contains(action),
      owner.nodes[node.id]?.kind == "task"
    else { return }
    if action == "activate" { owner.launch?(owner.name) }
    owner.event(node, action)
    if action == "close" { center.remove(self) }
  }
}

@MainActor final class Activities: ObservableObject {
  static let shared = Activities()
  #if targetEnvironment(simulator)
    var panelSize = CGSize.zero
  #endif
  @Published private(set) var items: [Activity] = []
  private var cleanup: Task<Void, Never>?
  func remove(_ item: Activity) { items.removeAll { $0 === item } }
  func disconnect(_ host: Host) {
    if items.contains(where: { $0.owner === host }) { items.removeAll { $0.owner === host } }
  }
  func apply(_ host: Host, _ removed: [String], _ updates: [Node]) {
    let tasks = updates.filter { $0.kind == "task" }
    guard !tasks.isEmpty || !items.isEmpty else { return }
    var next = items.filter { item in
      item.owner != nil
        && (item.owner !== host
          || (!removed.contains(item.node.id) && host.nodes[item.node.id]?.kind == "task"))
    }
    guard !tasks.isEmpty || next.count != items.count else { return }
    for node in tasks {
      if let item = next.first(where: { $0.owner === host && $0.node.id == node.id }) {
        item.update(node)
      } else {
        next.append(Activity(node, host))
      }
    }
    items = next
    if cleanup == nil && !items.isEmpty {
      cleanup = Task {
        while !items.isEmpty {
          try? await Task.sleep(for: .seconds(2))
          if items.contains(where: { $0.owner == nil }) { items.removeAll { $0.owner == nil } }
        }
        cleanup = nil
      }
    }
  }
}

struct ActivityPanel: View {
  let compact: Bool
  @ObservedObject var center = Activities.shared
  @Environment(\.dismiss) var dismiss
  var body: some View {
    NavigationStack {
      List(center.items) { item in
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            VStack(alignment: .leading) {
              Text(item.title).font(.headline)
              if !item.node["status"].isEmpty {
                Text(item.node["status"]).foregroundStyle(.secondary)
              }
            }
            Spacer()
            ForEach(item.actions, id: \.self) { action in
              let symbol =
                [
                  "activate": "arrow.up.forward.app", "cancel": "xmark.circle",
                  "pause": "pause.circle", "resume": "play.circle", "close": "xmark.circle",
                ][action] ?? "ellipsis.circle"
              Button(action.capitalized, systemImage: symbol) {
                if action == "activate" { dismiss() }
                item.perform(action)
              }.labelStyle(.iconOnly).buttonStyle(.borderless).help(action.capitalized)
            }
          }
          if !item.finished {
            ProgressView(value: item.fraction).progressViewStyle(.linear).accessibilityLabel(
              item.title)
          }
          if !item.detail.isEmpty { Text(item.detail).font(.caption).foregroundStyle(.secondary) }
        }.padding(.vertical, 6)
      }
      .navigationTitle("Background Tasks")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
      #endif
    }
    .frame(
      width: compact ? nil : 380,
      height: compact ? nil : min(450, CGFloat(center.items.count) * 110 + 66)
    )
    #if targetEnvironment(simulator)
      .background(
        GeometryReader { proxy in
          Color.clear.onAppear { center.panelSize = proxy.size }.onChange(of: proxy.size) {
            center.panelSize = proxy.size
          }
        })
    #endif
    #if os(iOS)
      .presentationBackground(Color(uiColor: .systemGroupedBackground))
      .presentationDetents([.medium, .large])
    #endif
  }
}
