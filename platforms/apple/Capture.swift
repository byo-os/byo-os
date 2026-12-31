import SwiftUI

/// The controller only asks the system to show its capture tool. Recording
/// and sharing always require a user action in the foreground.
struct Capture: View {
  @EnvironmentObject var library: Library
  @EnvironmentObject var host: Host
  #if os(macOS)
    @State private var message = ""
    var body: some View {
      VStack(spacing: 16) {
        Image(systemName: "camera.viewfinder").font(.largeTitle)
        Button("Open Screenshot") {
          let app = URL(fileURLWithPath: "/System/Applications/Utilities/Screenshot.app")
          NSWorkspace.shared.openApplication(at: app, configuration: .init()) { _, error in
            if let error { message = error.localizedDescription }
          }
        }.keyboardShortcut(.defaultAction)
        if !message.isEmpty { Text(message) }
      }.padding()
    }
  #else
    @State private var delay = 5
    @State private var query = ""
    var body: some View {
      if let shot = library.screenshot, let image = shot.cgImage {
        ScreenshotResult(editor: library.captureEditor, shot: shot, image: image)
      } else {
        List {
          Section {
            Picker("Timer", systemImage: "timer", selection: $delay) {
              ForEach([3, 5, 10], id: \.self) { seconds in Text("\(seconds) seconds").tag(seconds) }
            }
          } footer: {
            Text("Choose a BYO app to capture its window. Switching apps cancels the timer.")
          }
          Section("Capture Window") {
            ForEach(
              catalog.keys.filter { name in
                name != host.name && apps[name] != nil
                  && (query.isEmpty
                    || (catalog[name]?["Name"] ?? name).localizedCaseInsensitiveContains(query))
              }.sorted { (catalog[$0]?["Name"] ?? $0) < (catalog[$1]?["Name"] ?? $1) }, id: \.self
            ) { name in
              Button {
                library.capture(name, from: host, delay: delay)
              } label: {
                Label(
                  catalog[name]?["Name"] ?? name, systemImage: catalog[name]?["Symbol"] ?? "app")
              }
            }
          }
        }.searchable(text: $query)
      }
    }
  #endif
}
