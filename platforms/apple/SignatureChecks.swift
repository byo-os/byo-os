#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import PDFKit
  #if os(iOS)
    import PencilKit
  #endif

  @MainActor extension Library {
    func checkSignature(_ viewer: Host, id: String, folder: URL) async throws -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      func ready() -> Bool {
        guard viewer.signaturePad?.paper?.window != nil else { return false }
        #if os(iOS)
          guard let presented = viewer.presenter(), presented.presentingViewController != nil,
            !presented.isBeingPresented, !presented.isBeingDismissed,
            presented.transitionCoordinator == nil
          else { return false }
        #endif
        return true
      }
      func closed() -> Bool {
        #if os(iOS)
          return viewer.presenter()?.presentingViewController == nil
        #else
          return viewer.desktopWindow?.attachedSheet == nil
        #endif
      }
      let file = folder.deletingLastPathComponent().appendingPathComponent(
        "byo-os/pickers/signature.txt")
      guard !FileManager.default.fileExists(atPath: file.path),
        let action = viewer.nodes["do1-sign-m"]
      else { return "signature setup" }
      viewer.event(action, "activate")
      guard await wait(ready),
        let pad = viewer.signaturePad, let paper = pad.paper
      else { return "signature pad" }
      try? await Task.sleep(for: .milliseconds(700))
      let bounds = paper.bounds
      guard bounds.width > 150, bounds.height > 70 else {
        return "signature size " + String(describing: bounds)
      }
      // Two artificial pen strokes, independent of user data.
      let strokes = (0..<2).map { index in
        (0...60).map { i -> CGPoint in
          let x = 0.12 + Double(i) * 0.012
          let y = 0.32 + Double(index) * 0.35 + 0.12 * sin(Double(i) * 0.16)
          return CGPoint(x: x * bounds.width, y: y * bounds.height)
        }
      }
      func draw(_ target: SignaturePad) {
        guard let paper = target.paper else { return }
        #if os(macOS)
          for points in strokes {
            for (index, point) in points.enumerated() {
              guard
                let e = NSEvent.mouseEvent(
                  with: index == 0 ? .leftMouseDown : .leftMouseDragged,
                  location: paper.convert(point, to: nil), modifierFlags: [],
                  timestamp: ProcessInfo.processInfo.systemUptime,
                  windowNumber: paper.window?.windowNumber ?? 0, context: nil, eventNumber: index,
                  clickCount: 1, pressure: 1)
              else { return }
              if index == 0 { paper.mouseDown(with: e) } else { paper.mouseDragged(with: e) }
            }
          }
        #else
          paper.drawing = PKDrawing(
            strokes: strokes.map { line in
              let points = line.enumerated().map { index, point in
                PKStrokePoint(
                  location: point, timeOffset: Double(index) / 90,
                  size: CGSize(width: 3, height: 3), opacity: 1, force: 1, azimuth: 0,
                  altitude: .pi / 2)
              }
              return PKStroke(
                ink: PKInk(.pen, color: .black),
                path: PKStrokePath(controlPoints: points, creationDate: Date()))
            })
        #endif
      }
      draw(pad)
      guard await wait({ pad.strokes.count == 2 }) else { return "signature pen" }
      #if os(iOS)
        let resized = SignatureCanvas(frame: bounds)
        resized.setNeedsLayout()
        resized.layoutIfNeeded()
        resized.drawing = paper.drawing
        let first = resized.drawing.bounds
        resized.frame = CGRect(
          origin: .zero, size: CGSize(width: bounds.width * 0.75, height: bounds.height * 0.75))
        resized.setNeedsLayout()
        resized.layoutIfNeeded()
        guard abs(resized.drawing.bounds.midX - first.midX * 0.75) < 3,
          abs(resized.drawing.bounds.midY - first.midY * 0.75) < 3
        else { return "signature resize" }
      #endif
      pad.clear()
      try? await Task.sleep(for: .milliseconds(300))
      viewer.finishSignature(pad)
      guard viewer.signaturePad === pad, pad.strokes.isEmpty,
        !FileManager.default.fileExists(atPath: file.path)
      else { return "signature clear" }
      #if os(iOS)
        guard paper.drawing.strokes.isEmpty else { return "signature canvas clear" }
      #endif
      draw(pad)
      guard await wait({ pad.strokes.count == 2 }) else { return "signature redraw" }
      try? await Task.sleep(for: .milliseconds(400))
      #if os(macOS)
        if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty, let window = paper.window,
          let data = try windowImage(window, background: .windowBackgroundColor).representation(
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
          else { return "signature capture" }
        }
      #endif
      viewer.finishSignature(pad)
      guard viewer.signaturePad == nil, FileManager.default.fileExists(atPath: file.path) else {
        return "signature storage"
      }
      let before = try Data(contentsOf: file)
      let attr = try FileManager.default.attributesOfItem(atPath: file.path)
      guard (attr[.posixPermissions] as? NSNumber)?.intValue == 0o600,
        viewer.nodes[id]?["data"].contains("+signature") == false
      else { return "signature privacy or early insertion" }
      guard await wait(closed) else { return "signature dismissal" }
      viewer.event(action, "activate")
      guard await wait(ready) else {
        return "signature reopen"
      }
      viewer.signaturePad = nil
      guard await wait(closed) else { return "signature cancel dismissal" }
      guard try Data(contentsOf: file) == before, let tool = viewer.nodes["tool1-signature"] else {
        return "signature cancel"
      }
      viewer.control(tool, 0)
      guard await wait({ viewer.nodes[id]?["tool"] == "signature" }), let page = viewer.nodes[id]
      else { return "signature tool" }
      viewer.requestSignature(page, at: CGPoint(x: 210, y: 400), pageWidth: 480)
      guard
        await wait({
          viewer.nodes[id]?["tool"] == "select"
            && viewer.nodes[id]?["data"].contains("+signature") == true
        }),
        let signed = viewer.nodes[id]
      else { return "signature placement" }
      let output = folder.appendingPathComponent("Signed.pdf")
      viewer.files.allowed.insert(output)
      _ = try await viewer.savePage(signed, ["to": output.path])
      guard let saved = PDFMarks.editable(output, page: 1),
        let mark = viewer.readMarks(saved.0)?.last,
        mark.kind == "signature", mark.strokes.count == 2,
        abs(mark.shape.boundingRect.midX - 210) < 1, abs(mark.shape.boundingRect.midY - 400) < 1,
        let pdf = PDFDocument(url: output), pdf.page(at: 0)?.annotations.last?.type == "Stamp"
      else { return "signature reopen stamp" }
      guard let undo = viewer.nodes["do1-undo-m"] else { return "signature undo action" }
      viewer.event(undo, "activate")
      guard await wait({ viewer.nodes[id]?["data"].contains("+signature") == false }) else {
        return "signature undo"
      }
      // Move only the drawing this check just created out of the private test profile's picker folder.
      try FileManager.default.moveItem(at: file, to: folder.appendingPathComponent("First.txt"))
      viewer.control(tool, 0)
      guard await wait({ viewer.nodes[id]?["tool"] == "signature" }), let fresh = viewer.nodes[id]
      else { return "first use tool" }
      viewer.requestSignature(fresh, at: CGPoint(x: 220, y: 350), pageWidth: 480)
      guard await wait(ready),
        let firstUse = viewer.signaturePad
      else { return "first use sheet " + String(describing: viewer.signaturePad?.paper?.bounds) }
      draw(firstUse)
      guard await wait({ firstUse.strokes.count == 2 }) else { return "first use drawing" }
      viewer.finishSignature(firstUse)
      guard await wait({ viewer.nodes[id]?["data"].contains("+signature") == true }),
        let fields = viewer.nodes[id]?["data"], let placed = viewer.readMarks(fields)?.last,
        abs(placed.shape.boundingRect.midY - 350) < 1, viewer.signaturePad == nil
      else { return "first use placement" }
      return nil
    }
  }
#endif
