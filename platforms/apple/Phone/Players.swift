// Everything that plays, with AVFoundation. See “Players” in platforms/WIDGETS.md.

import AVFoundation
import SwiftUI
import UIKit

@MainActor final class Players {
  static let shared = Players()

  weak var session: Session?
  private var all: [NodeID: Player] = [:]
  /// Where videos are shown, by the name of their player. Either can come first.
  private var screens: [String: VideoScreen] = [:]

  private init() {
    let center = NotificationCenter.default
    // A call, for example. The system has stopped everything then.
    center.addObserver(
      forName: AVAudioSession.interruptionNotification, object: nil, queue: .main
    ) { note in
      let type = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
      guard type == AVAudioSession.InterruptionType.began.rawValue else { return }
      MainActor.assumeIsolated { Players.shared.interrupt() }
    }
    // Headphones are gone, and nobody wants to hear it from the loudspeaker then.
    center.addObserver(
      forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main
    ) { note in
      let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
      guard reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
      MainActor.assumeIsolated { Players.shared.interrupt() }
    }
    // Nobody sees the app now. What one only hears goes on.
    center.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
    ) { _ in
      MainActor.assumeIsolated { Players.shared.hide() }
    }
  }

  func take(_ new: [PlayerState], gone: [NodeID]) {
    for id in gone { all.removeValue(forKey: id)?.close() }
    for state in new {
      if let known = all[state.id] {
        known.take(state)
        continue
      }
      let id: NodeID = state.id
      let player = Player(state) { [weak self] (said: [[String]]) in
        self?.session?.send(Input.widget(id, "playing", said))
      }
      all[id] = player
      screens[state.name]?.show(player)
    }
  }

  /// Something else needs the sound.
  private func interrupt() { for player in all.values { player.interrupt() } }

  private func hide() { for player in all.values where player.hasVideo { player.interrupt() } }

  func put(_ screen: VideoScreen, for name: String) {
    screens[name] = screen
    screen.show(all.values.first { $0.state.name == name })
  }

  func remove(_ screen: VideoScreen, for name: String) {
    if screens[name] === screen { screens[name] = nil }
    screen.show(nil)
  }
}

/// Plays one file after the other, as the props of a `native-player` say
@MainActor final class Player {
  /// How often the position is told while something plays, in seconds
  private static let often: Double = 0.25

  private(set) var state: PlayerState
  let player = AVPlayer()
  /// Gets what belongs into `!playing`
  private let tell: ([[String]]) -> Void
  private var item: AVPlayerItem?
  private var isReady = false
  private var isOver = false
  /// How many times it has gone somewhere else in this file
  private var seeks = 0
  /// Where it goes, until it is there
  private var target: Double?
  /// What is known about the file
  private var facts: [String: String] = [:]
  private var clock: Any?
  private var watched: NSKeyValueObservation?
  private var watchedSize: NSKeyValueObservation?
  private var notes: [NSObjectProtocol] = []

  init(_ state: PlayerState, tell: @escaping ([[String]]) -> Void) {
    self.state = state
    self.tell = tell
    open()
  }

  /// Something can be seen and not only heard.
  var hasVideo: Bool { isReady && (item?.presentationSize.width ?? 0) > 0 }

  func take(_ new: PlayerState) {
    let isOther: Bool = new.opened != state.opened || new.source != state.source
    state = new
    if isOther { open() } else { follow() }
  }

  private func open() {
    close()
    let source: String = state.source
    guard !source.isEmpty else { return }
    let isRemote: Bool = source.contains("://")
    let address: URL? = isRemote ? URL(string: source) : URL(fileURLWithPath: source)
    guard let url = address else {
      say("error", [["error", "format"]])
      return
    }
    let asset = AVURLAsset(url: url)
    let new = AVPlayerItem(asset: asset)
    // Voices sound like themselves, however fast they are.
    new.audioTimePitchAlgorithm = .timeDomain
    item = new
    watched = new.observe(\.status) { (_: AVPlayerItem, _) in
      DispatchQueue.main.async { [weak self, weak new] in
        MainActor.assumeIsolated {
          // What one of them still says is about a file that nobody plays any more.
          guard let self = self, let new = new, new === self.item else { return }
          self.hear(new.status)
        }
      }
    }
    watchedSize = new.observe(\.presentationSize) { (_: AVPlayerItem, _) in
      DispatchQueue.main.async { [weak self, weak new] in
        MainActor.assumeIsolated {
          guard let self = self, let new = new, new === self.item, self.isReady else { return }
          self.say(self.isOver ? "ended" : "ready")
        }
      }
    }
    let center = NotificationCenter.default
    notes = [
      center.addObserver(
        forName: AVPlayerItem.didPlayToEndTimeNotification, object: new, queue: .main
      ) { [weak self] _ in MainActor.assumeIsolated { self?.end() } },
      center.addObserver(
        forName: AVPlayerItem.failedToPlayToEndTimeNotification, object: new, queue: .main
      ) { [weak self] _ in MainActor.assumeIsolated { self?.fail() } },
    ]
    player.actionAtItemEnd = .pause
    player.replaceCurrentItem(with: new)
    let opened: String = state.opened
    Task { [weak self] in
      let found: [String: String] = await Player.facts(of: asset)
      guard let self = self, self.state.opened == opened, self.item != nil, !found.isEmpty else { return }
      self.facts = found
      if self.isReady { self.say(self.isOver ? "ended" : "ready") }
    }
  }

  private func hear(_ status: AVPlayerItem.Status) {
    if status == .failed {
      fail()
    } else if status == .readyToPlay, !isReady {
      isReady = true
      if state.start > 0 { go(state.start) }
      say("ready")
      follow()
    }
  }

  private func fail() {
    let error: NSError? = item?.error as NSError?
    NSLog("a file can't be played: %@", error?.localizedDescription ?? "")
    let isNetwork: Bool = error?.domain == NSURLErrorDomain
    close()
    say("error", [["error", isNetwork ? "network" : "format"]])
  }

  private func end() {
    if state.has("loop") {
      go(0)
      play()
      return
    }
    isOver = true
    stopClock()
    say("ended")
  }

  /// Be as the props say.
  private func follow() {
    guard isReady else { return }
    player.volume = Float(state.number("volume") ?? 1)
    player.isMuted = state.has("muted")
    let (count, position): (Int, Double) = state.seek
    if count != seeks {
      seeks = count
      go(position)
    }
    let isPlaying: Bool = player.timeControlStatus != .paused
    if state.has("playing") {
      if !isOver { play() }
    } else if isPlaying {
      player.pause()
      stopClock()
      say("ready")
    }
  }

  private func play() {
    let audio = AVAudioSession.sharedInstance()
    do {
      // Also while the phone is muted, as in any player
      try audio.setCategory(.playback, mode: state.has("muted") ? .default : .moviePlayback)
      try audio.setActive(true)
    } catch {
      NSLog("there is no sound: %@", error.localizedDescription)
    }
    let speed = Float(state.number("speed") ?? 1)
    if player.rate != speed { player.rate = speed }
    if clock != nil { return }
    let often = CMTime(seconds: Player.often, preferredTimescale: 600)
    clock = player.addPeriodicTimeObserver(forInterval: often, queue: .main) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self = self, self.clock != nil, !self.isOver else { return }
        self.say("ready")
      }
    }
  }

  private func stopClock() {
    if let clock = clock { player.removeTimeObserver(clock) }
    clock = nil
  }

  private func go(_ position: Double) {
    isOver = false
    target = position
    let time = CMTime(seconds: position, preferredTimescale: 600)
    player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] isThere in
      DispatchQueue.main.async {
        MainActor.assumeIsolated {
          // Another one has taken its place otherwise.
          if isThere, self?.target == position { self?.target = nil }
        }
      }
    }
  }

  /// Something else needs the sound, or nobody sees it any more.
  func interrupt() {
    guard isReady, state.has("playing"), !isOver else { return }
    player.pause()
    stopClock()
    say("ready", [["playing", "false"]])
  }

  private func say(_ how: String, _ more: [[String]] = []) {
    var props: [[String]] = [["state", how], ["opened", state.opened]] + more
    if let item = item {
      // There is none of a live stream.
      let length: Double = item.duration.seconds
      if length.isFinite, length > 0 { props.append(["duration", String(length)]) }
      let now: Double = target ?? player.currentTime().seconds
      let isAtEnd: Bool = how == "ended" && length.isFinite
      if now.isFinite { props.append(["position", String(isAtEnd ? length : max(now, 0))]) }
      let size: CGSize = item.presentationSize
      if size.width > 0, size.height > 0 {
        props.append(["width", String(Double(size.width))])
        props.append(["height", String(Double(size.height))])
      }
      for (name, value) in facts { props.append([name, value]) }
    }
    tell(props)
  }

  /// Who made it and so on. That can take a while.
  private nonisolated static func facts(of asset: AVURLAsset) async -> [String: String] {
    guard let items = try? await asset.load(.commonMetadata) else { return [:] }
    let names: [(String, AVMetadataIdentifier)] = [
      ("title", .commonIdentifierTitle), ("artist", .commonIdentifierArtist),
      ("album", .commonIdentifierAlbumName),
    ]
    var found: [String: String] = [:]
    for (name, identifier) in names {
      let fitting = AVMetadataItem.metadataItems(from: items, filteredByIdentifier: identifier)
      guard let first = fitting.first, let text = try? await first.load(.stringValue) else { continue }
      if !text.isEmpty { found[name] = text }
    }
    return found
  }

  func close() {
    stopClock()
    watched?.invalidate()
    watchedSize?.invalidate()
    watched = nil
    watchedSize = nil
    for note in notes { NotificationCenter.default.removeObserver(note) }
    notes = []
    player.pause()
    player.replaceCurrentItem(with: nil)
    item = nil
    isReady = false
    isOver = false
    seeks = 0
    target = nil
    facts = [:]
  }
}

/// The video of a player, as large as the widget, which has its shape
struct VideoWidget: UIViewRepresentable {
  let widget: Widget

  func makeUIView(context: Context) -> VideoScreen { VideoScreen() }
  func updateUIView(_ screen: VideoScreen, context: Context) { screen.follow(widget.text("player")) }
  static func dismantleUIView(_ screen: VideoScreen, coordinator: ()) { screen.follow(nil) }
}

final class VideoScreen: UIView {
  private var name: String?

  override class var layerClass: AnyClass { AVPlayerLayer.self }

  func follow(_ new: String?) {
    if new == name { return }
    if let old = name { Players.shared.remove(self, for: old) }
    name = new
    if let new = new { Players.shared.put(self, for: new) }
  }

  func show(_ player: Player?) { (layer as? AVPlayerLayer)?.player = player?.player }
}
