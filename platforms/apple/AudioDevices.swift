import SwiftUI

#if os(iOS)
  import AVFoundation
#endif

extension Host {
  // Observations and withdrawals are per controller. Hardware discovery
  // runs once for the process, independently of window and pane lifetimes.
  func watchAudio(_ enabled: Bool) {
    audioWatch?.cancel()
    audioWatch = nil
    updateAudio()
    guard enabled else {
      #if os(iOS)
        audioTargets.removeAll()
      #endif
      return
    }
    audioWatch = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
        guard self?.channel != nil else { return }
        self?.updateAudio()
      }
    }
  }
  private func updateAudio() {
    #if os(macOS)
      send(["audioSnapshot": true])
    #else
      // Reading the current route does not activate the audio session,
      // interrupt other apps, or request access to the microphone.
      let session = AVAudioSession.sharedInstance()
      let route = session.currentRoute
      var entries: [Object] = []
      for (index, output) in route.outputs.enumerated() {
        entries.append([
          "id": "output\(index)", "name": output.portName, "volume": session.outputVolume,
        ])
      }
      for (index, input) in route.inputs.enumerated() {
        entries.append([
          "id": "input\(index)", "name": input.portName, "volume": session.inputGain, "input": true,
        ])
      }
      let players = Playback.audioPlayers.allObjects.filter { $0.hasAudioItem }
      audioTargets = Set(players.map(\.audioID))
      entries += players.map { $0.audioDescription }
      send(["audioSnapshot": entries])
    #endif
  }
  #if os(iOS)
    func setPlayerAudio(_ target: String, _ props: Object) {
      guard audioTargets.contains(target),
        let stream = Playback.audioPlayers.allObjects.first(where: {
          $0.audioID == target && $0.hasAudioItem
        })
      else { return }
      // Mixer may change gain or mute, never playback speed, looping or tracks.
      stream.command("set", props.filter { ["volume", "muted"].contains($0.key) })
      updateAudio()
    }
  #endif
}
