import AVFoundation
import NaturalLanguage
import SwiftUI

/// One system reader, with progress addressed only to the requesting host.
/// Replacing a reading must finish its old callback before reporting new words.
@MainActor final class SpokenText: NSObject, ObservableObject, AVSpeechSynthesizerDelegate {
  static let shared = SpokenText()
  private let channels = NSHashTable<Channel>.weakObjects()
  private lazy var engine: AVSpeechSynthesizer = {
    let synth = AVSpeechSynthesizer()
    synth.delegate = self
    return synth
  }()
  private var utterance: AVSpeechUtterance?
  private weak var owner: Host?
  private var target: String?
  private var offsets = Offsets("")
  private var text = ""
  private var voice = "auto"
  private var language = ""
  private var requestedVoice = "auto"
  private var preferredRate: Double = 1
  private var catalog = ""
  private var start = 0
  private var position = 0
  @Published private(set) var controls = true
  @Published private(set) var speaking = false
  @Published private(set) var paused = false
  @Published private(set) var rate: Double = 1
  @Published private(set) var word = ""

  func configure(_ props: Object) {
    if let choice = props["voice"] as? String { voice = choice }
    if let speed = Double(props["rate"] as? String ?? ""), speed.isFinite {
      preferredRate = max(0.5, min(3, speed))
      if speaking && rate != preferredRate { changeRate(preferredRate) }
    }
    if let flag = props["controls"] as? String { controls = !["false", "0"].contains(flag) }
  }
  func attach(_ channel: Channel) {
    channels.add(channel)
    publish(channel)
  }
  private func publish(_ channel: Channel) {
    let flags = (speaking ? " speaking" : "") + (paused ? " paused" : "")
    let frame = "\u{1b}_B+speech host:speech voices=\"" + catalog + "\"" + flags + "\n\u{1b}\\"
    channel.write(Data(frame.utf8))
  }
  private func broadcast() { for channel in channels.allObjects { publish(channel) } }
  private func listVoices() {
    let all = AVSpeechSynthesisVoice.speechVoices().map { voice in
      let code = voice.language
      let locale = Locale.current.localizedString(forIdentifier: code) ?? code
      return "\(voice.identifier)=\(voice.name) – \(locale)"
    }
    catalog = all.sorted().map {
      $0.components(separatedBy: .controlCharacters).joined(separator: " ")
        .replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
    }.joined(separator: "\n")
    broadcast()
  }
  func message(_ name: String, _ props: Object, from host: Host) {
    switch name {
    case "look": listVoices()
    case "speak":
      stop()
      owner = host
      if let address = props["for"] as? String {
        target = address.split(separator: ":", maxSplits: 1).last.map(String.init)
      }
      text = props["text"] as? String ?? ""
      guard !text.isEmpty else {
        finish()
        return
      }
      offsets = Offsets(text)
      requestedVoice = props["voice"] as? String ?? voice
      language = props["language"] as? String ?? ""
      if language.isEmpty && text.count > 20 {
        language = NLLanguageRecognizer.dominantLanguage(for: text)?.rawValue ?? ""
      }
      let speed = Double(props["rate"] as? String ?? "") ?? preferredRate
      rate = speed.isFinite ? min(3, max(0.5, speed)) : preferredRate
      position = 0
      speaking = true
      broadcast()
      begin(at: 0)
    case "stop": stop()
    case "pause": pause()
    case "resume": resume()
    default: break
    }
  }
  private func begin(at offset: Int) {
    start = offset
    let next = AVSpeechUtterance(string: String(text.unicodeScalars.dropFirst(offset)))
    if requestedVoice != "auto", let selected = AVSpeechSynthesisVoice(identifier: requestedVoice) {
      next.voice = selected
    } else if !language.isEmpty {
      next.voice = AVSpeechSynthesisVoice(language: language)
    }
    next.rate = min(
      AVSpeechUtteranceMaximumSpeechRate,
      max(
        AVSpeechUtteranceMinimumSpeechRate,
        AVSpeechUtteranceDefaultSpeechRate * Float(rate)))
    #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
      if environment["BYO_READER_PHASE"] != nil { next.volume = 0 }
    #endif
    utterance = next
    engine.speak(next)
  }
  func chooseRate(_ speed: Double) {
    guard speed.isFinite else { return }
    let choice = min(3, max(0.5, speed))
    preferredRate = choice
    if choice != rate { changeRate(choice) }
    let frame = "\u{1b}_B.set native-speech-rate value=\(choice)\n\u{1b}\\"
    Provider.running["settings"]?.daemon.channel?.write(Data(frame.utf8))
  }
  private func changeRate(_ speed: Double) {
    guard speaking, speed.isFinite else { return }
    rate = min(3, max(0.5, speed))
    utterance = nil
    engine.stopSpeaking(at: .immediate)
    if !paused { begin(at: position) }
  }
  func pause() {
    guard speaking, !paused, engine.pauseSpeaking(at: .immediate) else { return }
    paused = true
    broadcast()
  }
  func resume() {
    guard speaking, paused else { return }
    if utterance == nil { begin(at: position) } else if !engine.continueSpeaking() { return }
    paused = false
    broadcast()
  }
  func disconnect(_ host: Host) { if owner === host { stop() } }
  func stop() {
    guard speaking else { return }
    utterance = nil
    engine.stopSpeaking(at: .immediate)
    finish()
  }
  private func finish() {
    let caller = owner
    let receiver = target
    owner = nil
    target = nil
    utterance = nil
    speaking = false
    paused = false
    word = ""
    text = ""
    offsets = Offsets("")
    broadcast()
    if let caller, let receiver, let object = caller.nodes[receiver] {
      caller.event(object, "spoken")
    }
  }
  private func progress(_ range: NSRange) {
    let base = offsets.units[start]
    guard range.location != NSNotFound, range.location >= 0, range.length > 0,
      range.location <= offsets.units.last! - base,
      range.length <= offsets.units.last! - base - range.location
    else { return }
    let slice = NSRange(location: base + range.location, length: range.length)
    let from = offsets.scalar(slice.location)
    let to = offsets.scalar(NSMaxRange(slice))
    position = from
    word = (text as NSString).substring(with: slice)
    if let owner, let target, let object = owner.nodes[target] {
      owner.event(object, "speaking", ["from": String(from), "to": String(to)])
    }
  }
  nonisolated func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer, willSpeakRangeOfSpeechString range: NSRange,
    utterance: AVSpeechUtterance
  ) {
    let token = ObjectIdentifier(utterance)
    DispatchQueue.main.async { [weak self] in
      guard let self, let current = self.utterance, ObjectIdentifier(current) == token else {
        return
      }
      self.progress(range)
    }
  }
  nonisolated func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance
  ) {
    let token = ObjectIdentifier(utterance)
    DispatchQueue.main.async { [weak self] in
      guard let self, let current = self.utterance, ObjectIdentifier(current) == token else {
        return
      }
      self.finish()
    }
  }
  nonisolated func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance
  ) {
    speechSynthesizer(synthesizer, didFinish: utterance)
  }
}

struct SpeechBar: View {
  @ObservedObject private var reader = SpokenText.shared
  var body: some View {
    if reader.speaking && reader.controls {
      HStack {
        Text(verbatim: reader.word).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        Menu {
          ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3], id: \.self) { rate in
            Button(rate.formatted() + "×") { reader.chooseRate(rate) }
          }
        } label: {
          Text(reader.rate.formatted() + "×").monospacedDigit()
        }
        Button(
          reader.paused ? "Resume" : "Pause",
          systemImage: reader.paused ? "play.fill" : "pause.fill"
        ) {
          if reader.paused { reader.resume() } else { reader.pause() }
        }
        Button("Stop", systemImage: "stop.fill") { reader.stop() }
      }.labelStyle(.iconOnly).padding(.horizontal).padding(.vertical, 6).background(.bar)
    }
  }
}
