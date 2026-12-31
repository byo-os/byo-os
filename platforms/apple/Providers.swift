import Combine
import Foundation

/// Controllers share only the explicit provider for their domain. Two
/// calendar windows may both have request 1 pending at the same time.
@MainActor final class Provider {
  static var running: [String: Provider] = [:]
  /// What a service has is something else now. The object is its name.
  static let changed = Notification.Name("BYOProviderChanged")
  static func disconnect(_ channel: Channel) {
    for provider in running.values {
      for (id, current) in provider.clients where current === channel {
        provider.clients[id] = nil
        if provider.isSettings { provider.route(id, Data()) }
      }
    }
  }
  static func startSettings() {
    if running["settings"] == nil { running["settings"] = Provider("settings") }
  }
  static func settings(_ app: Host, _ frame: String) {
    guard let channel = app.channel, !app.name.isEmpty else { return }
    startSettings()
    let provider = running["settings"]!
    let id: UInt32
    if let existing = provider.clients.first(where: { $0.value === channel }) {
      id = existing.key
    } else {
      provider.next += 1
      id = provider.next
      provider.clients[id] = channel
    }
    provider.route(id, Data(frame.utf8), app: app.name)
  }
  private static let shipped = Bundle.main.object(forInfoDictionaryKey: "BYOServices") as? [String]
  /// Whether the bundle has this service. The snapshot tool has all of them.
  static func ships(_ domain: String) -> Bool { shipped?.contains(domain) ?? true }
  /// An app that observes what a service has, such as calendars, gets that
  /// service. The Rust side knows which kinds of objects belong to which.
  static func connect(_ app: Host, to domain: String) {
    guard app.channel != nil, !app.name.isEmpty, app.receive == nil else { return }
    if running[domain] == nil { running[domain] = Provider(domain) }
    let provider = running[domain]!
    provider.next += 1
    let id = provider.next
    provider.clients[id] = app.channel
    app.forward = { [weak provider] data in provider?.route(id, data) }
    provider.route(id, Data())
  }
  let daemon = Host()
  var clients: [UInt32: Channel] = [:]
  var next: UInt32 = 0

  var offers: [String: (token: UInt64, forms: [String: String])] = [:]
  var historyKeys: Set<String> = []
  var historyValues: [String: String] = [:]
  var historyReady: Bool {
    !historyKeys.isEmpty && historyKeys.isSubset(of: historyValues.keys)
  }
  var offerBytes = 0
  var copyNumber: UInt64 = 0
  var restoreVersion: Int?
  /// What this service has put on the pasteboard, such as a password
  private var copiedVersion: Int?
  var watcher: AnyCancellable?
  let isSettings: Bool
  init(_ domain: String) {
    isSettings = domain == "settings"
    daemon.receive = { [weak self] data in self?.route(0, data) }
    daemon.start("service-" + domain)
    if domain == "clipboard" {
      route(.max, Data())
      watchPasteboard()
    }
    if isSettings {
      let frame =
        "\u{1b}_B+setting native-notifications-quiet domain=panel key=do-not-disturb default=false +setting native-speech-voice domain=speech key=voice default=auto +setting native-speech-rate domain=speech key=rate default=1 +setting native-speech-controls domain=speech key=controls default=true\n\u{1b}\\"
      daemon.channel?.write(Data(frame.utf8))
      #if os(iOS)
        daemon.channel?.write(
          Data(
            "\u{1b}_B+setting native-navigation-tabs domain=sidebars key=navigation-tabs default=\"\"\n\u{1b}\\"
              .utf8))
      #endif
      let browser =
        "\u{1b}_B+setting native-browser-start domain=browser key=start default=new-tab +setting native-browser-start-page domain=browser key=start-page default=\"\" +setting native-browser-search domain=browser key=search default=DuckDuckGo\n\u{1b}\\"
      daemon.channel?.write(Data(browser.utf8))
    }
  }
  func route(_ id: UInt32, _ data: Data, app: String = "", offered: [String: String]? = nil) {
    guard let channel = daemon.channel else { return }
    let transfers: [Object] = data.withUnsafeBytes { raw in
      guard
        let p = apple_relay(
          channel.session, id, isSettings ? app : nil, raw.bindMemory(to: UInt8.self).baseAddress,
          data.count),
        let result = try? JSONSerialization.jsonObject(with: Data(bytes: p, count: strlen(p)))
          as? [Object]
      else { return [] }
      return result
    }
    for transfer in transfers {
      if id == 0, let tasks = transfer["tasks"] as? String {
        daemon.applyLocal(Data(tasks.utf8))
        continue
      }
      if daemon.name == "service-clipboard" && transfer["client"] == nil {
        if let frame = transfer["settings"] as? String {
          historyKeys.formUnion(transfer["subscriptions"] as? [String] ?? [])
          Provider.settings(daemon, frame)
        } else {
          handleClipboard(transfer, offered: offered)
        }
        continue
      }
      if let copied = transfer["copied"] as? Object, let text = copied["text"] as? String {
        NativeClipboard.write(text, secret: copied["secret"] as? Bool == true)
        copiedVersion = NativeClipboard.version
        continue
      }
      if transfer["forget"] as? Bool == true {
        // Only if nobody has copied something else since then
        if let copiedVersion, copiedVersion == NativeClipboard.version { NativeClipboard.clear() }
        copiedVersion = nil
        continue
      }
      if let quiet = transfer["quiet"] as? Bool {
        NoticeService.shared.quiet = quiet
        continue
      }
      #if os(iOS)
        if let tabs = transfer["navigationTabs"] as? String {
          SidebarPreference.shared.value = tabs
          continue
        }
      #endif
      if let browser = transfer["browser"] as? [String: String] {
        BrowserPreferences.shared.update(browser)
        continue
      }
      if let speech = transfer["speech"] as? Object {
        SpokenText.shared.configure(speech)
        continue
      }
      if let look = transfer["appearance"] as? Object {
        NativeAppearance.shared.update(look)
        continue
      }
      guard let to = transfer["client"] as? UInt32, let frame = transfer["frame"] as? String else {
        continue
      }
      let bytes = Data(frame.utf8)
      if to == 0 {
        channel.write(bytes)
      } else if to == UInt32.max {
        for client in clients.values { client.write(bytes) }
        NotificationCenter.default.post(name: Provider.changed, object: daemon.name)
      } else {
        clients[to]?.write(bytes)
        if isSettings, let clipboard = Provider.running["clipboard"],
          let destination = clients[to], destination === clipboard.daemon.channel,
          let key = transfer["setting"] as? String
        {
          clipboard.historyValues[key] = transfer["value"] as? String ?? ""
          if key == "set-paused" && clipboard.historyValues[key] == "true"
            || key == "set-history" && clipboard.historyValues[key] == "false"
          {
            clipboard.offers.removeAll()
            clipboard.offerBytes = 0
          }
        }
      }
    }
  }
}
