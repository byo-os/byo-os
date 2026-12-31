#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import ImageIO

  @MainActor extension Library {
    func checkCrop() async -> String? {
      guard let home = environment["XDG_DATA_HOME"] else { return "crop isolation" }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> [UInt8] {
        var rgba = [UInt8](repeating: 0, count: 4)
        if let tile = image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)) {
          rgba.withUnsafeMutableBytes { bytes in
            let c = CGContext(
              data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
              space: CGColorSpace(name: CGColorSpace.sRGB)!,
              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            c?.draw(tile, in: CGRect(x: 0, y: 0, width: 1, height: 1))
          }
        }
        return rgba
      }
      do {
        let folder = URL(fileURLWithPath: home).appendingPathComponent("Crop check")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appendingPathComponent("Sunset.webp")
        guard
          let c = CGContext(
            data: nil, width: 640, height: 360, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return "crop bitmap" }
        c.setFillColor(red: 0.16, green: 0.30, blue: 0.64, alpha: 1)
        c.fill(CGRect(x: 0, y: 0, width: 640, height: 360))
        c.setFillColor(red: 1, green: 0.66, blue: 0.12, alpha: 1)
        c.fillEllipse(in: CGRect(x: 370, y: 116, width: 172, height: 172))
        for i in 0..<5 {
          c.setFillColor(
            red: 0.08, green: 0.55 - Double(i) * 0.08, blue: 0.6 - Double(i) * 0.08, alpha: 1)
          c.fillEllipse(in: CGRect(x: -240 + i * 93, y: -410 - i * 47, width: 840, height: 590))
        }
        guard let original = c.makeImage(),
          let bytes = PictureFile.encode(original, format: "webp"),
          String(decoding: bytes[8..<12], as: UTF8.self) == "WEBP"
        else { return "webp encoder" }
        try bytes.write(to: file)
        let node = Node([
          "kind": "image-picker", "id": "fixture",
          "props": ["width": "80", "height": "80", "shape": "round", "cut-out": "1"],
        ])
        var square = CropEdit(original, node)
        square.resize(from: .zero, to: CGPoint(x: 240, y: 90))
        guard square.area.size == CGSize(width: 90, height: 90) else { return "fixed ratio" }
        square.fit(nil)
        square.degrees = 12
        guard let round = square.render(original, limit: 0, cut: true, opaque: false),
          round.width == 80, round.height == 80,
          pixel(round, 0, 0)[3] == 0, pixel(round, 40, 40)[3] == 255
        else { return "round cutout" }
        let avatar = CropEdit(
          original, Node(["kind": "image-picker", "id": "round", "props": ["shape": "round"]]))
        guard avatar.area.width == avatar.area.height, CropEdit.aspect(" 3 / 2 ") == 1.5 else {
          return "round default"
        }
        let result = try avatar.export(
          original, options: ["shape": "round", "cut-out": "1", "format": "jpeg"], source: file.path
        )
        guard let maskPath = result["path"] else { return "cutout path" }
        let temporary = URL(fileURLWithPath: maskPath)
        defer { try? FileManager.default.removeItem(at: temporary) }
        guard let decoded = PageImage.read(temporary), decoded.type == "image/png",
          pixel(decoded.image, 0, 0)[3] == 0
        else { return "transparent corners" }
        open("viewer", document: file)
        let viewer = current
        guard
          await wait({
            viewer.nodes["do1-markup"]?.has("disabled") == false && viewer.nodes["do1-crop"] != nil
          }),
          let button = viewer.nodes["do1-crop"]
        else { return "crop action" }
        viewer.control(button, 0)
        guard await wait({ viewer.modal?.kind == "image-picker" }), let dialog = viewer.modal,
          dialog["format"] == "webp"
        else { return "crop dialog " + String(describing: viewer.modal?.props) + viewer.issue }
        try? await Task.sleep(for: .milliseconds(1300))
        #if os(macOS)
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty {
            guard let sheet = viewer.desktopWindow?.attachedSheet,
              let png = try windowImage(sheet, background: .windowBackgroundColor).representation(
                using: .png, properties: [:])
            else { return "crop sheet" }
            try png.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "capture" }
          }
        #endif
        // Viewer normally closes its picker before asking to replace.
        // Simulate an independent alert while the picker is still in use.
        #if os(macOS)
          guard let picker = viewer.desktopWindow?.attachedSheet else { return "picker missing" }
        #else
          guard let picker = viewer.presenter(), picker.presentingViewController != nil else {
            return "picker missing"
          }
        #endif
        viewer.apply(Data("\u{1b}_B+alert nested title=Preview text=Ready\n\u{1b}\\".utf8))
        #if os(macOS)
          guard await wait({ viewer.question?.panel?.window.sheetParent === picker }) else {
            return "nested alert"
          }
        #else
          guard
            await wait({
              viewer.question?.panel?.presentingViewController === picker
                && viewer.question?.panel?.isBeingPresented == false
            })
          else { return "nested alert" }
        #endif
        viewer.apply(Data("\u{1b}_B-alert nested\n\u{1b}\\".utf8))
        #if os(macOS)
          guard
            await wait({
              viewer.question == nil && picker.attachedSheet == nil
                && viewer.desktopWindow?.attachedSheet === picker
            })
          else { return "picker lost" }
        #else
          guard await wait({ viewer.question == nil && viewer.presenter() === picker }) else {
            return "picker lost"
          }
        #endif
        var edit = CropEdit(original, dialog)
        edit.turn()
        edit.flip()
        edit.zoom(edit.area, by: 2)
        guard edit.area == CGRect(x: 90, y: 160, width: 180, height: 320) else {
          return "crop zoom"
        }
        let props = try edit.export(
          original, options: ["format": dialog["format"], "max-size": "160"], source: file.path)
        guard props["source"] == file.path, props["type"] == "image/webp", let path = props["path"],
          let image = PageImage.read(URL(fileURLWithPath: path)), image.type == "image/webp",
          image.image.width == 90, image.image.height == 160,
          pixel(image.image, 60, 148)[0] > 230, pixel(image.image, 60, 10)[2] > 125
        else { return "webp orientation or pixels" }
        viewer.event(dialog, "select", props)
        guard await wait({ viewer.nodes["question1"] != nil }),
          try Data(contentsOf: file) == bytes
        else { return "replace confirmation" }
        #if os(macOS)
          guard await wait({ viewer.question?.buttons["replace"]?.window?.isVisible == true })
          else { return "replace alert" }
          viewer.question?.buttons["replace"]?.performClick(nil)
        #else
          guard
            await wait({
              viewer.question?.actions["replace"] != nil
                && viewer.question?.panel?.isBeingPresented == false
            })
          else { return "replace alert" }
          viewer.question?.submit("replace")
        #endif
        guard
          await wait({
            viewer.nodes["question1"] == nil && !FileManager.default.fileExists(atPath: path)
          }),
          let saved = PageImage.read(file), saved.image.width == 90, saved.image.height == 160,
          saved.type == "image/webp"
        else { return "replace image" }
        let doc = Node(["kind": "annotation-view", "id": "preview", "props": ["path": file.path]])
        let marks = ##"+page _ number=1 +rect _ at="2,2 28,28" color="#ff0000" width=2 fill"##
        for (name, kind) in [
          ("Marked.webp", "webp"), ("Marked.png", "png"), ("Marked.jpg", "jpeg"),
        ] {
          let destination = folder.appendingPathComponent(name)
          viewer.files.allowed.insert(destination)
          let reply = try await viewer.savePage(doc, ["data": marks, "to": destination.path])
          guard reply["flattened"] as? Bool == true, let marked = PageImage.read(destination),
            marked.type == "image/" + kind,
            pixel(marked.image, 14, 14)[0] > 200, pixel(marked.image, 14, 14)[2] < 60
          else { return "marked " + kind }
        }
        return nil
      } catch { return error.localizedDescription }
    }
  }
#endif
