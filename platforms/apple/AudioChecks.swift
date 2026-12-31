#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import AVFoundation

  @MainActor extension Library {
    func checkAudioDevices() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<500 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }

      #if os(iOS)
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(
          UUID().uuidString + ".wav")
        do { try PlaybackChecks.silence(file) } catch { return "silent file \(error)" }
        defer { try? FileManager.default.removeItem(at: file) }
        let source = Host()
        source.name = "player"
        let track = Playback()
        let props: Object = ["path": file.path, "volume": "0.6", "playing": "false"]
        track.update(Node(["kind": "media-view", "id": "test", "props": props]), host: source)
        defer { track.close() }
        let key = "all-" + track.audioID
      #endif
      open("mixer")
      let mixer = current
      mixer.probeFrames = true
      guard
        await wait({
          mixer.nodes["output"] != nil && mixer.nodes["playing"] != nil
            && mixer.nodes["nothing"] == nil
        })
      else {
        return
          "audio subscription \(mixer.audioWatch != nil) \(mixer.issue) \(mixer.nodes.keys.sorted().prefix(12))"
      }
      #if os(iOS)
        guard await wait({ mixer.nodes["level-" + key] != nil }),
          let level = mixer.nodes["level-" + key], level.spokenTitle == "Volume",
          let mute = mixer.nodes["mute-" + key]
        else { return "player stream \(mixer.nodes.keys.filter{$0.hasPrefix("level-")})" }
        mixer.control(level, 2, "0.35")
        mixer.control(level, 3, "0.35")
        guard
          await wait({
            abs(track.player.volume - 0.35) < 0.001 && mixer.nodes["percent-" + key]?.title == "35%"
          })
        else { return "stream gain \(track.player.volume)" }
        mixer.control(mute, 0)
        guard await wait({ track.player.isMuted && mixer.nodes["mute-" + key]?.title == "Unmute" })
        else { return "stream mute" }
        mixer.control(mute, 0)
        guard await wait({ !track.player.isMuted && track.player.rate == 0 }) else {
          return "stream restore"
        }
      #else
        guard let window = mixer.desktopWindow,
          mixer.nodes["choose-output"] != nil || mixer.nodes["output-none"] != nil
        else { return "Core Audio devices" }
      #endif
      guard let sheet = mixer.nodes["sheet-scroll"],
        mixer.formSections(sheet).contains(where: { $0.id == "output" })
      else { return "audio form sections" }
      try? await Task.sleep(for: .milliseconds(850))
      if mixer.phone, let picker = mixer.nodes["choose-output"] {
        guard let parent = picker.parent, let row = mixer.testFrames[parent],
          let field = mixer.testFrames[picker.id], field.width > 0, row.width > 0
        else { return "device row geometry" }
        if field.width > row.width / 2 && field.minY <= row.minY + 10 {
          return "crowded device row"
        }
      }
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
            let data = try windowImage(window, background: .windowBackgroundColor).representation(
              using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "audio capture" }
          }

        #endif
      } catch { return "audio capture \(error)" }

      #if os(iOS)
        track.close()
        guard await wait({ mixer.nodes["level-" + key] == nil && mixer.nodes["nobody"] != nil })
        else { return "stream cleanup" }
      #endif
      return nil
    }
  }
#endif
