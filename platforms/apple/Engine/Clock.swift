// Says when the display is ready for the next frame, while something moves.

import Foundation
import QuartzCore

#if os(macOS)
  import AppKit
#endif

@MainActor final class Clock: NSObject {
  private var link: CADisplayLink?
  /// Without a display
  private var timer: Timer?
  var onFrame: () -> Void = {}

  var isRunning: Bool { link != nil || timer != nil }

  func start() {
    guard !isRunning else { return }
    #if os(macOS)
      link = NSScreen.main?.displayLink(target: self, selector: #selector(tick))
    #else
      link = CADisplayLink(target: self, selector: #selector(tick))
    #endif
    if let link = link {
      // Also while someone drags or resizes something
      link.add(to: .main, forMode: .common)
      return
    }
    let new = Timer(
      timeInterval: 1.0 / 60, target: self, selector: #selector(tick), userInfo: nil, repeats: true)
    RunLoop.main.add(new, forMode: .common)
    timer = new
  }

  func stop() {
    link?.invalidate()
    link = nil
    timer?.invalidate()
    timer = nil
  }

  @objc private func tick() { onFrame() }
}
