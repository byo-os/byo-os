// Shows what an app plays on the lock screen and so on, where people can also stop it: the last `media-player` object that began to
// play. See services/DESKTOP.md.

import MediaPlayer

@MainActor final class NowPlaying {
  static let shared = NowPlaying()

  weak var session: Session?
  private var all: [NodeID: PlayerState] = [:]
  private var shown: NodeID?
  private var isStarted = false

  func take(_ new: [PlayerState], gone: [NodeID]) {
    if new.isEmpty && gone.isEmpty { return }
    for id in gone { all[id] = nil }
    for state in new {
      let begins: Bool = state.isPlaying && all[state.id]?.isPlaying != true
      all[state.id] = state
      if begins { shown = state.id }
    }
    let state: PlayerState? = shown.flatMap { all[$0] } ?? all.values.first
    shown = state?.id
    if let state = state { show(state) } else { MPNowPlayingInfoCenter.default().nowPlayingInfo = nil }
  }

  private func show(_ state: PlayerState) {
    start()
    let can: [Substring] = state.text("can").split(separator: " ")
    let commands = MPRemoteCommandCenter.shared()
    commands.nextTrackCommand.isEnabled = can.contains("next")
    commands.previousTrackCommand.isEnabled = can.contains("previous")
    commands.changePlaybackPositionCommand.isEnabled = can.contains("seek")
    let rate: Double = state.number("rate") ?? 1
    var info: [String: Any] = [
      MPMediaItemPropertyTitle: state.text("title"),
      MPMediaItemPropertyArtist: state.text("artist"),
      MPMediaItemPropertyAlbumTitle: state.text("album"),
      MPNowPlayingInfoPropertyElapsedPlaybackTime: (state.number("position") ?? 0) / 1000,
      MPNowPlayingInfoPropertyPlaybackRate: state.isPlaying ? rate : 0,
      MPNowPlayingInfoPropertyDefaultPlaybackRate: rate,
    ]
    if let length = state.number("duration"), length > 0 {
      info[MPMediaItemPropertyPlaybackDuration] = length / 1000
    }
    MPNowPlayingInfoCenter.default().nowPlayingInfo = info
  }

  private func start() {
    if isStarted { return }
    isStarted = true
    let commands = MPRemoteCommandCenter.shared()
    let all: [(MPRemoteCommand, String)] = [
      (commands.playCommand, "play"), (commands.pauseCommand, "pause"),
      (commands.togglePlayPauseCommand, "play-pause"), (commands.nextTrackCommand, "next"),
      (commands.previousTrackCommand, "previous"),
    ]
    for (command, event) in all {
      _ = command.addTarget { _ in
        DispatchQueue.main.async { MainActor.assumeIsolated { NowPlaying.shared.tell(event) } }
        return .success
      }
    }
    _ = commands.changePlaybackPositionCommand.addTarget { event in
      guard let event = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
      let position = String(Int((event.positionTime * 1000).rounded()))
      DispatchQueue.main.async {
        MainActor.assumeIsolated { NowPlaying.shared.tell("seek", [["position", position]]) }
      }
      return .success
    }
  }

  private func tell(_ event: String, _ props: [[String]] = []) {
    guard let id = shown else { return }
    session?.send(Input.widget(id, event, props))
  }
}
