#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkNotices() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<500 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }

      open("device-info", arguments: ["displays"])
      let host = current

      guard await wait({ host.window != nil }), sessionDefaults == nil else {
        return "notification isolation"
      }
      // The real controller attempts to write a report below an absent folder.
      let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        .appendingPathComponent("test.txt")
      host.send(["event": "select", "id": "ask", "props": ["paths": missing.path]])
      guard await wait({ host.notices.contains(where: { $0.key == "not-saved" }) }),
        let error = host.notices.first(where: { $0.key == "not-saved" }), error.banner,
        !error.title.isEmpty
      else { return "report failure \(host.issue) \(host.notices.map(\.key))" }
      error.close()
      func feed(_ value: String) {
        host.apply(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8))
      }
      let example =
        #"+notification job app="Device Info" summary="Exporting report" body="Preparing display information" icon=sf:doc.text progress=5 timeout=0 default { +action stop label=Cancel }"#
      feed(example)
      guard let first = host.notices.first, first.actions.first?.id == "stop", first.banner else {
        return "notification actions"
      }
      feed("@notification job progress=65")
      guard host.notices.first === first, first.node?["progress"] == "65" else {
        return "progress update"
      }
      try? await Task.sleep(for: .milliseconds(450))
      #if os(macOS)
        guard let window = host.desktopWindow else { return "notification window" }
      #endif
      do {
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
            let data = try await composedImage(window).representation(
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
            else { return "notice capture" }
          }

        #endif
      } catch { return "notice capture \(error)" }

      first.close()
      feed("@notification job progress=99")
      guard !host.notices.contains(where: { $0.key == "job" }) else {
        return "repeated announcement"
      }
      feed(example)
      guard let second = host.notices.first, second !== first, second.key == "job" else {
        return "replacement"
      }
      first.close()
      guard host.notices.first === second else { return "stale callback" }
      second.activate("stop")
      guard !second.banner else { return "button action" }
      feed("-notification job")
      guard !host.notices.contains(where: { $0.key == "job" }) else { return "withdrawal" }
      let service = NoticeService.shared
      let original = service.quiet
      defer { service.quiet = original }
      service.quiet = true
      feed(
        "+notification quiet summary=Quiet +notification important summary=Important urgency=critical"
      )
      guard host.notices.first(where: { $0.key == "quiet" })?.banner == false,
        host.notices.first(where: { $0.key == "important" })?.banner == true
      else { return "quiet mode" }
      feed("-notification quiet -notification important")
      service.quiet = false
      feed("+notification temp summary=Temporary timeout=150 transient")
      guard let temp = host.notices.first, temp.key == "temp" else { return "transient" }
      guard await wait({ !host.notices.contains(where: { $0.key == "temp" }) }) else {
        return "expiry"
      }
      return nil
    }
  }
#endif
