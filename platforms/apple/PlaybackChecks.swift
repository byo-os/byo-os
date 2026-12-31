#if SNAPSHOT || targetEnvironment(simulator)
  import AVFoundation
  import Foundation
  #if os(iOS)
    import UIKit
  #endif

  @MainActor enum PlaybackChecks {
    #if SNAPSHOT
      static func recording(_ home: String) throws {
        let dir = URL(fileURLWithPath: home).appendingPathComponent(
          ".local/share/byo-os/audio-recorder")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let format = AVAudioFormat(
          commonFormat: .pcmFormatInt16, sampleRate: 16000, channels: 1, interleaved: true)!
        let output = try AVAudioFile(
          forWriting: dir.appendingPathComponent("Input test.wav"), settings: format.settings)
        let buffer = AVAudioPCMBuffer(pcmFormat: output.processingFormat, frameCapacity: 64000)!
        buffer.frameLength = buffer.frameCapacity
        let samples = buffer.floatChannelData![0]
        samples.initialize(repeating: 0, count: 64000)
        for i in 0..<512 {
          let value = Float((i * 37) % 55) / 55
          samples[i * 125] = value * value * value
        }
        try output.write(from: buffer)
      }
      static func recorder(_ host: Host) async -> String? {
        guard let list = host.nodes["list"], list["count"] == "1" else { return "recorder library" }
        host.event(list, "select", ["selected": "0"])
        for _ in 0..<80 {
          if host.players.values.first?.duration == 4 && host.nodes["wave"] != nil { break }
          try? await Task.sleep(for: .milliseconds(50))
        }
        guard let media = host.players.values.first, media.duration == 4,
          let wave = host.nodes["wave"], let trim = host.nodes["do-cut"]
        else { return "recorder selection" }
        media.player.isMuted = true
        host.event(trim, "press")
        host.event(wave, "resize", ["width": "600", "height": "128"])
        host.event(wave, "pointerdown", ["button": "0", "x": "0"])
        host.event(wave, "pointermove", ["button": "0", "x": "150"])
        host.event(wave, "pointerup", ["button": "0", "x": "150"])
        for _ in 0..<80 {
          if host.nodes["do-cut-done"]?.has("disabled") == false && abs(media.position - 1) < 0.03 {
            return nil
          }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return "recorder handles " + String(media.position)
      }
    #endif

    static func silence(_ file: URL) throws {
      // Four seconds of silent mono PCM. No device recording or volume changes.
      let format = AVAudioFormat(standardFormatWithSampleRate: 16000, channels: 1)!
      let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 64000)!
      buffer.frameLength = buffer.frameCapacity
      buffer.floatChannelData![0].initialize(repeating: 0, count: Int(buffer.frameLength))
      let output = try AVAudioFile(forWriting: file, settings: format.settings)
      try output.write(from: buffer)
    }

    static func controller(_ library: Library) async -> String? {
      let directory = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString)
      do {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      } catch { return error.localizedDescription }
      defer { try? FileManager.default.removeItem(at: directory) }
      let url = directory.appendingPathComponent("Audio sample.wav")
      do { try silence(url) } catch { return error.localizedDescription }
      defer { try? FileManager.default.removeItem(at: url) }
      guard library.receiveDocument(url), library.current.name == "player" else {
        return "audio routing"
      }
      let host = library.current
      func wait(_ check: () -> Bool) async -> Bool {
        for _ in 0..<100 {
          if check() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      guard
        await wait({
          host.players["media"]?.state == "playing" && host.nodes["player"]?["duration"] == "4000"
        }),
        let media = host.players["media"], let pause = host.nodes["menu-play-pause"],
        let faster = host.nodes["menu-faster"]
      else {
        return "player startup " + (host.players["media"]?.state ?? "missing") + " "
          + (host.nodes["player"]?["duration"] ?? host.issue)
      }
      host.event(pause, "activate")
      guard await wait({ media.state == "paused" && host.nodes["player"]?["status"] == "paused" })
      else { return "player pause" }
      host.event(faster, "activate")
      guard await wait({ media.speed > 1 && host.nodes["player"]?.has("rate") == true }) else {
        return "player rate"
      }
      #if os(iOS)
        if let window = library.sceneWindow {
          try? await Task.sleep(for: .milliseconds(500))
          let picture = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
          }
          try? picture.pngData()?.write(
            to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-player.png"))
        }
        guard let view = host.nodes["media"] else { return "missing media" }
        host.event(view, "press", ["button": "full"])
        guard await wait({ host.fullScreen }) else { return "enter full screen" }
        try? await Task.sleep(for: .milliseconds(450))
        host.event(view, "press", ["button": "full"])
        guard await wait({ !host.fullScreen }) else { return "exit full screen" }
      #endif
      return nil
    }
    static func check() async -> String? {
      let file = PictureFile.temporary("wav")
      do { try silence(file) } catch { return error.localizedDescription }
      defer { try? FileManager.default.removeItem(at: file) }
      let host = Host()
      host.channel = Channel()
      func feed(_ value: String) {
        host.apply(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8))
      }
      func wait(_ check: () -> Bool) async -> Bool {
        for _ in 0..<100 {
          if check() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      feed(
        "+media-view hidden path=\"\(file.path)\" class=hidden lazy playing=false muted volume=0.25 position=1.25 speed=1.5 events=\"state,position\""
      )
      guard let media = host.players["hidden"], media.state == "idle",
        media.player.currentItem == nil
      else { return "hidden lazy media " + host.issue }
      feed(".play hidden")
      guard await wait({ media.position >= 1.25 && media.player.rate > 0 }), media.duration == 4,
        media.speed == 1.5, media.player.volume == 0.25, media.player.isMuted
      else {
        return "start media \(media.state) \(media.position) \(media.failure ?? "")"
      }
      feed(".pause hidden")
      feed(".seek hidden position=2")
      guard await wait({ abs(media.position - 2) < 0.03 && media.player.rate == 0 }) else {
        return "paused seek"
      }
      feed(".seek hidden by=-0.5")
      guard await wait({ abs(media.position - 1.5) < 0.03 }) else { return "relative seek" }
      feed(".set hidden loop=true speed=2 volume=0.5 muted=false")
      feed("@media-view hidden class=hidden")
      guard media.repeats, media.speed == 2, media.player.volume == 0.5, !media.player.isMuted
      else { return "media settings" }
      feed(".seek hidden position=3.6")
      feed(".play hidden")
      guard await wait({ media.position < 1.0 && media.player.rate > 0 }) else {
        return "media loop \(media.position)"
      }
      feed(".set hidden loop=false")
      feed(".seek hidden position=3.6")
      guard await wait({ media.state == "ended" }) else { return "media end \(media.state)" }
      feed(".toggle hidden")
      guard await wait({ media.position < 1.0 && media.player.rate > 0 }) else {
        return "media replay"
      }
      feed(".stop hidden")
      guard await wait({ media.position < 0.01 && media.player.rate == 0 }) else {
        return "media stop"
      }
      feed("@media-view hidden path=\"\(file.path).missing\" lazy=false")
      guard await wait({ media.state == "error" && media.failure != nil }) else {
        return "invalid media"
      }
      feed("-media-view hidden")
      guard host.players.isEmpty, media.player.currentItem == nil else { return "media removal" }
      return nil
    }
  }
#endif
