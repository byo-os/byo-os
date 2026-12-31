#if os(iOS)
  import SwiftUI
  import QuickLook
  import UniformTypeIdentifiers

  struct ScreenshotPNG: FileDocument {
    static let readableContentTypes: [UTType] = [.png]
    let data: Data
    init(_ image: UIImage) throws {
      guard let bytes = image.pngData() else { throw CocoaError(.fileWriteUnknown) }
      data = bytes
    }
    init(configuration: ReadConfiguration) throws {
      guard let bytes = configuration.file.regularFileContents, UIImage(data: bytes) != nil else {
        throw CocoaError(.fileReadCorruptFile)
      }
      data = bytes
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
      FileWrapper(regularFileWithContents: data)
    }
  }

  // Quick Look owns the editing UI. Only the disposable PNG belongs to the
  // preview controller. A late write must never replace a newer capture.
  @MainActor
  final class ScreenshotEditor: NSObject, ObservableObject, QLPreviewControllerDataSource,
    @MainActor QLPreviewControllerDelegate
  {
    @Published var export: ScreenshotPNG?
    @Published var error: String?
    @Published private(set) var original: UIImage?
    private weak var library: Library?
    private weak var source: UIImage?
    private(set) var file: URL?
    private weak var preview: QLPreviewController?

    func reset() {
      original = nil
      export = nil
      error = nil
      cleanup()
    }
    private func cleanup() {
      if let file { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
      file = nil
      preview = nil
      source = nil
      library = nil
    }
    func update(_ image: UIImage, in library: Library) {
      if original == nil { original = library.screenshot }
      library.screenshot = image
    }
    func revert(in library: Library) {
      guard let original else { return }
      library.screenshot = original
      self.original = nil
    }
    func crop(_ rect: CGRect, in library: Library) {
      guard let shot = library.screenshot, !rect.isEmpty,
        let cropped = shot.cgImage?.cropping(to: rect.integral)
      else { return }
      update(UIImage(cgImage: cropped, scale: shot.scale, orientation: .up), in: library)
    }
    func save(_ shot: UIImage) {
      do { export = try ScreenshotPNG(shot) } catch { self.error = error.localizedDescription }
    }
    func copy(_ shot: UIImage) {
      do { NativeClipboard.writePNG(try ScreenshotPNG(shot).data) } catch {
        self.error = error.localizedDescription
      }
    }
    func markup(in library: Library) {
      guard let shot = library.screenshot, let presenter = library.sceneWindow?.rootViewController,
        presenter.presentedViewController == nil, preview == nil
      else { return }
      do {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(
          UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let url = folder.appendingPathComponent("Screenshot.png")
        file = url
        try ScreenshotPNG(shot).data.write(to: url, options: [.atomic, .completeFileProtection])
        self.library = library
        source = shot
        let controller = QLPreviewController()
        preview = controller
        controller.dataSource = self
        controller.delegate = self
        controller.modalPresentationStyle = .fullScreen
        presenter.present(controller, animated: true)
      } catch {
        cleanup()
        self.error = error.localizedDescription
      }
    }
    func numberOfPreviewItems(in controller: QLPreviewController) -> Int {
      controller === preview && file != nil ? 1 : 0
    }
    func previewController(_ controller: QLPreviewController, previewItemAt index: Int)
      -> QLPreviewItem
    {
      (file ?? URL(fileURLWithPath: "/dev/null")) as NSURL
    }
    func previewController(
      _ controller: QLPreviewController, editingModeFor previewItem: QLPreviewItem
    ) -> QLPreviewItemEditingMode {
      controller === preview ? .updateContents : .disabled
    }
    func previewController(
      _ controller: QLPreviewController, didUpdateContentsOf previewItem: QLPreviewItem
    ) {
      if let file { applyEdit(file, from: controller) }
    }
    func previewController(
      _ controller: QLPreviewController, didSaveEditedCopyOf previewItem: QLPreviewItem, at url: URL
    ) {
      applyEdit(url, from: controller)
    }
    private func applyEdit(_ file: URL, from controller: QLPreviewController) {
      guard controller === preview, let library, let source, source === library.screenshot
      else { return }
      guard let bytes = try? Data(contentsOf: file),
        let result = UIImage(data: bytes, scale: source.scale)
      else {
        error = CocoaError(.fileReadCorruptFile).localizedDescription
        return
      }
      update(result, in: library)
      self.source = result
    }
    func previewControllerDidDismiss(_ controller: QLPreviewController) {
      if controller === preview { cleanup() }
    }
  }

  struct ScreenshotResult: View {
    @EnvironmentObject var library: Library
    @ObservedObject var editor: ScreenshotEditor
    let shot: UIImage
    let image: CGImage
    @Environment(\.displayScale) private var displayScale
    @State private var edit: CropEdit?
    @State private var confirmDiscard = false
    var body: some View {
      Group {
        if let value = Binding($edit) {
          CropSurface(image: image, round: false, edit: value)
            .padding()
            .toolbar {
              ToolbarItem(placement: .cancellationAction) {
                Button("Cancel", role: .cancel) { edit = nil }
              }
              ToolbarItem(placement: .confirmationAction) {
                Button("Crop") {
                  editor.crop(value.wrappedValue.area, in: library)
                  edit = nil
                }.disabled(value.wrappedValue.area.isEmpty)
              }
            }
        } else {
          Image(uiImage: shot).resizable().scaledToFit()
            .overlay {
              Rectangle().strokeBorder(Color(uiColor: .separator), lineWidth: 1 / displayScale)
            }
            .accessibilityLabel("Screenshot")
            .padding()
            .toolbar {
              ToolbarItem(placement: .primaryAction) {
                Menu {
                  Button("Save to Files…", systemImage: "folder") { editor.save(shot) }
                  Button("Copy", systemImage: "doc.on.doc") { editor.copy(shot) }
                    .keyboardShortcut("c")
                  if editor.original != nil {
                    Button("Revert to Original", systemImage: "arrow.uturn.backward") {
                      editor.revert(in: library)
                    }
                  }
                } label: {
                  Label("Save", systemImage: "square.and.arrow.down")
                }
              }
              ToolbarItemGroup(placement: .bottomBar) {
                Button("Discard", systemImage: "trash", role: .destructive) {
                  confirmDiscard = true
                }
                .confirmationDialog("Discard Screenshot?", isPresented: $confirmDiscard) {
                  Button("Discard Screenshot", role: .destructive) {
                    editor.reset()
                    library.screenshot = nil
                  }
                }
                Spacer()
                Button("Crop", systemImage: "crop") { edit = CropEdit(image) }
                Spacer()
                Button("Preview and Mark Up", systemImage: "pencil.tip.crop.circle") {
                  editor.markup(in: library)
                }
                Spacer()
                ShareLink(
                  item: Image(uiImage: shot),
                  preview: SharePreview("Screenshot", image: Image(uiImage: shot)))
              }
            }
        }
      }
      .fileExporter(
        isPresented: Binding(
          get: { editor.export != nil }, set: { if !$0 { editor.export = nil } }),
        document: editor.export, contentType: .png, defaultFilename: "Screenshot"
      ) { result in
        if case .failure(let error) = result { editor.error = error.localizedDescription }
      }
      .alert(
        "Screenshot",
        isPresented: Binding(get: { editor.error != nil }, set: { if !$0 { editor.error = nil } })
      ) {
        Button("OK") { editor.error = nil }
      } message: {
        Text(verbatim: editor.error ?? "")
      }
    }
  }
#endif
