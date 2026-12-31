import ImageIO
import PhotosUI
import SwiftUI

enum SampleFile {
  static func decode(_ source: CGImageSource?) throws -> CGImage {
    guard let source,
      let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any],
      let width = props[kCGImagePropertyPixelWidth as String] as? Int,
      let height = props[kCGImagePropertyPixelHeight as String] as? Int,
      width > 0, height > 0, width <= 48_000_000 / height
    else { throw CocoaError(.fileReadCorruptFile) }
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: max(width, height),
      kCGImageSourceShouldCacheImmediately: true,
    ]
    guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
      throw CocoaError(.fileReadCorruptFile)
    }
    return image
  }
  static func load(_ url: URL) async throws -> CGImage {
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    return try decode(CGImageSourceCreateWithURL(url as CFURL, nil))
  }
  static func load(_ item: PhotosPickerItem) async throws -> CGImage {
    guard let data = try await item.loadTransferable(type: Data.self) else {
      throw CocoaError(.fileReadUnknown)
    }
    return try decode(CGImageSourceCreateWithData(data as CFData, nil))
  }
}

struct PixelTool: View {
  @ObservedObject var sampler: PixelSampler
  var body: some View {
    Group {
      if sampler.running {
        Button("Stop Sampling", systemImage: "stop.circle.fill") { sampler.stop() }
          .help("Stop Sampling")
      } else {
        Menu {
          if sampler.image != nil {
            Button("Sample Current Image", systemImage: "scope") { sampler.picking = true }
          }
          Button("Open Image…", systemImage: "folder") { sampler.files = true }
          Button("Choose Photo…", systemImage: "photo") { sampler.photos = true }
          #if os(macOS)
            Divider()
            Button("Sample Screen…", systemImage: "display") { sampler.confirm = true }
          #endif
        } label: {
          Label("Sample Color", systemImage: "eyedropper")
        }.disabled(sampler.loading).help("Sample Color")
      }
    }
  }
}

struct PixelPresentation: View {
  let host: Host
  @ObservedObject var sampler: PixelSampler
  @State private var photo: PhotosPickerItem?
  private func open(_ source: @escaping () async throws -> CGImage) {
    sampler.loading = true
    Task {
      defer { sampler.loading = false }
      do {
        sampler.choose(try await source())
        sampler.picking = true
      } catch { sampler.error = error.localizedDescription }
    }
  }
  var body: some View {
    Color.clear.allowsHitTesting(false)
      .photosPicker(isPresented: $sampler.photos, selection: $photo, matching: .images)
      .fileImporter(isPresented: $sampler.files, allowedContentTypes: [.image]) { result in
        open { try await SampleFile.load(result.get()) }
      }
      .onChange(of: photo) {
        if let photo {
          self.photo = nil
          open { try await SampleFile.load(photo) }
        }
      }
      .sheet(isPresented: $sampler.picking) {
        PixelCanvas(sampler: sampler)
      }
      .alert(
        "Couldn’t Sample Color",
        isPresented: Binding(get: { sampler.error != nil }, set: { if !$0 { sampler.error = nil } })
      ) {
        Button("OK") { sampler.error = nil }
      } message: {
        Text(verbatim: sampler.error ?? "")
      }
      #if os(macOS)
        .confirmationDialog("Sample the screen under the pointer?", isPresented: $sampler.confirm) {
          Button("Start Sampling") { sampler.startScreen(in: host.desktopWindow) }
        } message: {
          Text(
            "The active app will receive pixels near the pointer or locked coordinates until you stop sampling or leave this window."
          )
        }
      #endif
  }
}

struct PixelCanvas: View {
  @ObservedObject var sampler: PixelSampler
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    NavigationStack {
      if let image = sampler.image {
        VStack(spacing: 16) {
          GeometryReader { proxy in
            let width = CGFloat(image.width)
            let height = CGFloat(image.height)
            let scale = max(0.0001, min(proxy.size.width / width, proxy.size.height / height))
            let size = CGSize(width: width * scale, height: height * scale)
            let point = sampler.point
            Image(decorative: image, scale: 1)
              .resizable().interpolation(.none)
              .frame(width: size.width, height: size.height)
              .background(.white)
              .overlay(alignment: .topLeading) {
                Image(systemName: "scope").font(.largeTitle)
                  .foregroundStyle(.white).shadow(color: .black, radius: 2)
                  .position(x: (point.x + 0.5) * scale, y: (point.y + 0.5) * scale)
                  .allowsHitTesting(false)
              }
              .contentShape(Rectangle())
              .gesture(
                DragGesture(minimumDistance: 0).onChanged { value in
                  sampler.move(CGPoint(x: value.location.x / scale, y: value.location.y / scale))
                }
              )
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          }
          HStack(spacing: 8) {
            if let sample = PixelSquare.read(image, at: sampler.point, size: 1) {
              Circle().fill(Color.resolve("#" + sample.hex) ?? .clear)
                .frame(width: 24, height: 24).overlay(Circle().stroke(.secondary))
              Text(verbatim: "#" + sample.hex.uppercased()).monospaced()
              Spacer()
              Text(verbatim: "\(sample.x), \(sample.y)").monospacedDigit().foregroundStyle(
                .secondary)
            }
          }
          HStack {
            nudge("Move Left", "arrow.left", -1, 0, .leftArrow)
            nudge("Move Up", "arrow.up", 0, -1, .upArrow)
            nudge("Move Down", "arrow.down", 0, 1, .downArrow)
            nudge("Move Right", "arrow.right", 1, 0, .rightArrow)
          }.buttonStyle(.bordered).labelStyle(.iconOnly)
        }
        .padding()
        .navigationTitle("Sample Color")
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
        #if os(iOS)
          .navigationBarTitleDisplayMode(.inline)
        #endif
      }
    }
    #if os(macOS)
      .frame(minWidth: 400, idealWidth: 540, minHeight: 350, idealHeight: 450)
    #endif
  }
  private func nudge(
    _ title: LocalizedStringKey, _ symbol: String, _ dx: CGFloat, _ dy: CGFloat,
    _ key: KeyEquivalent
  ) -> some View {
    Button(title, systemImage: symbol) {
      sampler.move(CGPoint(x: sampler.point.x + dx, y: sampler.point.y + dy))
    }.keyboardShortcut(key, modifiers: [])
  }
}
