#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import PDFKit

  @MainActor extension Library {
    func checkPrint() async -> String? {
      guard let profile = environment["XDG_DATA_HOME"] else { return "print isolation" }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      let folder = URL(fileURLWithPath: profile).appendingPathComponent("Print check")
      let pdf = folder.appendingPathComponent("Orchard.pdf")
      let first = folder.appendingPathComponent("First.png")
      let second = folder.appendingPathComponent("Second.png")
      do {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var rect = CGRect(x: 0, y: 0, width: 300, height: 450)
        guard let context = CGContext(pdf as CFURL, mediaBox: &rect, nil) else { return "pdf" }
        for page in 1...2 {
          context.beginPDFPage(nil)
          context.setFillColor(red: 0.1, green: 0.4, blue: 0.75, alpha: 1)
          context.fill(CGRect(x: 18, y: 380, width: 264, height: 52))
          for j in 0..<page {
            context.setFillColor(red: 0.95, green: 0.47, blue: 0.1, alpha: 1)
            context.fillEllipse(in: CGRect(x: 30 + j * 125, y: 180, width: 110, height: 110))
          }
          context.endPDFPage()
        }
        context.closePDF()
        guard let sample = PageImage.read(pdf, 1, 360)?.image,
          let crop = sample.cropping(to: CGRect(x: 0, y: 0, width: 180, height: 90))
        else { return "sample" }
        try PictureFile.encode(sample, format: "png")?.write(to: first)
        try PictureFile.encode(crop, format: "png")?.write(to: second)
      } catch { return "fixture " + error.localizedDescription }
      let paths = first.path + "\n" + second.path
      guard let job = PrintSource(path: "", paths: paths, title: "Pictures", page: 2),
        job.pages == 2,
        let document = PDFDocument(data: job.data),
        let all = document.page(at: 0)?.bounds(for: .mediaBox), all.height > all.width,
        let slice = job.document(currentOnly: true), let single = PDFDocument(data: slice),
        single.pageCount == 1, let selected = single.page(at: 0)?.bounds(for: .mediaBox),
        selected.width > selected.height,
        PrintSource(path: "", paths: paths + "\n" + first.path + "-missing", title: "", page: nil)
          == nil
      else { return "ordered pictures or missing input" }
      open("viewer", document: pdf)
      let viewer = current
      guard
        await wait({
          viewer.document?["note"].contains("Page 1 of 2") == true
            && viewer.nodes["pic1-1-1"] != nil && viewer.scrollOffsets["stage1"] != nil
            && viewer.pendingScroll["stage1"] == nil
        }),
        let next = viewer.nodes["do1-next"], let button = viewer.nodes["do1-print"]
      else {
        return "viewer "
          + viewer.nodes.keys.filter { $0.contains("print") || $0.hasPrefix("pic") }.joined(
            separator: ",") + " " + String(describing: viewer.scrollOffsets["stage1"])
      }
      // The sidebar and stage report a second viewport during initial layout.
      try? await Task.sleep(for: .milliseconds(550))
      viewer.control(next, 0)
      guard await wait({ viewer.document?["note"].contains("Page 2 of 2") == true }) else {
        return "next page " + (viewer.document?["note"] ?? "-") + " "
          + String(describing: viewer.scrollOffsets["stage1"])
      }
      viewer.control(button, 0)
      guard await wait({ viewer.printJob?.choice != nil }),
        let request = viewer.printJob, let alert = request.choice,
        let source = request.source, source.pages == 2, source.current == 2,
        source.title == pdf.lastPathComponent
      else { return "current page " + viewer.issue }
      #if os(macOS)
        guard let operation = source.operation(currentOnly: true), operation.showsPrintPanel,
          operation.jobTitle == pdf.lastPathComponent, let cancel = alert.buttons.last
        else { return "print settings" }
        cancel.performClick(nil)
      #else
        try? await Task.sleep(for: .milliseconds(650))
        guard viewer.presenter() === alert else { return "page options" }
        request.select(currentOnly: true)
        guard await wait({ request.submitted != nil }),
          let submission = request.submitted,
          PDFDocument(data: submission.data)?.pageCount == 1,
          submission.title == pdf.lastPathComponent
        else { return "print preview" }
        try? await Task.sleep(for: .milliseconds(1500))
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-smoke.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          guard await wait({ FileManager.default.fileExists(atPath: file.path + ".captured") })
          else { return "capture" }
        }
        request.cancel()
      #endif
      guard await wait({ viewer.printJob == nil && viewer.nodes[request.node.id] == nil }) else {
        return "print cancellation"
      }
      return nil
    }
  }
#endif
