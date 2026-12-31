import SwiftUI
import UserNotifications

// The same BYO id can be reused by a different app or a replacement.
// Give each presentation its own identity, including callbacks from the OS.
@MainActor final class Notice: Identifiable {
  nonisolated let id = UUID()
  weak var host: Host?
  let key: String
  var banner = false
  var delivery: Task<Void, Never>?
  var expiry: Task<Void, Never>?
  var systemID: String?
  init(_ node: Node, host: Host) {
    self.key = node.id
    self.host = host
  }
  var node: Node? { host?.nodes[key] }
  var actions: [Node] {
    guard let host, let node else { return [] }
    return host.children(node).filter { $0.kind == "action" && !$0.has("disabled") }
  }
  var title: String {
    guard let node else { return "" }
    return node["summary"].isEmpty ? node.title : node["summary"]
  }
  var source: String {
    if let node, !node["app"].isEmpty { return node["app"] }
    return applicationTitle(host?.name ?? "")
  }
  var timeout: Double {
    guard let node else { return 0 }
    return max(0, min(86_400_000, node.number("timeout", node["urgency"] == "critical" ? 0 : 6000)))
  }
  func present() {
    guard let node else { return }
    if NoticeService.shared.quiet && node["urgency"] != "critical" {
      if node.has("transient") { close("expired") }
      return
    }
    // Live progress belongs in the app. Posting an OS request for every
    // progress patch would announce one job over and over.
    if NoticeService.shared.enabled && node.props["progress"] == nil {
      delivery = Task { [weak self] in
        guard let self else { return }
        if !(await NoticeService.shared.post(self)), !Task.isCancelled {
          self.showBanner()
        }
      }
    } else {
      showBanner()
    }
  }
  func showBanner() {
    guard let host, host.notices.contains(where: { $0 === self }) else { return }
    banner = true
    timer(true)
    host.objectWillChange.send()
  }
  func timer(_ running: Bool) {
    expiry?.cancel()
    guard running, timeout > 0 else { return }
    let milliseconds = Int(timeout)
    expiry = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(milliseconds)) } catch { return }
      guard let self else { return }
      if node?.has("transient") == true {
        close("expired")
      } else {
        banner = false
        host?.objectWillChange.send()
      }
    }
  }
  func withdraw() {
    delivery?.cancel()
    expiry?.cancel()
    if let systemID {
      NoticeService.shared.remove(systemID)
      self.systemID = nil
    }
    host?.notices.removeAll { $0 === self }
  }
  func close(_ reason: String = "dismissed") {
    guard let host, let node, host.notices.contains(where: { $0 === self }) else { return }
    withdraw()
    host.event(node, "close", ["reason": reason])
  }
  func activate(_ action: String? = nil) {
    guard let host, let node, host.notices.contains(where: { $0 === self }) else { return }
    if let action {
      guard let target = actions.first(where: { $0.id == action }) else { return }
      host.event(target, "activate")
    } else if node.has("default") {
      host.event(node, "activate")
    }
    host.showNotices = false
    host.launch?(host.name)
    banner = false
    timer(false)
    if node.has("transient") { withdraw() }
    host.objectWillChange.send()
  }
  deinit {
    delivery?.cancel()
    expiry?.cancel()
    if let systemID { Task { @MainActor in NoticeService.shared.remove(systemID) } }
  }
}

@MainActor extension Host {
  func reconcileNotices(_ announced: [String], removed: [String], updates: [Node]) {
    for notice in notices
    where removed.contains(notice.key) || announced.contains(notice.key)
      || notice.node?.kind != "notification" || notice.node?.hidden == true
    {
      notice.withdraw()
    }
    for notice in notices where updates.contains(where: { $0.id == notice.key }) {
      if let id = notice.systemID {
        // UNUserNotificationCenter has no silent edit of a delivered banner.
        // Remove stale OS content and keep the latest text in the inbox.
        NoticeService.shared.remove(id)
        notice.systemID = nil
      }
    }
    for key in announced {
      guard let node = nodes[key], node.kind == "notification", !node.hidden else { continue }
      notices.first(where: { $0.key == key })?.withdraw()
      let item = Notice(node, host: self)
      notices.insert(item, at: 0)
      item.present()
    }
  }
}

@MainActor final class NoticeService: NSObject, ObservableObject, UNUserNotificationCenterDelegate {
  static let shared = NoticeService()
  var quiet = false
  @Published var enabled = sessionDefaults?.bool(forKey: "deliverNotices") == true
  @Published var denied = false
  private let routes = NSMapTable<NSString, Notice>.strongToWeakObjects()
  private var categories: [String: UNNotificationCategory] = [:]
  private var center: UNUserNotificationCenter { UNUserNotificationCenter.current() }
  func enable(_ desired: Bool) async {
    guard sessionDefaults != nil else { return }
    denied = false
    if desired {
      let allowed = try? await center.requestAuthorization(options: [.alert])
      denied = allowed != true
    }
    enabled = desired && !denied
    sessionDefaults?.set(enabled, forKey: "deliverNotices")
    if !enabled {
      for id in Array(categories.keys) { remove(id) }
    }
  }
  func post(_ item: Notice) async -> Bool {
    guard enabled, sessionDefaults != nil else { return false }
    center.delegate = self
    let settings = await center.notificationSettings()
    guard !Task.isCancelled, enabled, settings.authorizationStatus == .authorized,
      settings.alertSetting == .enabled, let node = item.node
    else { return false }
    let id = item.id.uuidString
    let content = UNMutableNotificationContent()
    content.title = item.title
    content.subtitle = item.source
    content.body = node["body"]
    if node["urgency"] == "low" { content.interruptionLevel = .passive }
    let actions = item.actions.prefix(4).map {
      UNNotificationAction(identifier: $0.id, title: $0.title, options: [.foreground])
    }
    categories[id] = UNNotificationCategory(
      identifier: id, actions: actions, intentIdentifiers: [], options: [.customDismissAction])
    center.setNotificationCategories(Set(categories.values))
    content.categoryIdentifier = id
    routes.setObject(item, forKey: id as NSString)
    item.systemID = id
    do {
      try await center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
      guard !Task.isCancelled, item.systemID == id else {
        remove(id)
        return true
      }
      if node.has("transient") { item.timer(true) }
      return true
    } catch {
      remove(id)
      item.systemID = nil
      return false
    }
  }
  func remove(_ id: String) {
    routes.removeObject(forKey: id as NSString)
    categories[id] = nil
    center.removePendingNotificationRequests(withIdentifiers: [id])
    center.removeDeliveredNotifications(withIdentifiers: [id])
    center.setNotificationCategories(Set(categories.values))
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions {
    [.banner, .list]
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    let id = response.notification.request.identifier
    let action = response.actionIdentifier
    await MainActor.run {
      guard let item = routes.object(forKey: id as NSString) else { return }
      remove(id)
      item.systemID = nil
      switch action {
      case UNNotificationDismissActionIdentifier: item.close()
      case UNNotificationDefaultActionIdentifier: item.activate()
      default: item.activate(action)
      }
    }
  }
}

private struct NoticeBody: View {
  @ObservedObject var host: Host
  let item: Notice
  var body: some View {
    if let node = item.node {
      VStack(alignment: .leading, spacing: 8) {
        HStack(alignment: .top) {
          if let image = host.images.get(node) {
            Image(decorative: image, scale: 1).resizable().scaledToFit().frame(
              width: 36, height: 36)
          } else if case .emoji(let value) = node.iconChoice {
            Text(verbatim: value).font(.title2)
          } else {
            Image(
              systemName: node.symbol
                ?? (node["urgency"] == "critical" ? "exclamationmark.triangle.fill" : "bell.fill")
            )
            .foregroundStyle(.tint).font(.title3)
          }
          let message = VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: item.source).font(.caption).foregroundStyle(.secondary)
            Text(verbatim: item.title).font(.headline)
            if !node["body"].isEmpty { Text(verbatim: node["body"]).font(.subheadline) }
          }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
          if node.has("default") {
            Button {
              item.activate()
            } label: {
              message
            }.buttonStyle(.plain)
          } else {
            message
          }
          Button("Dismiss", systemImage: "xmark.circle.fill") { item.close() }
            .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
        }
        if node.props["progress"] != nil {
          ProgressView(value: min(100, max(0, node.number("progress"))), total: 100)
        }
        if !item.actions.isEmpty {
          ViewThatFits(in: .horizontal) {
            HStack { buttons }.fixedSize(horizontal: true, vertical: false)
            VStack(alignment: .leading) { buttons }
          }.buttonStyle(.bordered)
        }
      }
    }
  }
  var buttons: some View {
    ForEach(item.actions) { action in
      Button {
        item.activate(action.id)
      } label: {
        Text(verbatim: action.title)
      }
    }
  }
}

struct NoticeBanner: View {
  @ObservedObject var host: Host
  @ViewBuilder func panel(_ item: Notice) -> some View {
    let view = NoticeBody(host: host, item: item).lineLimit(4).padding().frame(maxWidth: 420)
    #if os(macOS)
      view.background(.background, in: RoundedRectangle(cornerRadius: 16))
        .shadow(color: .black.opacity(0.16), radius: 12, y: 3)
    #else
      if #available(iOS 26, *) {
        view.glassEffect(.regular, in: .rect(cornerRadius: 22))
      } else {
        view.background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
      }
    #endif
  }
  var body: some View {
    if let item = host.notices.first(where: { $0.banner }), !host.showNotices {
      panel(item).padding(12).onHover { inside in item.timer(!inside) }
        .id(item.id)
    }
  }
}

struct NoticeHistory: View {
  @ObservedObject var host: Host
  @ObservedObject private var service = NoticeService.shared
  @Environment(\.dismiss) var dismiss
  var body: some View {
    NavigationStack {
      List {
        Section {
          Toggle(
            "System Notifications",
            isOn: Binding(
              get: { service.enabled },
              set: { value in
                Task { await service.enable(value) }
              }))
          if service.denied {
            Text("Allow notifications in System Settings to receive system alerts.")
              .foregroundStyle(.secondary)
          }
        }
        if host.notices.isEmpty {
          ContentUnavailableView("No Notifications", systemImage: "bell")
        } else {
          ForEach(host.notices) { item in NoticeBody(host: host, item: item) }
        }
      }.navigationTitle("Notifications")
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
    }
    #if os(macOS)
      .frame(minWidth: 400, minHeight: 360)
    #endif
  }
}
