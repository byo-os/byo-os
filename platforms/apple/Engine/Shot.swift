// For tests: a picture of the first window, once nothing has changed in it for a while. `BYO_HOST_SHOT` says where to.

import Foundation

@MainActor final class Shot {
  private let path: String
  private let endsAfter: Bool
  private var timer: Timer?
  private var isDone = false
  /// When something has changed for the first time
  private var first: Date?

  init?() {
    let all: [String: String] = ProcessInfo.processInfo.environment
    guard let path = all["BYO_HOST_SHOT"], !path.isEmpty else { return nil }
    self.path = path
    endsAfter = all["BYO_HOST_SHOT_EXIT"] == "1"
  }

  /// Something has changed. `picture` makes a PNG of what is there then.
  func wait(_ picture: @escaping @MainActor () -> Data?) {
    guard !isDone else { return }
    // Some things always move.
    let since = first ?? Date()
    first = since
    if timer?.isValid == true, Date().timeIntervalSince(since) > 10 { return }
    timer?.invalidate()
    let new = Timer(timeInterval: 0.7, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.write(picture()) }
    }
    RunLoop.main.add(new, forMode: .common)
    timer = new
  }

  private func write(_ data: Data?) {
    isDone = true
    var isWritten = false
    if let data = data {
      do {
        try data.write(to: URL(fileURLWithPath: path), options: .atomic)
        isWritten = true
      } catch {
        log("the picture can't be written: \(error.localizedDescription)")
      }
    } else {
      log("there is no picture of the window")
    }
    if endsAfter { exit(isWritten ? 0 : 1) }
  }
}
