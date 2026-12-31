import PhotosUI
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
    // An app can't take pictures of others here. The buttons of the device do
    // that, and this one crops, marks up and saves what they made.
    @State private var chosen: PhotosPickerItem?
    @State private var message = ""
    var body: some View {
      if let shot = library.screenshot, let image = shot.cgImage {
        ScreenshotResult(editor: library.captureEditor, shot: shot, image: image)
      } else {
        ContentUnavailableView {
          Label("No Screenshot", systemImage: "camera.viewfinder")
        } description: {
          Text(message.isEmpty ? "Choose a screenshot to crop, mark up or save." : message)
        } actions: {
          PhotosPicker("Choose Screenshot", selection: $chosen, matching: .screenshots)
            .buttonStyle(.borderedProminent)
        }
        .onChange(of: chosen) { _, item in
          guard let item else { return }
          Task { @MainActor in
            defer { chosen = nil }
            do {
              guard let data = try await item.loadTransferable(type: Data.self),
                library.show(data)
              else { throw CocoaError(.fileReadCorruptFile) }
              message = ""
            } catch { message = error.localizedDescription }
          }
        }
      }
    }
  #endif
}

#if os(iOS)
  extension Library {
    /// Edit this picture. Returns whether it is one.
    func show(_ data: Data) -> Bool {
      guard let image = UIImage(data: data) else { return false }
      captureEditor.reset()
      screenshot = image
      return true
    }
  }
#endif
