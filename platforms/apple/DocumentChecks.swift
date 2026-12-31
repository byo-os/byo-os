#if SNAPSHOT || targetEnvironment(simulator)
  import SwiftUI
  import UniformTypeIdentifiers

  @MainActor enum DocumentChecks {
    static func routes() -> String? {
      let ids = Set(Handlers.registered.keys)
      guard !ids.isEmpty, ids == Set(Handlers.extensions.keys) else {
        return "incomplete file registry"
      }
      guard Handlers.portable["m4a"] == "audio/mp4" else { return "portable extensions" }
      for ext in Set(Handlers.identifiers.keys).union(Handlers.portable.keys)
      where !ext.contains(".") {
        if let type = UTType(filenameExtension: ext), type != .data,
          !Handlers.contentTypes.contains(type)
        {
          return "import filter " + ext
        }
      }
      for (ext, mime) in Handlers.portable {
        let names = Handlers.choices(URL(fileURLWithPath: "/test." + ext.uppercased()))
        guard let first = names.first, Handlers.supported[first]?.contains(mime) == true else {
          return "portable lookup " + ext
        }
      }
      for id in ids.sorted() {
        guard let extensions = Handlers.extensions[id], !extensions.isEmpty,
          let mimes = Handlers.registered[id]
        else { return "no filename for " + id }
        for ext in extensions {
          for suffix in [ext, ext.uppercased()] {
            let file = URL(fileURLWithPath: "/sample." + suffix)
            let choices = Handlers.choices(file)
            for mime in mimes {
              let expected = Handlers.supported.filter { $0.value.contains(mime) }.keys
              if expected.isEmpty || !Set(expected).isSubset(of: choices) {
                return "missing handler for " + suffix + " " + mime
              }
              if let preferred = Handlers.defaults[mime], choices.first != preferred {
                return "default for " + suffix + " " + mime + " is " + (choices.first ?? "missing")
              }
            }
          }
        }
      }
      return nil
    }
    static func sample() -> CGImage {
      let context = CGContext(
        data: nil, width: 320, height: 160, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
      context.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
      context.fill(CGRect(x: 0, y: 0, width: 160, height: 160))
      context.setFillColor(red: 0, green: 0, blue: 1, alpha: 1)
      context.fill(CGRect(x: 160, y: 0, width: 160, height: 160))
      return context.makeImage()!
    }
    static func pdf(_ url: URL) throws {
      var box = CGRect(x: 0, y: 0, width: 300, height: 450)
      guard let context = CGContext(url as CFURL, mediaBox: &box, nil) else {
        throw CocoaError(.fileWriteUnknown)
      }
      for i in 0...1 {
        context.beginPDFPage(nil)
        context.setFillColor(red: 0.1, green: 0.4, blue: 0.75, alpha: 1)
        context.fill(CGRect(x: 18, y: 380, width: 264, height: 50))
        context.setFillColor(red: 0.95, green: 0.47, blue: 0.1, alpha: 1)
        for j in 0...i {
          context.fillEllipse(in: CGRect(x: 30 + j * 125, y: 180, width: 110, height: 110))
        }
        context.endPDFPage()
      }
      context.closePDF()
    }
    static func orientation() -> String? {
      let input = sample()
      for angle in [0, 90, 180, 270] {
        let sideways = angle % 180 != 0
        let width = sideways ? 80 : 160
        let height = sideways ? 160 : 80
        let renderer = ImageRenderer(
          content: PageSurface(image: input, turn: Double(angle))
            .frame(width: CGFloat(width), height: CGFloat(height)))
        guard let result = renderer.cgImage else { return "page render" }
        for last in [false, true] {
          let rect = CGRect(x: last ? width - 6 : 2, y: last ? height - 6 : 2, width: 4, height: 4)
          guard let crop = result.cropping(to: rect) else { return "page bounds" }
          var channels = [UInt8](repeating: 0, count: 4)
          channels.withUnsafeMutableBytes { buffer in
            let context = CGContext(
              data: buffer.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
              bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            context.draw(crop, in: CGRect(x: 0, y: 0, width: 1, height: 1))
          }
          let red = (angle < 180) != last
          if channels[red ? 0 : 2] < 220 || channels[3] < 240 {
            return "page rotation \(angle) \(channels)"
          }
        }
      }
      return nil
    }
  }
#endif
