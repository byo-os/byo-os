// What the system does for a service, such as making speech. See “Tasks” in platforms/WIDGETS.md.

import AVFoundation

@MainActor final class Tasks {
  static let shared = Tasks()

  weak var session: Session?
  private var speech: [NodeID: Speech] = [:]

  private init() {}

  func take(_ new: [PlayerState], gone: [NodeID]) {
    for id in gone { speech.removeValue(forKey: id)?.stop() }
    for task in new { begin(task) }
  }

  private func begin(_ task: PlayerState) {
    let id: NodeID = task.id
    switch task.text("task") {
    case "voices": tell(id, [["voices", voices()]])
    case "speech":
      // It is there once, and doesn't change.
      if speech[id] != nil { return }
      let new = Speech(task) { [weak self] (problem: String?) in
        self?.speech[id] = nil
        self?.tell(id, problem.map { [["error", $0]] } ?? [])
      }
      speech[id] = new
      new.begin()
    default: tell(id, [["error", "unknown"]])
    }
  }

  private func tell(_ id: NodeID, _ props: [[String]]) {
    session?.send(Input.widget(id, "done", props))
  }

  /// A line for each, the best ones first. Some are only jokes.
  private func voices() -> String {
    let all = AVSpeechSynthesisVoice.speechVoices().filter {
      !$0.voiceTraits.contains(.isNoveltyVoice)
    }
    let sorted = all.sorted { $0.quality.rawValue > $1.quality.rawValue }
    let lines = sorted.map { (voice: AVSpeechSynthesisVoice) -> String in
      [voice.identifier, voice.name, voice.language].joined(separator: "\t")
    }
    return lines.joined(separator: "\n")
  }
}

/// Writes the sound of a sentence into a file
@MainActor private final class Speech {
  private let task: PlayerState
  private let done: (String?) -> Void
  private let synthesizer = AVSpeechSynthesizer()
  private var isOver = false

  init(_ task: PlayerState, done: @escaping (String?) -> Void) {
    self.task = task
    self.done = done
  }

  func begin() {
    // People want to hear it, also if the phone is set to silent. Music of others gets quieter.
    let sound = AVAudioSession.sharedInstance()
    try? sound.setCategory(.playback, mode: .spokenAudio, options: .duckOthers)
    try? sound.setActive(true)
    let words = AVSpeechUtterance(string: task.text("text"))
    let wanted = AVSpeechSynthesisVoice(identifier: task.text("voice"))
    words.voice = wanted ?? AVSpeechSynthesisVoice(language: task.text("language"))
    let file = SpeechFile(task.text("path"))
    synthesizer.write(words) { [weak self] (buffer: AVAudioBuffer) in
      guard let isDone = file.add(buffer) else { return }
      let problem: String? = isDone ? nil : "can’t write the sound"
      DispatchQueue.main.async { MainActor.assumeIsolated { self?.end(problem) } }
    }
  }

  private func end(_ problem: String?) {
    if isOver { return }
    isOver = true
    done(problem)
  }

  func stop() {
    isOver = true
    synthesizer.stopSpeaking(at: .immediate)
  }
}

/// The pieces come one after the other, but not on the main thread.
private final class SpeechFile: @unchecked Sendable {
  private let path: String
  private var file: AVAudioFile?
  private var hasFailed = false

  init(_ path: String) { self.path = path }

  /// Whether it has worked, once that was all
  func add(_ buffer: AVAudioBuffer) -> Bool? {
    if hasFailed { return nil }
    guard let piece = buffer as? AVAudioPCMBuffer, piece.frameLength > 0 else {
      // It is only complete once it is closed.
      let wasThere: Bool = file != nil
      file = nil
      return wasThere
    }
    do {
      if file == nil {
        let settings: [String: Any] = [
          AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: piece.format.sampleRate,
          AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false,
          AVLinearPCMIsBigEndianKey: false,
        ]
        file = try AVAudioFile(
          forWriting: URL(fileURLWithPath: path), settings: settings,
          commonFormat: piece.format.commonFormat, interleaved: piece.format.isInterleaved)
      }
      try file?.write(from: piece)
      return nil
    } catch {
      hasFailed = true
      file = nil
      return false
    }
  }
}
