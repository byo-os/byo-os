import SwiftUI
import UniformTypeIdentifiers

struct TextExcerpt {
  let text: String
  let mime: String

  static func read(_ url: URL, declared: String) -> TextExcerpt? {
    guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
      let file = try? FileHandle(forReadingFrom: url)
    else { return nil }
    defer { try? file.close() }
    let limit = 16 * 1024
    guard let bytes = try? file.read(upToCount: limit), !bytes.isEmpty else { return nil }
    var output = [UInt8](repeating: 0, count: 4 * limit)
    let length = bytes.withUnsafeBytes { buffer in
      apple_preview_text(
        buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count, &output, 4 * limit)
    }
    guard length >= 0 else { return nil }
    let ext = url.pathExtension.lowercased()
    let mime =
      declared.isEmpty
      ? Handlers.portable[ext] ?? UTType(filenameExtension: ext)?.preferredMIMEType ?? "text/plain"
      : declared
    return TextExcerpt(text: String(decoding: output.prefix(length), as: UTF8.self), mime: mime)
  }
}

#if os(macOS)
  struct TextPreview: NSViewRepresentable {
    let value: String
    let inset: CGFloat
    func makeNSView(context: Context) -> NSScrollView {
      let scroll = NSTextView.scrollableTextView()
      scroll.drawsBackground = false
      if let editor = scroll.documentView as? NSTextView {
        editor.isEditable = false
        editor.isSelectable = true
        editor.isRichText = false
        editor.drawsBackground = false
        editor.usesFindBar = true
        editor.font = .monospacedSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)
        editor.textColor = .labelColor
        editor.textContainer?.lineFragmentPadding = 0
      }
      return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
      guard let editor = scroll.documentView as? NSTextView else { return }
      editor.textContainerInset = NSSize(width: inset, height: 8)
      if editor.string != value {
        editor.string = value
        editor.scrollToBeginningOfDocument(nil)
      }
    }
  }
#else
  struct TextPreview: UIViewRepresentable {
    let value: String
    let inset: CGFloat
    func makeUIView(context: Context) -> UITextView {
      let view = UITextView()
      view.isEditable = false
      view.isSelectable = true
      view.isFindInteractionEnabled = true
      view.backgroundColor = .clear
      view.textColor = .label
      view.textContainer.lineFragmentPadding = 0
      view.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(
        for: .monospacedSystemFont(ofSize: 12, weight: .regular))
      view.adjustsFontForContentSizeCategory = true
      return view
    }
    func updateUIView(_ view: UITextView, context: Context) {
      view.textContainerInset = UIEdgeInsets(top: 8, left: inset, bottom: 8, right: inset)
      if view.text != value {
        view.text = value
        view.setContentOffset(.zero, animated: false)
      }
    }
  }
#endif

enum PreviewChecks {
  // Convert the sample to the same packed format irrespective of the source's
  // palette, colour space or channel order. Never inspect unbounded image data.
  static func needed(_ image: CGImage, small: Bool) -> Bool {
    switch image.alphaInfo {
    case .none, .noneSkipFirst, .noneSkipLast: return false
    default: break
    }
    let w = min(256, image.width)
    let h = min(256, image.height)
    guard
      let sample = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
          | CGBitmapInfo.byteOrder32Big.rawValue),
      let buffer = sample.data
    else { return false }
    sample.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    return apple_preview_checks(
      buffer.assumingMemoryBound(to: UInt8.self), UInt32(w), UInt32(h), small)
  }

  static let tile: CGImage = {
    let c = CGContext(
      data: nil, width: 16, height: 16, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    for y in 0..<2 {
      for x in 0..<2 {
        c.setFillColor(gray: 0.5, alpha: (x == y ? 24 : 76) / 255.0)
        c.fill(CGRect(x: x * 8, y: y * 8, width: 8, height: 8))
      }
    }
    return c.makeImage()!
  }()
}

struct Transparency: View {
  let small: Bool
  var body: some View {
    Color.raised.overlay {
      Image(decorative: PreviewChecks.tile, scale: small ? 2 : 1)
        .resizable(resizingMode: .tile).interpolation(.none)
    }.allowsHitTesting(false)
  }
}
