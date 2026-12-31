#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import ImageIO

  @MainActor extension Library {
    func checkPixels() async -> String? {
      func wait(_ check: () -> Bool) async -> Bool {
        for _ in 0..<200 {
          if check() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      open("color-meter")
      let meter = current
      guard await wait({ meter.pixelSampler != nil && meter.nodes["place"] != nil }),
        let sampler = meter.pixelSampler, !sampler.running
      else { return "missing pixel request " + meter.issue }
      var data = Data()
      for y in 0..<36 {
        for x in 0..<36 {
          if x < 9 {
            data.append(contentsOf: [255, 0, 0, 255])
          } else if y < 9 {
            data.append(contentsOf: [0, 255, 0, 255])
          } else if x >= 25 {
            data.append(contentsOf: [255, 200, 50, 255])
          } else {
            data.append(contentsOf: [51, 102, 204, 255])
          }
        }
      }
      guard let provider = CGDataProvider(data: data as CFData),
        let image = CGImage(
          width: 36, height: 36, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: 144,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
          provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent),
        let edge = PixelSquare.read(image, at: .zero, size: 3),
        edge.hex == "........................ff0000ff0000......ff0000ff0000",
        PixelSquare.read(image, at: .zero, size: 34) == nil
      else { return "sample edge" }
      let url = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString + ".png")
      defer { try? FileManager.default.removeItem(at: url) }
      guard
        let output = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil)
      else { return "PNG output" }
      CGImageDestinationAddImage(output, image, nil)
      guard CGImageDestinationFinalize(output), let source = try? await SampleFile.load(url) else {
        return "PNG import"
      }
      sampler.choose(source)
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#3366cc" }),
        let lock = meter.nodes["menu-lock-x"]
      else {
        return "center " + (meter.nodes["value"]?.title ?? "nil") + " "
          + (meter.nodes["place"]?.title ?? "")
      }
      meter.control(lock, 0)
      guard await wait({ meter.nodes["place"]?.title.contains("locked") == true }) else {
        return "lock"
      }
      sampler.move(.zero)
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#00ff00" }),
        let unlock = meter.nodes["menu-lock-x"]
      else { return "locked sample " + (meter.nodes["place"]?.title ?? "") }
      meter.control(unlock, 0)
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#ff0000" }) else {
        return "unlock"
      }
      sampler.move(CGPoint(x: 9, y: 18))
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#3366cc" }),
        let larger = meter.nodes["menu-larger"]
      else { return "boundary" }
      meter.control(larger, 0)
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#a154aa" }),
        let smaller = meter.nodes["menu-smaller"]
      else { return "average " + (meter.nodes["value"]?.title ?? "") }
      meter.control(smaller, 0)
      sampler.move(CGPoint(x: 18, y: 18))
      guard await wait({ meter.nodes["value"]?.title.lowercased() == "#3366cc" }),
        let hold = meter.nodes["do-hold"]
      else { return "move" }
      guard environment["BYO_PIXEL_TEST"] == "1", let copy = meter.nodes["do-copy"] else {
        return "copy control"
      }
      meter.control(copy, 0)
      guard await wait({ NativeClipboard.text?.lowercased() == "#3366cc" }) else { return "copy" }
      meter.control(hold, 0)
      guard
        await wait({
          meter.nodes.values.contains {
            $0.id.hasPrefix("held-color") && $0["background-color"] == "#3366cc"
          }
        })
      else { return "hold" }
      sampler.picking = true
      #if os(macOS)
        guard await wait({ meter.desktopWindow?.attachedSheet != nil }) else {
          return "image sheet"
        }
      #else
        guard await wait({ self.sceneWindow?.rootViewController?.presentedViewController != nil })
        else { return "image sheet" }
      #endif
      sampler.picking = false
      try? await Task.sleep(for: .milliseconds(750))
      guard meter.nodes["place"]?.title.contains("18") == true else {
        return "stale status " + (meter.nodes["place"]?.title ?? "")
      }
      #if os(macOS)
        if let path = environment["BYO_CROP_CAPTURE"], !path.isEmpty,
          let window = meter.desktopWindow
        {
          guard
            let data = try? await composedImage(window).representation(using: .png, properties: [:])
          else { return "sample capture" }
          try? data.write(to: URL(fileURLWithPath: path))
        }
      #else
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-smoke.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          guard await wait({ FileManager.default.fileExists(atPath: file.path + ".captured") })
          else { return "sample capture" }
        }
      #endif
      return nil
    }
  }
#endif
