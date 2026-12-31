#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Host {
    static func checkObservation() -> String? {
      let host = Host()
      host.channel = Channel()
      func feed(_ command: String) {
        host.apply(Data("\u{1b}_B\(command)\n\u{1b}\\".utf8))
      }
      for section in 0..<100 {
        let buttons = (0..<100).map { "+button item-\(section * 100 + $0) label=Start" }
        feed("+app-window w { +view row-\(section) { \(buttons.joined(separator: "\n")) } }")
      }
      guard host.nodes.count == 10101 else { return "large tree \(host.nodes.count) \(host.issue)" }
      // Track each reader independently. Swift Observation callbacks fire
      // once per registration, synchronously on the mutating thread.
      final class Hits: @unchecked Sendable {
        var ids: [String] = []
      }
      let hits = Hits()
      for id in host.nodes.keys {
        _ = withObservationTracking {
          host.nodes[id]
        } onChange: {
          hits.ids.append(id)
        }
      }
      _ = withObservationTracking {
        host.nodes.matching("toolbar")
      } onChange: {
        hits.ids.append("toolbar-index")
      }
      withObservationTracking {
        _ = host.search
        _ = host.windowTabs
        if let window = host.window { _ = host.stack(window) }
      } onChange: {
        hits.ids.append("window-navigation")
      }
      var broadcasts = 0
      let subscription = host.objectWillChange.sink { broadcasts += 1 }
      defer { subscription.cancel() }
      feed("@button item-9930 variant=primary")
      guard hits.ids == ["item-9930"], host.nodes["item-9930"]?["variant"] == "primary",
        broadcasts == 0
      else { return "style invalidations \(hits.ids.prefix(5)) \(broadcasts)" }
      hits.ids.removeAll()
      feed("-button item-9931")
      guard hits.ids.sorted() == ["item-9931", "row-99"], broadcasts == 0,
        host.nodes["row-99"]?.children.count == 99
      else { return "removal invalidations \(hits.ids.prefix(5)) \(broadcasts)" }
      hits.ids.removeAll()
      _ = withObservationTracking {
        host.nodes["new-bar"]
      } onChange: {
        hits.ids.append("new-bar")
      }
      feed("+app-window w { +view row-99 { +toolbar new-bar } }")
      guard hits.ids.sorted() == ["new-bar", "toolbar-index"], broadcasts == 0,
        host.nodes.matching("toolbar").first?.id == "new-bar"
      else { return "insertion invalidations \(hits.ids.prefix(5))" }
      return nil
    }
  }
#endif
