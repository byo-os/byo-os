#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkTasks() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<500 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }

      let script =
        #"printf '\033]2;Building project\007\033]9;4;1;40\007'; read -r line; printf '\033]9;4;0\007'; read -r end"#
      open("terminal", arguments: ["-e", "/bin/sh", "-c", script])
      let host = current
      let center = Activities.shared
      guard await wait({ center.items.contains { $0.owner === host && $0.fraction == 0.4 } }),
        let first = center.items.first(where: { $0.owner === host }),
        let tty = host.nodes.values.first(where: { $0.kind == "tty" }),
        first.actions.contains("cancel")
      else {
        return "terminal progress " + host.issue + " "
          + String(describing: host.nodes.values.filter { $0.kind == "task" }.map(\.props))
      }
      func feed(_ value: String) {
        host.apply(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8))
      }
      feed(#"+task example title="Copying files" done=0 total=120 unit=files can="pause cancel""#)
      guard let second = center.items.last, second.fraction == 0,
        second.actions == ["pause", "cancel"]
      else { return "task capabilities" }
      feed("@task example done=45 state=paused")
      guard second.actions == ["resume", "cancel"], second.fraction == 0.375 else {
        return "paused task"
      }
      try? await Task.sleep(for: .milliseconds(600))
      #if os(macOS)
        let before = NSApp.windows.filter(\.isVisible)
      #endif
      host.showActivities = true
      try? await Task.sleep(for: .milliseconds(900))
      #if os(macOS)
        guard
          let window = NSApp.windows.first(where: {
            $0.isVisible && !before.contains($0) && $0.frame.width >= 350
          })
        else {
          return "task popover "
            + String(describing: NSApp.windows.filter(\.isVisible).map(\.frame))
        }
      #endif
      #if targetEnvironment(simulator)
        guard center.panelSize.width >= 270, center.panelSize.height >= 220 else {
          return "task panel geometry " + String(describing: center.panelSize)
        }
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
            else { return "task capture" }
          }

        #endif
      } catch { return "task capture \(error)" }

      host.showActivities = false
      feed("@task example state=failed")
      guard second.actions == ["close"] else { return "failed task" }
      second.perform("close")
      feed("-task example")
      feed("+task example title=New state=done")
      second.perform("close")
      guard center.items.count == 2 else { return "stale close" }
      let service = Provider("fonts")
      func relay(_ frame: String) {
        service.route(0, Data("\u{1b}_B\(frame)\n\u{1b}\\".utf8))
      }
      relay("+task example title=Import total=2000 unit=bytes done=0")
      relay("@task example done=500 eta=4")
      guard center.items.count == 3, let job = center.items.last,
        job.owner === service.daemon, job.fraction == 0.25, !job.detail.isEmpty
      else { return "provider task collision" }
      relay("-task example")
      guard center.items.count == 2 else { return "provider withdrawal" }
      host.ttyInput(tty, "keydown", ["key": "Enter"])
      guard await wait({ !center.items.contains(where: { $0 === first }) }) else {
        return "terminal completion"
      }
      guard await wait({ center.items.isEmpty }) else { return "auto close" }
      return nil
    }
  }
#endif
