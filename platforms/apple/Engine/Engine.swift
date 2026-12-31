// The engine through its interface in C, see platforms/engine-c/byo_engine.h.

import CoreGraphics
import Foundation

/// How large a widget wants to be
struct Measured {
  var size: CGSize
  /// It can be narrower than it wants to be, but not less than this.
  var minWidth: CGFloat?
}

private struct Question: Decodable {
  let name: String
  let props: [String: String]
}

/// What C gives back to us. It has to be there for longer than the engine.
private final class Callbacks: @unchecked Sendable {
  private let lock = NSLock()
  private var isWoken = false
  weak var engine: Engine?

  /// From any thread. One update is enough for all of them.
  func wake() {
    lock.lock()
    let isFirst = !isWoken
    isWoken = true
    lock.unlock()
    guard isFirst else { return }
    DispatchQueue.main.async {
      self.lock.lock()
      self.isWoken = false
      self.lock.unlock()
      MainActor.assumeIsolated { self.engine?.onWake() }
    }
  }
}

@MainActor final class Engine {
  private let raw: OpaquePointer
  private let callbacks: Callbacks
  private let decoder = JSONDecoder()
  private let encoder = JSONEncoder()
  var onWake: () -> Void = {}
  var onMeasure: (Widget) -> Measured = { _ in Measured(size: .zero) }

  /// `input` and `output` are file descriptors that belong to the engine from now on, or -1 for stdin and stdout.
  init?(input: Int, output: Int, types: [String], assets: String?) {
    let callbacks = Callbacks()
    let names: UnsafeMutablePointer<CChar>? = strdup(types.joined(separator: " "))
    let folder: UnsafeMutablePointer<CChar>? = assets.flatMap { strdup($0) }
    // San Francisco for all that we draw as well. With our own look, the engine takes no notice of it.
    let font: UnsafeMutablePointer<CChar>? = strdup("system-ui")
    defer {
      free(names)
      free(folder)
      free(font)
    }
    var options = ByoOptions()
    options.input = input
    options.output = output
    options.data = Unmanaged.passUnretained(callbacks).toOpaque()
    options.types = UnsafePointer(names)
    options.assets = UnsafePointer(folder)
    options.font = UnsafePointer(font)
    options.wake = { data in
      guard let data = data else { return }
      Unmanaged<Callbacks>.fromOpaque(data).takeUnretainedValue().wake()
    }
    options.measure = { data, json, to in
      guard let data = data, let json = json, let to = to else { return }
      let callbacks = Unmanaged<Callbacks>.fromOpaque(data).takeUnretainedValue()
      let asked = Data(bytes: json, count: strlen(json))
      // It asks during an update, which is on this thread.
      let measured: Measured = MainActor.assumeIsolated { callbacks.engine?.measure(asked) }
        ?? Measured(size: .zero)
      to.pointee.width = Float(measured.size.width)
      to.pointee.height = Float(measured.size.height)
      to.pointee.min_width = measured.minWidth.map { Float($0) } ?? -1
    }
    guard let raw = byo_engine_new(&options) else { return nil }
    self.raw = raw
    self.callbacks = callbacks
    callbacks.engine = self
  }

  private func measure(_ asked: Data) -> Measured {
    guard let question = try? decoder.decode(Question.self, from: asked) else {
      return Measured(size: .zero)
    }
    return onMeasure(Widget(name: question.name, props: question.props))
  }

  func input(_ input: Input) {
    guard let data = try? encoder.encode(input) else {
      log("input can't be sent: \(input.type)")
      return
    }
    let text = String(decoding: data, as: UTF8.self)
    _ = text.withCString { byo_engine_input(raw, $0) }
  }

  func update() -> Frame? {
    guard let text = byo_engine_update(raw) else { return nil }
    let data = Data(bytes: text, count: strlen(text))
    do {
      return try decoder.decode(Frame.self, from: data)
    } catch {
      log("a frame isn't understood: \(error)")
      return nil
    }
  }

  /// Seconds until an update is needed even if nothing happens
  var next: TimeInterval? {
    let left = byo_engine_next(raw)
    return left < 0 ? nil : Double(left) / 1000
  }

  var isOver: Bool { byo_engine_is_over(raw) }

  /// A picture, which only we have from now on
  func takePicture(_ id: UInt64) -> CGImage? {
    var picture = ByoPicture()
    guard byo_engine_image(raw, id, &picture), let pixels = picture.pixels else { return nil }
    let data = Data(bytes: pixels, count: Int(picture.size))
    byo_engine_free_image(raw, id)
    guard let provider = CGDataProvider(data: data as CFData),
      let space = CGColorSpace(name: CGColorSpace.sRGB)
    else { return nil }
    let width = Int(picture.width)
    return CGImage(
      width: width, height: Int(picture.height), bitsPerComponent: 8, bitsPerPixel: 32,
      bytesPerRow: width * 4, space: space,
      bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
      decode: nil, shouldInterpolate: true, intent: .defaultIntent)
  }

  /// The file of a font. It stays with the engine, so nothing is copied.
  func fontData(_ id: UInt64) -> Data? {
    var font = ByoFont()
    guard byo_engine_font(raw, id, &font), let bytes = font.bytes else { return nil }
    return Data(
      bytesNoCopy: UnsafeMutableRawPointer(mutating: bytes), count: Int(font.size),
      deallocator: .none)
  }
}

/// stdout is for the orchestrator.
func log(_ text: String) {
  FileHandle.standardError.write(Data("byo-apple: \(text)\n".utf8))
}
