#if targetEnvironment(simulator)
  import AVFoundation
  import UIKit

  @MainActor enum RecordingChecks {
    static func check(_ library: Library) async -> String? {
      let motion = Motion("left 0.65s linear, background-color 60ms linear 120ms")
      guard motion.timings["left"]?.duration == 0.65,
        motion.timings["background-color"]
          == Motion.Timing(duration: 0.06, curve: "linear", delay: 0.12),
        Motion("opacity NaNms").timings.isEmpty
      else { return "motion timing" }
      let environment = ProcessInfo.processInfo.environment
      guard environment["BYO_SIMULATOR_TEST"] == "1", let root = environment["XDG_DATA_HOME"] else {
        return "missing isolated recording profile"
      }
      library.open("audio-recorder")
      let host = library.current
      func wait(_ predicate: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if predicate() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      func press(_ id: String) {
        guard let node = host.nodes["do-" + id] else { return }
        host.event(node, node.kind == "view" ? "click" : "press")
      }
      func capture(_ name: String) {
        guard let window = library.sceneWindow else { return }
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
          window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        try? image.pngData()?.write(
          to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-" + name + ".png"))
      }
      guard await wait({ host.nodes["do-record"] != nil }) else {
        return "recorder startup " + host.issue
      }
      try? await Task.sleep(for: .milliseconds(500))
      capture("recorder")
      press("record")
      guard
        await wait({ host.nodes["problem-text"]?.title.contains("Allow microphone access") == true }
        )
      else {
        return "recorder permission "
          + (host.nodes["problem-text"]?.title ?? host.nodes["live-state"]?.title ?? host.issue)
      }
      press("record")
      guard await wait({ host.nodes["heard-15"] != nil && host.nodes["problem-text"] == nil })
      else {
        return "recorder retry "
          + (host.nodes["problem-text"]?.title ?? host.nodes["live-state"]?.title ?? host.issue)
      }
      press("pause")
      guard await wait({ host.nodes["live-state"]?.title == "Paused" }) else {
        return "pause recording"
      }
      try? await Task.sleep(for: .milliseconds(200))
      let time = host.nodes["live-time"]?.title
      try? await Task.sleep(for: .milliseconds(300))
      guard time != nil && time == host.nodes["live-time"]?.title else {
        return "recording still advancing"
      }
      capture("recording")
      press("pause")
      guard await wait({ host.nodes["live-time"]?.title != time && host.nodes["heard-23"] != nil })
      else { return "resume recording" }
      press("done")
      guard
        await wait({ host.nodes["do-play"] != nil && host.players.values.first?.duration != nil }),
        let media = host.players.values.first
      else {
        return "finish recording " + (host.nodes["problem-text"]?.title ?? host.issue)
      }
      let url = URL(fileURLWithPath: media.path)
      guard url.path.hasPrefix(root + "/"), url.pathExtension == "wav",
        let file = try? AVAudioFile(forReading: url),
        file.fileFormat.sampleRate == 16000, file.fileFormat.channelCount == 1, file.length >= 38000
      else { return "invalid saved recording " + url.lastPathComponent }
      media.player.isMuted = true
      press("play")
      guard await wait({ media.position > 0.15 && media.state == "playing" }) else {
        return "recording playback " + media.state
      }
      press("play")
      guard await wait({ media.state == "paused" }) else { return "pause playback" }
      try? await Task.sleep(for: .milliseconds(300))
      capture("recorded")
      press("cut")
      guard await wait({ host.nodes["cut-start"] != nil }), let wave = host.nodes["wave"] else {
        return "enter trim"
      }
      host.event(wave, "pointerdown", ["x": "0", "button": "0"])
      host.event(wave, "pointermove", ["x": "96", "button": "0"])
      host.event(wave, "pointerup", ["x": "96", "button": "0"])
      guard await wait({ host.nodes["do-cut-done"]?.has("disabled") == false }) else {
        return "select trim"
      }
      try? await Task.sleep(for: .milliseconds(350))
      capture("trim")
      press("cut-done")
      guard
        await wait({
          host.nodes["cut-start"] == nil
            && host.players.values.first?.duration.map {
              $0 > 0 && $0 < Double(file.length) / 16000.0
            } == true
        })
      else { return "apply trim " + (host.nodes["problem-text"]?.title ?? host.issue) }
      return nil
    }
  }
#endif
