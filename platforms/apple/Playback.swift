import AVKit
import Combine
import SwiftUI

// The controller owns the lifetime of a media-view. It may have no visible
// widget at all, and can receive commands in the same batch as its creation.
@MainActor final class Playback: ObservableObject {
  let player = AVPlayer()
  #if os(iOS)
    static let audioPlayers = NSHashTable<Playback>.weakObjects()
    let audioID = "player" + UUID().uuidString.replacingOccurrences(of: "-", with: "")
    var hasAudioItem: Bool { host != nil && player.currentItem != nil && failure == nil }
    var audioDescription: Object {
      let app = host?.name ?? ""
      // The public stream name does not reveal the path, URL, or track.
      return [
        "id": audioID, "name": applicationTitle(app), "volume": player.volume,
        "muted": player.isMuted, "app": catalog[app]?["StartupWMClass"] ?? app,
      ]
    }
  #endif
  private weak var host: Host?
  private var node: Node?
  private(set) var path = ""
  private(set) var speed: Float = 1
  private(set) var repeats = false
  private var observers: Set<AnyCancellable> = []
  private var itemObservers: Set<AnyCancellable> = []
  private var infoTask: Task<Void, Never>?
  private var previous: [String: String] = [:]
  private var metadata: [String: String] = [:]
  private var groups: [String: AVMediaSelectionGroup] = [:]
  private var tracks = ""
  private var pending: Double?
  private var seekVersion = 0
  private var wantsPlay = false
  private var ended = false
  private var savedAt: Double = 0
  @Published private(set) var state = "idle"
  @Published private(set) var failure: String?
  @Published private(set) var title = ""
  var position: Double {
    let current = player.currentTime().seconds
    return current.isFinite ? current : 0
  }
  var duration: Double? {
    guard let value = player.currentItem?.duration.seconds, value.isFinite else { return nil }
    return value
  }
  private var resumeKey: String? {
    guard node?.has("resume") == true, path.hasPrefix("/") else { return nil }
    return "media.resume." + path
  }
  private func savePosition() {
    guard let key = resumeKey, let length = duration, length > 0 else { return }
    savedAt = position
    if ended || position < 1 || position >= length - 1 {
      sessionDefaults?.removeObject(forKey: key)
    } else {
      sessionDefaults?.set(position, forKey: key)
    }
  }
  func close() {
    savePosition()
    observers.removeAll()
    resetItem()
    host = nil
    node = nil
  }
  private func resetItem() {
    infoTask?.cancel()
    itemObservers.removeAll()
    player.pause()
    player.replaceCurrentItem(with: nil)
    seekVersion += 1
    pending = nil
    ended = false
    failure = nil
    metadata = [:]
    groups = [:]
    tracks = ""
    previous = [:]
    savedAt = 0
  }
  func update(_ n: Node, host: Host) {
    let old = node
    let value = [n["path"], n["url"], n["src"]].first { !$0.isEmpty } ?? ""
    let changed = old == nil || value != path
    if changed {
      savePosition()
      resetItem()
    }
    node = n
    self.host = host
    if observers.isEmpty {
      #if os(iOS)
        Self.audioPlayers.add(self)
      #endif
      Timer.publish(every: 0.4, on: .main, in: .common).autoconnect().sink { [weak self] _ in
        self?.report(tick: true)
      }.store(in: &observers)
    }
    func different(_ key: String) -> Bool {
      old?[key] != n[key] || old?.has(key) != n.has(key)
    }
    if different("speed") { setSpeed(n.number("speed", 1)) }
    if different("volume") { player.volume = Float(min(1, max(0, n.number("volume", 1)))) }
    if different("muted") { player.isMuted = n.has("muted") }
    if different("loop") { repeats = n.has("loop") }
    if changed {
      path = value
      title =
        path.hasPrefix("/")
        ? (path as NSString).lastPathComponent : URL(string: path)?.lastPathComponent ?? ""
      wantsPlay = n.props["playing"] != nil ? n.has("playing") : n.has("autoplay")
      pending = Double(n["position"]).flatMap { $0.isFinite ? max(0, $0) : nil }
      if pending == nil, let key = resumeKey, let time = sessionDefaults?.double(forKey: key),
        time > 0
      {
        pending = time
      }
      if !n.has("lazy") || wantsPlay { load() }
    } else {
      if different("position"), let value = Double(n["position"]), value.isFinite { seek(value) }
      if different("playing") { command(n.has("playing") ? "play" : "pause", [:]) }
      if different("lazy") && !n.has("lazy") { load() }
    }
    report()
  }
  private func load() {
    guard player.currentItem == nil, !path.isEmpty else { return }
    let url = path.hasPrefix("/") ? URL(fileURLWithPath: path) : URL(string: path)
    guard let url, ["file", "https", "http"].contains(url.scheme?.lowercased() ?? ""),
      !url.isFileURL || path.hasPrefix("/")
    else {
      failure = URLError(.unsupportedURL).localizedDescription
      report()
      return
    }
    let item = AVPlayerItem(url: url)
    player.replaceCurrentItem(with: item)
    item.publisher(for: \.status).receive(on: DispatchQueue.main).sink {
      [weak self, weak item] status in
      guard let self, let item, item === self.player.currentItem else { return }
      if status == .readyToPlay {
        if let target = self.pending {
          self.seek(target)
        } else if self.wantsPlay {
          self.player.playImmediately(atRate: self.speed)
        }
        self.readInformation(item)
      }
      self.report()
    }.store(in: &itemObservers)
    for name in [
      AVPlayerItem.didPlayToEndTimeNotification, AVPlayerItem.failedToPlayToEndTimeNotification,
      AVPlayerItem.timeJumpedNotification,
    ] {
      NotificationCenter.default.publisher(for: name, object: item).receive(on: DispatchQueue.main)
        .sink { [weak self, weak item] note in
          guard let self, let item, item === self.player.currentItem else { return }
          if name == AVPlayerItem.didPlayToEndTimeNotification {
            if self.repeats {
              self.wantsPlay = true
              self.seek(0)
              return
            }
            self.ended = true
            self.wantsPlay = false
            self.savePosition()
          } else if name == AVPlayerItem.failedToPlayToEndTimeNotification {
            self.failure =
              (note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error)?
              .localizedDescription ?? "Playback failed"
          } else if self.position + 0.05 < (self.duration ?? 0) {
            self.ended = false
          }
          self.report(force: true)
        }.store(in: &itemObservers)
    }
  }
  private func setSpeed(_ value: Double) {
    speed = Float(min(4, max(0.25, value)))
    player.defaultRate = speed
    if player.rate != 0 { player.rate = speed }
  }
  private func seek(_ target: Double) {
    guard target.isFinite else { return }
    ended = false
    let seconds = max(0, min(duration ?? 1e10, target))
    guard let item = player.currentItem, item.status == .readyToPlay else {
      pending = seconds
      return
    }
    pending = nil
    seekVersion += 1
    let ticket = seekVersion
    let time = CMTime(seconds: seconds, preferredTimescale: 60000)
    player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] done in
      Task { @MainActor in
        guard let self, done, ticket == self.seekVersion else { return }
        if self.wantsPlay && self.player.rate == 0 {
          self.player.playImmediately(atRate: self.speed)
        }
        self.report(force: true)
      }
    }
  }
  func command(_ kind: String, _ props: Object) {
    func number(_ key: String) -> Double? {
      guard let raw = props[key] as? String, let n = Double(raw), n.isFinite else { return nil }
      return n
    }
    func flag(_ key: String) -> Bool {
      guard let value = props[key] else { return false }
      return !["0", "false", "no"].contains(String(describing: value))
    }
    switch kind {
    case "pause", "stop":
      wantsPlay = false
      player.pause()
      if kind == "stop" { seek(0) }
    case "play":
      wantsPlay = true
      load()
      if ended {
        seek(0)
      } else if player.currentItem?.status == .readyToPlay {
        player.playImmediately(atRate: speed)
      }
    case "toggle":
      let playing = player.currentItem?.status == .readyToPlay ? player.rate != 0 : wantsPlay
      command(playing ? "pause" : "play", [:])
      return
    case "seek":
      if player.currentItem?.status == .readyToPlay { wantsPlay = player.rate != 0 }
      seek(number("position") ?? (pending ?? position) + (number("by") ?? 0))
    case "step":
      wantsPlay = false
      ended = false
      player.pause()
      player.currentItem?.step(byCount: Int(min(1000, max(-1000, number("by") ?? 1))))
    case "set":
      if let volume = number("volume") { player.volume = Float(min(1, max(0, volume))) }
      if let rate = number("speed") { setSpeed(rate) }
      if props["muted"] != nil { player.isMuted = flag("muted") }
      if props["loop"] != nil { repeats = flag("loop") }
      for key in ["audio", "subtitles"] {
        if let value = props[key] as? String { select(key, value) }
      }
    default: return
    }
    report()
  }
  private func event(_ kind: String, _ values: Object) {
    guard let node,
      node["events"].split(whereSeparator: { $0 == "," || $0 == " " }).contains(Substring(kind))
    else { return }
    host?.event(node, kind, values)
  }
  private func report(tick: Bool = false, force: Bool = false) {
    let item = player.currentItem
    if item?.status == .failed && failure == nil {
      failure = item?.error?.localizedDescription ?? "Unable to play media"
    }
    let status =
      failure != nil
      ? "error"
      : item == nil
        ? "idle"
        : item?.status != .readyToPlay
          ? "loading" : ended ? "ended" : player.rate == 0 ? "paused" : "playing"
    if state != status { state = status }
    if player.rate > 0 && player.rate != speed { speed = player.rate }
    var fields = metadata
    fields["state"] = state
    fields["title"] = title
    fields["path"] = path
    fields["speed"] = String(speed)
    fields["volume"] = String(player.volume)
    if let duration { fields["duration"] = String(duration) }
    if let size = item?.presentationSize, size.width > 0, size.width.isFinite, size.height.isFinite
    {
      fields["width"] = String(Int(size.width))
      fields["height"] = String(Int(size.height))
    }
    if let failure { fields["error"] = failure }
    if player.isMuted { fields["muted"] = "true" }
    if repeats { fields["loop"] = "true" }
    if force || previous != fields {
      previous = fields
      fields["position"] = String(position)
      event("state", fields)
    } else if tick && player.rate != 0 {
      event("position", ["position": String(position)])
    }
    if tick && abs(savedAt - position) >= 5 { savePosition() }
    reportTracks()
  }
  private func readInformation(_ item: AVPlayerItem) {
    infoTask = Task { @MainActor [weak self, weak item] in
      guard let item else { return }
      let asset = item.asset
      let common = (try? await asset.load(.commonMetadata)) ?? []
      for entry in common {
        guard let key = entry.commonKey?.rawValue, ["title", "artist", "albumName"].contains(key),
          let text = try? await entry.load(.stringValue), !text.isEmpty, !Task.isCancelled
        else { continue }
        if key == "title" {
          self?.title = text
        } else {
          self?.metadata[key == "albumName" ? "album" : key] = text
        }
      }
      for (key, feature) in [("audio", AVMediaCharacteristic.audible), ("subtitles", .legible)] {
        if let group = try? await asset.loadMediaSelectionGroup(for: feature), !Task.isCancelled {
          self?.groups[key] = group
        }
      }
      guard !Task.isCancelled else { return }
      self?.report()
      guard self?.node?["events"].contains("chapters") == true else { return }
      let entries =
        (try? await asset.loadChapterMetadataGroups(
          bestMatchingPreferredLanguages: Locale.preferredLanguages)) ?? []
      var lines: [String] = []
      for entry in entries {
        guard !Task.isCancelled else { return }
        let seconds = entry.timeRange.start.seconds
        guard seconds.isFinite else { continue }
        let name = entry.items.first { $0.commonKey == .commonKeyTitle }
        let text = (try? await name?.load(.stringValue)) ?? ""
        lines.append(
          String(seconds) + " " + text.components(separatedBy: .newlines).joined(separator: " "))
      }
      if !Task.isCancelled { self?.event("chapters", ["chapters": lines.joined(separator: "\n")]) }
    }
  }
  private func reportTracks() {
    guard let item = player.currentItem else { return }
    var rows: [String] = []
    for key in ["audio", "subtitles"] {
      guard let group = groups[key] else { continue }
      let selected = item.currentMediaSelection.selectedMediaOption(in: group)
      for (i, option) in group.options.enumerated() {
        let label = option.displayName.components(separatedBy: .newlines).joined(separator: " ")
        let type = key == "audio" ? key : "sub"
        rows.append("\(type) \(i+1) \(option == selected ? "chosen" : "-") \(label)")
      }
    }
    let text = rows.joined(separator: "\n")
    if tracks != text {
      tracks = text
      event("tracks", ["tracks": text])
    }
  }
  private func select(_ type: String, _ value: String) {
    guard let item = player.currentItem, let group = groups[type], !group.options.isEmpty else {
      return
    }
    let options = group.options
    if value == "no" {
      if group.allowsEmptySelection { item.select(nil, in: group) }
    } else if value == "next" {
      let current = item.currentMediaSelection.selectedMediaOption(in: group)
      let next = (current.flatMap { options.firstIndex(of: $0) } ?? -1) + 1
      item.select(
        next == options.count && group.allowsEmptySelection ? nil : options[next % options.count],
        in: group)
    } else if let id = Int(value), id > 0 && id <= options.count {
      item.select(options[id - 1], in: group)
    }
  }
}

struct PlaybackActions: View {
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    ForEach(n["buttons"].split(separator: " ").map(String.init), id: \.self) { key in
      switch key {
      case "previous": action(key, "Previous", "backward.end.fill")
      case "next": action(key, "Next", "forward.end.fill")
      case "list": action(key, "Playlist", "list.bullet")
      case "share": action(key, "Share", "square.and.arrow.up")
      case "full":
        if host.fullScreen {
          action(key, "Exit Full Screen", "arrow.down.right.and.arrow.up.left")
        } else {
          action(key, "Full Screen", "arrow.up.left.and.arrow.down.right")
        }
      default: EmptyView()
      }
    }.labelStyle(.iconOnly)
  }
  private func action(_ key: String, _ title: String, _ icon: String) -> some View {
    Button(title, systemImage: icon) { host.event(n, "press", ["button": key]) }.help(title)
  }
}

struct Media: View {
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    if let playback = host.players[n.id] {
      MediaSurface(playback: playback, n: n).environmentObject(host)
    }
  }
}

private struct MoviePoster: View {
  let path: String
  let type: String
  @State private var image: PageImage?
  var body: some View {
    Group {
      if let image { PageSurface(image: image.image, turn: 0) } else { Color.clear }
    }.task(id: path) {
      image = nil
      let frame = await PageImage.poster(URL(fileURLWithPath: path), type: type, detail: 1600)
      if !Task.isCancelled { image = frame }
    }
  }
}

private struct MediaSurface: View {
  @ObservedObject var playback: Playback
  let n: Node
  @EnvironmentObject var host: Host
  var body: some View {
    ZStack {
      if playback.state == "idle" || playback.state == "loading" {
        if n.kind == "file-preview" && n["type"].hasPrefix("video/") {
          MoviePoster(path: n["path"], type: n["type"])
        } else {
          Box(node: n)
        }
        if playback.state == "idle" && n.has("controls") && !playback.path.isEmpty {
          let play = Button("Play", systemImage: "play.fill") { playback.command("play", [:]) }
          if #available(iOS 26, macOS 26, *), n.kind == "file-preview" {
            play.labelStyle(.iconOnly).controlSize(.large).buttonStyle(.glass)
          } else {
            play
          }
        }
      } else if let failure = playback.failure {
        if n.has("controls") {
          ContentUnavailableView(
            "Unable to Play", systemImage: "exclamationmark.triangle", description: Text(failure))
        }
      } else if n.has("controls") {
        #if os(macOS)
          NativePlayer(player: playback.player)
        #else
          VideoPlayer(player: playback.player)
        #endif
      } else {
        VideoLayer(player: playback.player).allowsHitTesting(false)
      }
    }
    .clipShape(n.surfaceShape)
  }
}

#if os(iOS)
  private struct VideoLayer: UIViewRepresentable {
    let player: AVPlayer
    final class Surface: UIView {
      override class var layerClass: AnyClass { AVPlayerLayer.self }
    }
    func makeUIView(context: Context) -> Surface { Surface() }
    func updateUIView(_ view: Surface, context: Context) {
      (view.layer as? AVPlayerLayer)?.player = player
    }
  }
#else
  // Refer to AVPlayerView directly so the linker retains AVKit even when
  // the SwiftUI overlay would be its only reference in the executable.
  private struct NativePlayer: NSViewRepresentable {
    let player: AVPlayer
    func makeNSView(context: Context) -> AVPlayerView {
      let view = AVPlayerView()
      view.controlsStyle = .default
      view.showsFullScreenToggleButton = true
      return view
    }
    func updateNSView(_ view: AVPlayerView, context: Context) {
      if view.player !== player { view.player = player }
    }
    static func dismantleNSView(_ view: AVPlayerView, coordinator: ()) {
      view.player = nil
    }
  }

  private struct VideoLayer: NSViewRepresentable {
    let player: AVPlayer
    func makeNSView(context: Context) -> NSView {
      let view = NSView()
      view.layer = AVPlayerLayer(player: player)
      view.wantsLayer = true
      return view
    }
    func updateNSView(_ view: NSView, context: Context) {
      (view.layer as? AVPlayerLayer)?.player = player
    }
  }
#endif
