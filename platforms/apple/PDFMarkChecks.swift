#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import CoreText
  import PDFKit

  @MainActor extension Library {
    func checkPDFMarks() async -> String? {
      guard let home = environment["XDG_DATA_HOME"] else { return "PDF isolation" }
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
        let folder = URL(fileURLWithPath: home).appendingPathComponent("PDF check")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let original = folder.appendingPathComponent("Source.pdf")
        let edited = folder.appendingPathComponent("Field Notes.pdf")
        let masked = folder.appendingPathComponent("Covered.pdf")
        let cleared = folder.appendingPathComponent("Cleared.pdf")
        var box = CGRect(x: 0, y: 0, width: 360, height: 450)
        guard let c = CGContext(original as CFURL, mediaBox: &box, nil) else {
          return "PDF context"
        }
        for name in ["Orchard", "Meadow"] {
          c.beginPDFPage(nil)
          c.setFillColor(red: 0.1, green: 0.32, blue: 0.52, alpha: 1)
          c.fill(CGRect(x: 24, y: 390, width: 312, height: 4))
          c.textPosition = CGPoint(x: 30, y: 340)
          c.setFillColor(gray: 0, alpha: 1)
          let text = NSAttributedString(
            string: name,
            attributes: [.font: CTFontCreateWithName("Helvetica" as CFString, 26, nil)])
          CTLineDraw(CTLineCreateWithAttributedString(text), c)
          c.endPDFPage()
        }
        c.closePDF()
        let rectangle =
          ##"+page _ number=1 +rect _ at="40,200 180,270" color="#e54021" width=3 fill +arrow _ at="340,270 220,220" color="#2261bf" width=5 +pen _ at="42,330,0.5 64,309 95,330;115,333 128,310" color="#15754a" width=5"##
        let other = ##"+page _ number=2 +oval _ at="48,200 166,310" color="#15884a" width=4"##
        let response = try PDFMarks.save(original, to: edited, marks: rectangle + "\n" + other)
        guard response["flattened"] == nil, let pdf = PDFDocument(url: edited), pdf.pageCount == 2,
          let first = pdf.page(at: 0), first.string?.contains("Orchard") == true,
          first.annotations.count == 3,
          first.annotations.allSatisfy({ $0.shouldPrint }), pdf.page(at: 1)?.annotations.count == 1
        else { return "PDF annotation objects" }
        guard let preview = PageImage.read(edited, 1, 600), pixel(preview.image, 90, 230)[1] < 120
        else { return "PDF visible marks" }
        guard let clean = PageImage.read(edited, 1, 600, editing: true),
          pixel(clean.image, 90, 230)[1] > 245, clean.embeddedMarks.contains("+rect"),
          clean.embeddedMarks.contains(";")
        else { return "PDF edit background" }
        _ = try PDFMarks.save(edited, to: cleared, marks: "+page _ number=1")
        guard let clear = PDFDocument(url: cleared), clear.page(at: 0)?.annotations.isEmpty == true,
          clear.page(at: 1)?.annotations.count == 1
        else { return "PDF page isolation" }
        let coveredResponse = try PDFMarks.save(
          edited, to: masked, marks: "+page _ number=1 +cover _ at=\"20,80 360,180\"")
        guard coveredResponse["flattened"] as? Bool == true, let safe = PDFDocument(url: masked),
          (safe.page(at: 0)?.string ?? "").isEmpty, safe.page(at: 0)?.annotations.isEmpty == true,
          safe.page(at: 1)?.string?.contains("Meadow") == true,
          let covered = PageImage.read(masked, 1, 600),
          pixel(covered.image, 50, 120)[0] < 20,
          pixel(covered.image, 350, 170)[0] < 20,
          pixel(covered.image, 60, 77)[0] < 100, pixel(clean.image, 60, 77)[0] < 100,
          pixel(covered.image, 90, 230)[1] > 240
        else { return "PDF covered page" }
        let before = try Data(contentsOf: edited)
        do {
          _ = try PDFMarks.save(edited, to: edited, marks: "+page _ number=1 +cover _ at=invalid")
          return "invalid cover accepted"
        } catch {}
        guard try Data(contentsOf: edited) == before else { return "PDF failed save changed input" }
        open("viewer", document: edited)
        let viewer = current
        viewer.probeFrames = true
        defer { viewer.probeFrames = false }
        guard let ink = viewer.readMarks(clean.embeddedMarks)?.last, ink.kind == "pen" else {
          return "PDF ink"
        }
        let shifted = ink.moved(by: CGSize(width: 30, height: 20))
        guard shifted.strokes.count == 2, shifted.points.first == CGPoint(x: 72, y: 350),
          shifted.props["at"]?.contains(",0.5") == true,
          shifted.hit(CGPoint(x: 94, y: 329), tolerance: 4)
        else { return "PDF stroke translation" }

        guard await wait({ viewer.nodes["do1-markup"]?.has("disabled") == false }),
          let button = viewer.nodes["do1-markup"]
        else { return "PDF Viewer" }
        viewer.control(button, 0)
        let id = "marks1-1-0"
        guard await wait({ viewer.nodes[id] != nil }), let node = viewer.nodes[id] else {
          return "PDF markup mode"
        }
        try? await Task.sleep(for: .milliseconds(1400))
        guard let toolbar = viewer.nodes["pens1"] else { return "PDF toolbar" }
        let groups = viewer.children(toolbar).filter { $0.kind == "button-group" }
        let widths = Dictionary(uniqueKeysWithValues: groups.map { ($0.id, CGFloat(92)) })
        let candidates = Set(widths.keys)
        let hidden = InlineBar.overflow(
          groups, widths: widths, available: 280, menuWidth: 42, eligible: candidates)
        guard hidden.contains("group1-3"), !hidden.contains("group1-0"),
          !hidden.contains("group1-past"),
          InlineBar.overflow(
            groups, widths: widths, available: 1000, menuWidth: 42, eligible: candidates
          ).isEmpty
        else { return "PDF toolbar priority" }
        if environment["BYO_SIGN_TEST"] != "1" {
          #if os(macOS)
            if let path = environment["BYO_CROP_CAPTURE"], !path.isEmpty,
              let window = viewer.desktopWindow,
              let data = try windowImage(window, background: .windowBackgroundColor).representation(
                using: .png, properties: [:])
            {
              try data.write(to: URL(fileURLWithPath: path))
            }
          #endif
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-smoke.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "capture" }
          }
        }
        guard let frame = viewer.testFrames[id], frame.width > 150,
          abs(frame.width / frame.height - 0.8) < 0.02
        else {
          return "PDF page size " + String(describing: viewer.testFrames[id])
        }
        viewer.changedMarks([], node)
        guard await wait({ viewer.nodes[id]?["data"].contains("+page") == true }),
          let undo = viewer.nodes["do1-undo-m"]
        else { return "PDF clear" }
        viewer.event(undo, "activate")
        guard await wait({ viewer.nodes[id]?["data"].contains("+rect") == true }) else {
          return "PDF undo to file"
        }
        guard let restored = viewer.nodes[id], var items = viewer.readMarks(restored["data"]),
          items.count == 3
        else { return "PDF restored strokes" }
        items[2] = shifted
        viewer.changedMarks(items, restored)
        guard await wait({ viewer.nodes[id]?["data"].contains("72.0,350.0,0.5") == true }),
          let moved = viewer.nodes[id]
        else { return "PDF move event" }
        let copy = folder.appendingPathComponent("Moved.pdf")
        viewer.files.allowed.insert(copy)
        let saved = try await viewer.savePage(moved, ["to": copy.path])
        guard saved["flattened"] == nil, let again = PDFMarks.editable(copy, page: 1),
          let last = viewer.readMarks(again.0)?.last, last.strokes.count == 2,
          last.points.first == shifted.points.first,
          last.props["at"]?.contains(",0.5") == true
        else { return "PDF moved ink reopen" }
        if environment["BYO_SIGN_TEST"] == "1" {
          return try await checkSignature(viewer, id: id, folder: folder)
        }
        return nil
      } catch { return "PDF " + error.localizedDescription }
    }
  }
#endif
