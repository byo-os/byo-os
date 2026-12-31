#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import WebKit

  @MainActor extension Browsing {
    func checkTransfers(_ port: UInt16) async -> String? {
      func wait(_ check: () -> Bool) async -> Bool {
        for _ in 0..<240 {
          if check() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      func fetch(_ path: String) async -> Download? {
        let page = web
        let queue = transfers
        let count = queue.items.count
        let url = URL(string: "http://127.0.0.1:\(port)/" + path)!
        page.startDownload(using: URLRequest(url: url)) { task in queue.receive(task, page: page) }
        guard await wait({ queue.items.count == count + 1 && queue.items.last?.phase == .offered })
        else { return nil }
        return queue.items.last
      }
      func matches(_ item: Download, byte: UInt8) -> Bool {
        guard let url = item.ready, let content = try? Data(contentsOf: url) else { return false }
        return content == Data(repeating: byte, count: 1024 * 1024)
      }
      guard Download.filename("../sample.bin") == "sample.bin",
        Download.filename("..") == "Download",
        let first = await fetch("slow"), let second = await fetch("quick"),
        first.name == "sample.bin", second.name == first.name
      else { return "concurrent offers" }
      first.accept()
      second.accept()
      guard await wait({ (first.progress?.completedUnitCount ?? 0) > 0 && second.ready != nil }),
        matches(second, byte: 2), first.phase == .running, first.canRetry
      else { return "concurrent progress" }
      first.pause()
      guard await wait({ first.phase == .paused }), first.canResume else { return "pause data" }
      first.restart()
      guard await wait({ first.ready != nil || first.phase == .failed }),
        matches(first, byte: 1), first.ready != second.ready
      else { return "resume " + (first.errorMessage ?? "payload") }
      guard let rejected = await fetch("reject") else { return "third offer" }
      rejected.clear()
      guard transfers.items.count == 2 else { return "discard offer" }
      guard let fallback = await fetch("restart") else { return "restart offer" }
      fallback.accept()
      guard await wait({ (fallback.progress?.completedUnitCount ?? 0) > 0 }) else {
        return "restart progress"
      }
      fallback.pause()
      guard await wait({ fallback.phase == .paused }) else { return "restart pause" }
      fallback.restart()
      guard await wait({ fallback.ready != nil || fallback.phase == .failed }),
        matches(fallback, byte: 2), let result = fallback.ready
      else { return "restart " + (fallback.errorMessage ?? "payload") }
      fallback.clear()
      guard !FileManager.default.fileExists(atPath: result.path) else { return "restart cleanup" }
      add(privateTab: true)
      guard transfers.items.isEmpty, let hidden = await fetch("private") else {
        return "private offer"
      }
      hidden.accept()
      guard await wait({ hidden.ready != nil }), let staged = hidden.ready else {
        return "private staging"
      }
      close()
      guard privateDownloads.items.isEmpty, !FileManager.default.fileExists(atPath: staged.path),
        transfers.items.count == 2, matches(first, byte: 1), matches(second, byte: 2)
      else { return "private cleanup" }
      return nil
    }
  }
#endif
