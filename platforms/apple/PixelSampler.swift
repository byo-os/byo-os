import ImageIO
import SwiftUI

#if os(macOS)
  import ScreenCaptureKit
#endif

// A single protocol sample. Keep unavailable pixels outside the source
// distinct from actual black pixels, including at multi-display edges.
struct PixelSquare: Equatable {
  let x, y, size: Int
  let scale: CGFloat
  let hex: String

  static func read(
    _ image: CGImage, at point: CGPoint, size: Int, position: CGPoint? = nil,
    scale: CGFloat = 1
  ) -> Self? {
    guard (1...33).contains(size), !size.isMultiple(of: 2) else { return nil }
    let rect = CGRect(
      x: Int(point.x) - size / 2, y: Int(point.y) - size / 2, width: size, height: size)
    let clip = rect.intersection(CGRect(x: 0, y: 0, width: image.width, height: image.height))
    var bytes = [UInt8](repeating: 0, count: size * size * 4)
    if !clip.isEmpty {
      guard let crop = image.cropping(to: clip), let space = CGColorSpace(name: CGColorSpace.sRGB)
      else { return nil }
      let ok = bytes.withUnsafeMutableBytes { buffer -> Bool in
        guard
          let ctx = CGContext(
            data: buffer.baseAddress, width: size, height: size, bitsPerComponent: 8,
            bytesPerRow: size * 4, space: space,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
              | CGBitmapInfo.byteOrder32Big.rawValue)
        else { return false }
        let area = CGRect(
          x: clip.minX - rect.minX, y: rect.maxY - clip.maxY, width: clip.width, height: clip.height
        )
        ctx.setFillColor(gray: 1, alpha: 1)
        ctx.fill(area)
        ctx.interpolationQuality = .none
        ctx.draw(crop, in: area)
        return true
      }
      guard ok else { return nil }
    }
    let digits = Array("0123456789abcdef".utf8)
    var result = [UInt8]()
    result.reserveCapacity(size * size * 6)
    for i in stride(from: 0, to: bytes.count, by: 4) {
      if bytes[i + 3] == 0 {
        result.append(contentsOf: "......".utf8)
        continue
      }
      for channel in bytes[i...i + 2] {
        result.append(digits[Int(channel >> 4)])
        result.append(digits[Int(channel & 15)])
      }
    }
    let location = position ?? point
    return Self(
      x: Int(location.x), y: Int(location.y), size: size, scale: scale,
      hex: String(decoding: result, as: UTF8.self))
  }
}

@MainActor final class PixelSampler: ObservableObject {
  private weak var channel: Channel?
  @Published var image: CGImage?
  @Published var point = CGPoint.zero
  @Published var error: String?
  @Published var files = false
  @Published var photos = false
  @Published var confirm = false
  @Published var loading = false
  @Published var picking = false
  @Published private(set) var running = false
  private var previous: PixelSquare?
  private var revision: UInt64 = 0
  private var task: Task<Void, Never>?
  private struct Request {
    let seq: UInt64
    let size: Int
    let x, y: Int?
    let since, last: String?
    func location(_ cursor: CGPoint) -> CGPoint {
      CGPoint(x: x ?? Int(cursor.x.rounded(.down)), y: y ?? Int(cursor.y.rounded(.down)))
    }
  }
  private var pending: Request?
  init(_ channel: Channel) { self.channel = channel }

  func request(_ fields: [String: String]) {
    guard let seq = UInt64(fields["seq"] ?? "") else { return }
    let size = Int(fields["size"] ?? "1") ?? 0
    guard (1...33).contains(size), !size.isMultiple(of: 2) else {
      send(seq, "error=invalid")
      return
    }
    func axis(_ name: String) -> Int? { fields[name].flatMap(Int32.init).map(Int.init) }
    pending = Request(
      seq: seq, size: size, x: axis("x"), y: axis("y"), since: fields["since"], last: fields["last"]
    )
    sampleImage()
  }
  private func send(_ seq: UInt64, _ fields: String) {
    // All output fields are numbers, literal error tokens or hex/dot runs.
    channel?.write(Data("\u{1b}_B.pixels \(seq) \(fields)\n\u{1b}\\".utf8))
  }
  private func deliver(_ square: PixelSquare, to request: Request) {
    guard pending?.seq == request.seq else { return }
    let at = "\(square.x) \(square.y)"
    if square != previous {
      revision &+= 1
      previous = square
    }
    if request.since == String(revision), request.last == at { return }
    pending = nil
    send(
      request.seq,
      "x=\(square.x) y=\(square.y) size=\(square.size) scale=\(square.scale) time=\(revision) pixels=\"\(square.hex)\""
    )
  }

  func choose(_ source: CGImage) {
    stop()
    image = source
    move(CGPoint(x: source.width / 2, y: source.height / 2))
  }
  func move(_ target: CGPoint) {
    guard let image else { return }
    point = CGPoint(
      x: min(CGFloat(image.width - 1), max(0, floor(target.x))),
      y: min(CGFloat(image.height - 1), max(0, floor(target.y))))
    sampleImage()
  }
  private func sampleImage() {
    guard let image, !running, let request = pending,
      let square = PixelSquare.read(image, at: request.location(point), size: request.size)
    else { return }
    deliver(square, to: request)
  }
  func stop() {
    task?.cancel()
    task = nil
    if running { running = false }
  }

  #if os(macOS)
    func startScreen(in owner: NSWindow?) {
      stop()
      guard let owner else { return }
      image = nil
      running = true
      task = Task { [weak self, weak owner] in
        do {
          let displays = try await SCShareableContent.excludingDesktopWindows(
            false, onScreenWindowsOnly: true
          ).displays
          while !Task.isCancelled, let self, self.running {
            guard NSApp.isActive, let window = owner, window.isKeyWindow, window.isVisible,
              !window.isMiniaturized
            else {
              self.stop()
              return
            }
            if let request = self.pending {
              let pointer = NSEvent.mouseLocation
              let cursor = CGPoint(
                x: pointer.x, y: (NSScreen.screens.first?.frame.maxY ?? 0) - pointer.y)
              let at = request.location(cursor)
              if let screen = displays.first(where: { $0.frame.contains(at) }) {
                let filter = SCContentFilter(display: screen, excludingWindows: [])
                let scale = CGFloat(filter.pointPixelScale)
                let local = CGPoint(
                  x: floor((at.x - screen.frame.minX) * scale),
                  y: floor((at.y - screen.frame.minY) * scale))
                let side = CGFloat(request.size)
                let bounds = CGRect(
                  origin: .zero,
                  size: CGSize(
                    width: screen.frame.width * scale, height: screen.frame.height * scale))
                let area = CGRect(
                  x: local.x - floor(side / 2), y: local.y - floor(side / 2), width: side,
                  height: side
                ).intersection(bounds)
                guard !area.isEmpty, scale > 0 else { throw CocoaError(.fileReadUnknown) }
                let config = SCStreamConfiguration()
                config.sourceRect = area.applying(
                  CGAffineTransform(scaleX: 1 / scale, y: 1 / scale))
                config.width = Int(area.width)
                config.height = Int(area.height)
                config.showsCursor = false
                let patch = try await SCScreenshotManager.captureImage(
                  contentFilter: filter, configuration: config)
                try Task.checkCancellation()
                guard NSApp.isActive, window.isKeyWindow, window.isVisible, !window.isMiniaturized
                else {
                  self.stop()
                  return
                }
                let center = CGPoint(x: local.x - area.minX, y: local.y - area.minY)
                if let square = PixelSquare.read(
                  patch, at: center, size: request.size, position: at, scale: scale)
                {
                  self.deliver(square, to: request)
                }
              } else {
                self.pending = nil
                self.send(request.seq, "error=outside")
              }
            }
            try await Task.sleep(for: .milliseconds(70))
          }
        } catch {
          guard !Task.isCancelled else { return }
          self?.stop()
          self?.error = error.localizedDescription
        }
      }
    }
  #endif
}
