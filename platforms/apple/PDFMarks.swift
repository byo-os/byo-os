import PDFKit

// These synchronous callbacks copy the portable writer's borrowed buffers.
// Only the Core Graphics bitmap for a flattened page crosses the other way.
private final class PDFOutput {
  var buffers: [Data] = []
  static let receive: ApplePDFReceive = { target, bytes, count in
    guard let target, let bytes else { return }
    let output = Unmanaged<PDFOutput>.fromOpaque(target).takeUnretainedValue()
    output.buffers.append(Data(bytes: bytes, count: count))
  }
  static let draw: ApplePDFDraw = { source, count, edge, pixels, width, height in
    guard let source, let pixels, let width, let height,
      let provider = CGDataProvider(data: Data(bytes: source, count: count) as CFData),
      let document = CGPDFDocument(provider), let page = document.page(at: 1)
    else { return false }
    let box = page.getBoxRect(.cropBox)
    guard box.width > 0, box.height > 0, box.width.isFinite, box.height.isFinite else {
      return false
    }
    let rotated = page.rotationAngle % 180 != 0
    let scale = CGFloat(edge) / max(box.width, box.height)
    guard scale.isFinite else { return false }
    let w = min(Int(edge), max(1, Int(((rotated ? box.height : box.width) * scale).rounded())))
    let h = min(Int(edge), max(1, Int(((rotated ? box.width : box.height) * scale).rounded())))
    guard
      let c = CGContext(
        data: pixels, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
          | CGBitmapInfo.byteOrder32Big.rawValue)
    else { return false }
    let rect = CGRect(x: 0, y: 0, width: w, height: h)
    c.setFillColor(gray: 1, alpha: 1)
    c.fill(rect)
    guard PDFMarks.draw(page, in: c, size: rect.size) else { return false }
    width.pointee = UInt32(w)
    height.pointee = UInt32(h)
    return true
  }
}

enum PDFMarks {
  // CGPDFPage's drawing transform may center an undersized page at 1:1.
  // Apply rotation and crop origin at native size and scale the canvas explicitly.
  static func draw(_ page: CGPDFPage, in context: CGContext, size: CGSize) -> Bool {
    let box = page.getBoxRect(.cropBox)
    let sideways = page.rotationAngle % 180 != 0
    let natural = sideways ? CGSize(width: box.height, height: box.width) : box.size
    guard natural.width.isFinite, natural.height.isFinite, natural.width > 0, natural.height > 0
    else { return false }
    context.saveGState()
    defer { context.restoreGState() }
    context.scaleBy(x: size.width / natural.width, y: size.height / natural.height)
    context.concatenate(
      page.getDrawingTransform(
        .cropBox, rect: CGRect(origin: .zero, size: natural), rotate: 0, preserveAspectRatio: true))
    context.drawPDFPage(page)
    return true
  }

  static func editable(_ url: URL, page: Int) -> (String, Data)? {
    guard let data = try? Data(contentsOf: url, options: .mappedIfSafe),
      let index = UInt32(exactly: page)
    else { return nil }
    let output = PDFOutput()
    let ok = data.withUnsafeBytes { bytes in
      apple_pdf_page(
        bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, index,
        Unmanaged.passUnretained(output).toOpaque(), PDFOutput.receive)
    }
    guard ok, output.buffers.count == 2, let text = String(data: output.buffers[0], encoding: .utf8)
    else { return nil }
    return (text, output.buffers[1])
  }

  static func save(_ url: URL, to destination: URL, marks: String) throws -> Object {
    let input = try Data(contentsOf: url, options: .mappedIfSafe)
    let output = PDFOutput()
    let status = input.withUnsafeBytes { bytes in
      marks.utf8CString.withUnsafeBytes { text in
        apple_pdf_save(
          bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count,
          text.bindMemory(to: UInt8.self).baseAddress, text.count - 1,
          Unmanaged.passUnretained(output).toOpaque(), PDFOutput.draw, PDFOutput.receive)
      }
    }
    guard status >= 0, let document = output.buffers.first, !document.isEmpty else {
      throw CocoaError(.fileWriteUnknown)
    }
    try document.write(to: destination, options: .atomic)
    var response: Object = ["path": destination.path]
    if status == 1 { response["flattened"] = true }
    return response
  }
}
