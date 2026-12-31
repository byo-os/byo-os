#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import ImageIO

  @MainActor extension Library {
    func checkPaint() async -> String? {
      open("paint")
      let paint = current
      #if os(macOS)
        typealias ViewType = NSView
        var root: NSView? { paint.desktopWindow?.contentView }
      #else
        typealias ViewType = UIView
        var root: UIView? { sceneWindow }
      #endif
      func surface(_ view: ViewType?) -> PointerView? {
        guard let view, !view.isHidden else { return nil }
        if let paper = view as? PointerView, paper.stream.host === paint,
          paper.stream.key == "paper1", paper.window != nil, !paper.bounds.isEmpty
        {
          return paper
        }
        for child in view.subviews {
          if let paper = surface(child) { return paper }
        }
        return nil
      }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<180 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      // A compact window first receives the default canvas, then fits
      // it to the measured stage and requests the display's backing scale.
      var previous = [Double]()
      var settled = 0
      guard
        await wait({
          guard let paper = surface(root), let pic = paint.nodes["pic1"],
            let buffer = paint.images.buffers["pixels1"], pic.number("width") > 160
          else { return false }
          #if os(macOS)
            let scale = paper.window?.backingScaleFactor ?? 1
          #else
            let scale = paper.traitCollection.displayScale
          #endif
          guard abs(CGFloat(buffer.width) - scale * pic.number("width")) < 2 else { return false }
          let frame = ["left", "top", "width", "height"].map { pic.number($0) }
          settled = frame == previous ? settled + 1 : 0
          previous = frame
          return settled >= 4
        }), let view = surface(root), let picture = paint.nodes["pic1"]
      else { return "Paint canvas " + paint.issue }
      #if os(iOS)
        var parent = view.superview
        while let ancestor = parent, !(ancestor is UIScrollView) { parent = ancestor.superview }
        guard let scroll = parent as? UIScrollView,
          scroll.panGestureRecognizer.minimumNumberOfTouches == 2, !scroll.delaysContentTouches
        else { return "Paint drawing gesture policy" }
      #endif
      for (target, other) in [("rectangle", "pencil"), ("pencil", "rectangle")] {
        let key = "tool1-" + target
        let previousKey = "tool1-" + other
        guard let button = paint.nodes[key], paint.bubbleSelection(button) == false
        else { return "Paint bubble " + target }
        paint.pressBubble(button)
        guard
          await wait({
            guard let on = paint.nodes[key], let off = paint.nodes[previousKey] else {
              return false
            }
            return paint.bubbleSelection(on) == true && paint.bubbleSelection(off) == false
          })
        else { return "Paint selection " + target }
      }
      // The buffer is a scaled viewport. Sample the actual frame so that
      // an unrelated repaint cannot be mistaken for a pencil stroke.
      func gray(_ image: CGImage) -> [UInt8] {
        var bytes = [UInt8](repeating: 255, count: image.width * image.height)
        bytes.withUnsafeMutableBytes { data in
          let ctx = CGContext(
            data: data.baseAddress, width: image.width, height: image.height,
            bitsPerComponent: 8, bytesPerRow: image.width, space: CGColorSpaceCreateDeviceGray(),
            bitmapInfo: CGImageAlphaInfo.none.rawValue)
          ctx?.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
        return bytes
      }
      func ink() -> Bool? {
        guard let image = paint.images.buffers["pixels1"], let rect = paint.nodes["pic1"],
          rect.number("width") > 0, rect.number("height") > 0
        else { return nil }
        let sx = CGFloat(image.width) / rect.number("width")
        let sy = CGFloat(image.height) / rect.number("height")
        let crop = CGRect(x: 80 * sx, y: 57 * sy, width: 10 * sx, height: 7 * sy)
        guard let region = image.cropping(to: crop) else { return nil }
        return gray(region).contains { $0 < 200 }
      }
      func sample(_ x: CGFloat, _ pressed: Bool) -> PointerSample {
        let point = CGPoint(x: picture.number("left") + x, y: picture.number("top") + 60.5)
        #if os(macOS)
          let kind = "mouse"
        #else
          let kind = "pen"
        #endif
        return PointerSample(
          point: point, client: view.convert(point, to: nil), kind: kind,
          buttons: pressed ? 1 : 0)
      }
      guard ink() == false, view.bounds.contains(sample(130, true).point) else {
        return "Paint starting frame"
      }
      view.stream.begin(sample(50.5, true))
      view.stream.move(sample(130.5, true))
      view.stream.finish(sample(130.5, false))
      for (action, expected) in [("undo", true), ("redo", false), ("save-as", true)] {
        let key = "do1-" + action + "-m"
        guard await wait({ ink() == expected && paint.nodes[key]?.has("disabled") == false }),
          let item = paint.nodes[key]
        else {
          return "Paint before " + action + " ink=" + String(describing: ink())
            + " frame=\(previous) menu=\(paint.nodes[key]?.title ?? "-") " + paint.issue
        }
        paint.event(item, "activate")
      }
      guard await wait({ paint.pendingDialogs["to1"] != nil }),
        let ticket = paint.pendingDialogs["to1"]
      else { return "Paint save dialog" }
      let file = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString + ".png")
      defer { try? FileManager.default.removeItem(at: file) }
      paint.finishDialog("to1", ticket: ticket, urls: [file], filter: "PNG")
      guard await wait({ FileManager.default.fileExists(atPath: file.path) }),
        let source = CGImageSourceCreateWithURL(file as CFURL, nil),
        let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
        image.width == 800, image.height == 600
      else { return "Paint saved image" }
      let pixels = gray(image)
      let marked = pixels.indices.filter { pixels[$0] < 128 }
      guard let first = marked.first, let last = marked.last, marked.count >= 80,
        first / image.width == last / image.width, last - first + 1 == marked.count
      else { return "Paint exported stroke " + String(marked.count) }
      return nil
    }
  }
#endif
