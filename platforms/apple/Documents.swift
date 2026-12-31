import AVFoundation
import ImageIO
import PDFKit
import SwiftUI
import UniformTypeIdentifiers

struct PageImage {
  let image: CGImage
  let sizes: [CGSize]
  let type: String
  var embeddedMarks: String = ""
  var information: Object {
    let list = sizes.map { "\(Int($0.width))x\(Int($0.height))" }
    return ["type": type, "pages": String(sizes.count), "sizes": list.joined(separator: ",")]
  }
  static func poster(_ url: URL, type: String, detail: Int) async -> PageImage? {
    let generator = AVAssetImageGenerator(asset: AVURLAsset(url: url))
    generator.appliesPreferredTrackTransform = true
    let edge = min(4096, max(1, detail))
    generator.maximumSize = CGSize(width: edge, height: edge)
    guard let result = try? await generator.image(at: .zero) else { return nil }
    return PageImage(image: result.image, sizes: [], type: type)
  }

  static func read(_ url: URL, _ number: Int = 1, _ detail: Int = 2000, editing: Bool = false)
    -> PageImage?
  {
    let limit = min(8192, max(16, detail))
    if url.pathExtension.lowercased() == "pdf", let pdf = CGPDFDocument(url as CFURL),
      let page = pdf.page(at: number)
    {
      let sizes: [CGSize] = (1...min(pdf.numberOfPages, 10000)).compactMap { i in
        guard let p = pdf.page(at: i) else { return nil }
        let box = p.getBoxRect(.cropBox)
        let rotated = p.rotationAngle % 180 != 0
        let size = CGSize(
          width: (rotated ? box.height : box.width) * 4 / 3,
          height: (rotated ? box.width : box.height) * 4 / 3)
        guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
          max(size.width, size.height) < 1e7
        else { return nil }
        return size
      }
      guard sizes.count == pdf.numberOfPages else { return nil }
      let size = sizes[number - 1]
      let scale = CGFloat(limit) / max(size.width, size.height)
      let w = max(1, Int(size.width * scale))
      let h = max(1, Int(size.height * scale))
      guard
        let context = CGContext(
          data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
      else { return nil }
      let bounds = CGRect(x: 0, y: 0, width: w, height: h)
      context.setFillColor(gray: 1, alpha: 1)
      context.fill(bounds)
      var marks = ""
      var annotations: CGPDFObjectRef?
      if let dictionary = page.dictionary,
        CGPDFDictionaryGetObject(dictionary, "Annots", &annotations),
        let document = PDFDocument(url: url), let displayed = document.page(at: number - 1)
      {
        if editing, let (text, single) = PDFMarks.editable(url, page: number) {
          guard let provider = CGDataProvider(data: single as CFData),
            let clean = CGPDFDocument(provider), let base = clean.page(at: 1)
          else { return nil }
          marks = text
          guard PDFMarks.draw(base, in: context, size: bounds.size) else { return nil }
        } else {
          // PDFKit renders third-party annotations and the portable appearance streams.
          context.scaleBy(x: CGFloat(w) / (size.width * 0.75), y: CGFloat(h) / (size.height * 0.75))
          displayed.displaysAnnotations = true
          displayed.draw(with: .cropBox, to: context)
        }
      } else {
        guard PDFMarks.draw(page, in: context, size: bounds.size) else { return nil }
      }
      guard let image = context.makeImage() else { return nil }
      return PageImage(image: image, sizes: sizes, type: "application/pdf", embeddedMarks: marks)
    }
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
      let metadata = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let w = metadata[kCGImagePropertyPixelWidth] as? Int,
      let h = metadata[kCGImagePropertyPixelHeight] as? Int,
      w > 0, h > 0
    else { return nil }
    let rotated = (metadata[kCGImagePropertyOrientation] as? Int ?? 1) >= 5
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: limit,
    ]
    guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
      return nil
    }
    let type = CGImageSourceGetType(source).flatMap { UTType($0 as String)?.preferredMIMEType }
    return PageImage(
      image: image, sizes: [CGSize(width: rotated ? h : w, height: rotated ? w : h)],
      type: type ?? "image/png")
  }
}

// The protocol expresses rotation in degrees. Layout already accounts for
// the rotated bounds, so fit the source into the inverse rotation first.
struct PageSurface: View {
  let image: CGImage
  let turn: Double
  var body: some View {
    let angle = Angle.degrees(turn.isFinite ? turn : 0)
    let x = abs(cos(angle.radians))
    let y = abs(sin(angle.radians))
    let w = Double(image.width)
    let h = Double(image.height)
    let width = w * x + h * y
    let height = w * y + h * x
    GeometryReader { proxy in
      let scale = min(proxy.size.width / width, proxy.size.height / height)
      Image(decorative: image, scale: 1).resizable()
        .frame(width: w * scale, height: h * scale)
        .rotationEffect(angle)
        .position(x: proxy.size.width / 2, y: proxy.size.height / 2)
    }.aspectRatio(width / height, contentMode: .fit)
  }
}

extension Node {
  // Only local document paths are previews. Streaming URLs are reserved
  // for an explicit media-view and its controller.
  var previewMediaType: String? {
    guard kind == "thumbnail" || kind == "file-preview", self["path"].hasPrefix("/") else {
      return nil
    }
    let ext = (self["path"] as NSString).pathExtension.lowercased()
    let mime =
      self["type"].isEmpty
      ? Handlers.portable[ext] ?? UTType(filenameExtension: ext)?.preferredMIMEType ?? ""
      : self["type"]
    return mime.hasPrefix("video/") || mime.hasPrefix("audio/") ? mime : nil
  }

  var playbackNode: Node? {
    if kind == "media-view" { return self }
    guard kind == "file-preview", let mime = previewMediaType else { return nil }
    var fields: Object = ["path": self["path"], "controls": true, "type": mime]
    if has("autoplay") {
      fields["autoplay"] = true
    } else if mime.hasPrefix("video/") {
      fields["lazy"] = true
    }
    var copy = record
    copy["props"] = fields
    return Node(copy)
  }

  var thumbnailSize: CGFloat? {
    kind == "thumbnail" ? min(512, max(8, number("size", 64))) : nil
  }
}

struct Preview: View {
  @Environment(\.displayScale) private var scale
  @EnvironmentObject var host: Host
  let n: Node
  @State var page: PageImage?
  @State private var excerpt: TextExcerpt?
  @State private var transparent = false
  var checks: Bool { transparent && n["checks"] != "false" }
  var url: URL { URL(fileURLWithPath: n["path"]) }
  var body: some View {
    Group {
      if n.kind == "file-preview", let media = n.playbackNode {
        Media(n: media)
      } else if let page {
        if n.kind == "file-preview" && !n.has("detail") {
          MagnifiablePage(
            page: page, url: url, number: max(1, Int(n["page"]) ?? 1),
            turn: n.number("turn"), checks: checks
          )
          .id([n["path"], n["page"], n["modified"], n["turn"]])
        } else if n.kind == "thumbnail" && n.has("fill") {
          GeometryReader { proxy in
            Image(decorative: page.image, scale: 1).resizable().scaledToFill()
              .frame(width: proxy.size.width, height: proxy.size.height).clipped()
          }
          .background { if checks { Transparency(small: true) } }
        } else {
          PageSurface(image: page.image, turn: n.number("turn"))
            .background { if checks { Transparency(small: n.kind == "thumbnail") } }
        }
      } else if let excerpt {
        TextPreview(value: excerpt.text, inset: min(64, max(0, n.number("inset", 8))))
      } else if n.kind == "thumbnail" || !n.children.isEmpty {
        Box(node: n)
      } else {
        Button {
          host.preview = url
        } label: {
          #if os(macOS)
            Image(nsImage: NSWorkspace.shared.icon(forFile: url.path)).resizable().scaledToFit()
          #else
            Image(systemName: url.hasDirectoryPath ? "folder" : "doc").resizable().scaledToFit()
          #endif
        }.buttonStyle(.plain).quickLookPreview($host.preview)
      }
    }
    .frame(width: n.thumbnailSize, height: n.thumbnailSize)
    .task(id: [
      n["path"], n["modified"], n["page"], n["detail"], n["size"], n["type"],
      String(describing: scale),
    ]) {
      page = nil
      excerpt = nil
      transparent = false
      guard n.kind != "file-icon", !n["path"].isEmpty else { return }
      let number = max(1, Int(n["page"]) ?? 1)
      let pixels: Int =
        n.thumbnailSize.map { Int(ceil($0 * max(scale, n.has("fill") ? 3 : 2))) } ?? 1600
      let detail: Int = Int(n["detail"]) ?? pixels
      let source = url
      let result: PageImage?
      if let mime = n.previewMediaType {
        if n.kind == "file-preview" {
          if n.inputEvents.contains("load") {
            host.event(n, "load", ["type": mime, "pages": "0", "sizes": ""])
          }
          return
        }
        result = await PageImage.poster(source, type: mime, detail: detail)
      } else {
        let small = n.kind == "thumbnail"
        let text = n.kind == "file-preview"
        let mime = n["type"]
        let loaded = await Task.detached(priority: .userInitiated) {
          let image = PageImage.read(source, number, detail)
          let content = image == nil && text ? TextExcerpt.read(source, declared: mime) : nil
          let checks = image.map { PreviewChecks.needed($0.image, small: small) } ?? false
          return (image, content, checks)
        }.value
        guard !Task.isCancelled else { return }
        result = loaded.0
        excerpt = loaded.1
        transparent = loaded.2
      }
      guard !Task.isCancelled else { return }
      page = result
      if n.inputEvents.contains("load") {
        let info: Object
        if let excerpt {
          info = ["type": excerpt.mime, "pages": "0", "sizes": ""]
        } else {
          info = result?.information ?? ["error": "No preview available"]
        }
        host.event(n, "load", info)
      }
    }
  }
}

enum PictureFile {
  static func encode(_ image: CGImage, format: String) -> Data? {
    let data = NSMutableData()
    if ["webp", "image/webp"].contains(format) {
      let w = image.width
      let h = image.height
      guard w <= 16383, h <= 16383,
        let context = CGContext(
          data: nil, width: w, height: h, bitsPerComponent: 8,
          bytesPerRow: 4 * w, space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            | CGBitmapInfo.byteOrder32Big.rawValue),
        let pixels = context.data
      else { return nil }
      context.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
      let ok = apple_webp(
        pixels.assumingMemoryBound(to: UInt8.self), w, h,
        Unmanaged.passUnretained(data).toOpaque()
      ) { target, bytes, count in
        guard let target, let bytes else { return }
        Unmanaged<NSMutableData>.fromOpaque(target).takeUnretainedValue().append(
          bytes, length: count)
      }
      return ok ? data as Data : nil
    }
    let type: UTType = ["jpg", "jpeg", "image/jpeg"].contains(format) ? .jpeg : .png
    guard let dest = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil)
    else { return nil }
    CGImageDestinationAddImage(dest, image, nil)
    return CGImageDestinationFinalize(dest) ? data as Data : nil
  }
  static func temporary(_ ext: String) -> URL {
    FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      .appendingPathExtension(ext)
  }
}
