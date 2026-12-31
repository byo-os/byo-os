#if targetEnvironment(simulator)
  import QuickLook
  import SwiftUI

  @MainActor extension Library {
    func checkScreenshot() async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(75))
        }
        return false
      }
      guard environment["BYO_CHECK"] == "screenshot" else { return "isolation" }
      defer { UIPasteboard.remove(withName: NativeClipboard.board.name) }
      open("screenshot")
      guard await wait({ self.current.captureMode == "window" }) else { return "service" }
      // The picker of the system runs outside of the app. Begin with what it returns.
      let picture = UIGraphicsImageRenderer(size: CGSize(width: 390, height: 844)).image {
        UIColor.systemTeal.setFill()
        $0.fill(CGRect(x: 0, y: 0, width: 390, height: 844))
      }
      guard !show(Data("text".utf8)), let bytes = picture.pngData(), show(bytes),
        let shot = screenshot, let image = shot.cgImage, image.width > 300, image.height > 300,
        let presenter = sceneWindow?.rootViewController
      else { return "capture" }
      try? await Task.sleep(for: .milliseconds(750))
      if environment["BYO_CAPTURE_PREVIEW"] == "1" {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
        try? "preview".write(to: file, atomically: true, encoding: .utf8)
        guard await wait({ FileManager.default.fileExists(atPath: file.path + ".captured") }) else {
          return "preview"
        }
      }
      let editor = captureEditor
      editor.crop(CGRect(x: 1, y: 5, width: 258, height: 192), in: self)
      guard let cropped = screenshot, cropped.cgImage?.width == 258, cropped.cgImage?.height == 192
      else { return "crop" }
      editor.copy(cropped)
      guard let data = NativeClipboard.png, UIImage(data: data)?.cgImage?.width == 258 else {
        return "clipboard"
      }
      editor.markup(in: self)
      guard await wait({ presenter.presentedViewController is QLPreviewController }),
        let preview = presenter.presentedViewController as? QLPreviewController,
        let file = editor.file,
        let item = preview.currentPreviewItem,
        editor.previewController(preview, editingModeFor: item) == .updateContents,
        UIImage(contentsOfFile: file.path)?.cgImage?.width == 258
      else { return "Quick Look " + (editor.error ?? "") }
      try? await Task.sleep(for: .seconds(1))
      // Simulate the system's edited-file callback without a Pencil gesture.
      guard let changed = image.cropping(to: CGRect(x: 0, y: 0, width: 145, height: 212)),
        let png = UIImage(cgImage: changed).pngData()
      else { return "fixture" }
      let alternative = file.deletingLastPathComponent().appendingPathComponent("edited.png")
      do { try data.write(to: alternative) } catch { return "edit copy" }
      editor.previewController(preview, didSaveEditedCopyOf: item, at: alternative)
      guard screenshot !== cropped, screenshot?.cgImage?.width == 258 else {
        return "edit callback"
      }
      do { try png.write(to: file, options: .atomic) } catch { return "edit" }
      editor.previewController(preview, didUpdateContentsOf: item)
      await withCheckedContinuation { continuation in
        preview.dismiss(animated: true) { continuation.resume() }
      }
      editor.previewControllerDidDismiss(preview)
      guard !FileManager.default.fileExists(atPath: file.path), let edited = screenshot,
        edited.cgImage?.width == 145, edited.scale == shot.scale
      else { return "cleanup" }
      editor.save(edited)
      guard let output = editor.export, UIImage(data: output.data)?.cgImage?.height == 212,
        await wait({ presenter.presentedViewController != nil })
      else { return "export" }
      try? await Task.sleep(for: .milliseconds(700))
      editor.export = nil
      guard await wait({ presenter.presentedViewController == nil }) else {
        return "dismiss export"
      }
      editor.revert(in: self)
      guard screenshot === shot && editor.original == nil else { return "restore" }
      return nil
    }
  }
#endif
