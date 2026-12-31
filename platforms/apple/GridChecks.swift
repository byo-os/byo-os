#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import AVFoundation
  import SwiftUI

  private func silentMovie(_ url: URL) async throws {
    let writer = try AVAssetWriter(outputURL: url, fileType: .mov)
    let input = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 320, AVVideoHeightKey: 240,
      ])
    let adapter = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: input,
      sourcePixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        kCVPixelBufferWidthKey as String: 320, kCVPixelBufferHeightKey as String: 240,
      ])
    writer.add(input)
    guard writer.startWriting() else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
    writer.startSession(atSourceTime: .zero)
    for frame in 0..<4 {
      for _ in 0..<100 where !input.isReadyForMoreMediaData {
        try await Task.sleep(for: .milliseconds(10))
      }
      var pixel: CVPixelBuffer?
      guard input.isReadyForMoreMediaData, let pool = adapter.pixelBufferPool,
        CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pixel) == kCVReturnSuccess, let pixel
      else { throw CocoaError(.fileWriteUnknown) }
      CVPixelBufferLockBaseAddress(pixel, [])
      memset(
        CVPixelBufferGetBaseAddress(pixel), 50 + Int32(frame) * 40, CVPixelBufferGetDataSize(pixel))
      CVPixelBufferUnlockBaseAddress(pixel, [])
      guard adapter.append(pixel, withPresentationTime: CMTime(value: Int64(frame), timescale: 4))
      else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
    }
    input.markAsFinished()
    await writer.finishWriting()
    guard writer.status == .completed else { throw writer.error ?? CocoaError(.fileWriteUnknown) }
  }

  @MainActor extension Library {
    func checkGrid() async -> String? {
      guard let config = environment["XDG_CONFIG_HOME"], let data = environment["XDG_DATA_HOME"],
        URL(fileURLWithPath: config).deletingLastPathComponent()
          == URL(fileURLWithPath: data).deletingLastPathComponent()
      else { return "missing isolated library" }
      let fm = FileManager.default
      let directory = URL(fileURLWithPath: config)
      let settings = directory.appendingPathComponent("user-dirs.dirs")
      let photos = directory.appendingPathComponent(UUID().uuidString)
      let count = 24
      let clip = photos.appendingPathComponent("Silent.mov")
      do {
        try fm.createDirectory(at: photos, withIntermediateDirectories: true)
        try Data("XDG_PICTURES_DIR=\"\(photos.path)\"\n".utf8).write(
          to: settings, options: .withoutOverwriting)
        for i in 0..<(count - 1) {
          guard
            let c = CGContext(
              data: nil, width: 400, height: 280, bitsPerComponent: 8, bytesPerRow: 0,
              space: CGColorSpaceCreateDeviceRGB(),
              bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
          else { return "image context" }
          let zone = CGFloat(i % 6) / 6
          c.setFillColor(
            red: 0.95 - zone * 0.55, green: 0.55 + zone * 0.3, blue: 0.42 + zone * 0.57, alpha: 1)
          c.fill(CGRect(x: 0, y: 0, width: 400, height: 280))
          c.setFillColor(red: 1, green: 0.94, blue: 0.76, alpha: 1)
          c.fillEllipse(
            in: CGRect(x: 90 + (i * 37) % 160, y: 130 + (i * 17) % 54, width: 74, height: 74))
          for layer in 0..<3 {
            c.setFillColor(
              red: 0.1 + zone * 0.4, green: 0.24 + zone * 0.18, blue: 0.34 + zone * 0.25,
              alpha: 0.45)
            c.fillEllipse(
              in: CGRect(
                x: ((i + layer) * 123) % 360 - 390, y: -238 - layer * 42, width: 660, height: 385))
          }
          guard let image = c.makeImage(), let bytes = PictureFile.encode(image, format: "png")
          else { return "encode fixture" }
          try bytes.write(to: photos.appendingPathComponent("Landscape-\(i).png"))
        }
        let sample = directory.appendingPathComponent("excerpt.txt")
        try Data("München\t東京\r\nByo".utf8).write(to: sample)
        guard let text = TextExcerpt.read(sample, declared: ""), text.text == "München    東京\nByo",
          text.mime == "text/plain"
        else { return "text preview" }
        try Data([65, 0, 66]).write(to: sample)
        guard TextExcerpt.read(sample, declared: "") == nil else { return "binary preview" }
        try await silentMovie(clip)
      } catch { return "grid fixture \(error)" }
      open("photos")
      let host = current
      host.probeFrames = true
      defer {
        host.probeFrames = false
        host.testFrames.removeAll()
      }
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<200 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(70))
        }
        return false
      }
      func grid() -> Node? {
        host.nodes.values.first { $0.kind == "grid-view" && $0["count"] == String(count) }
      }
      guard await wait({ grid() != nil && host.nodes.values.contains { $0.kind == "thumbnail" } }),
        let list = grid()
      else {
        return "grid scan \(host.name) \(host.issue) "
          + host.nodes.values.filter { $0.kind == "grid-view" }.map { $0["count"] }.joined(
            separator: ",")
      }
      let prefix = "item" + list.id.dropFirst(4) + "-"
      guard
        await wait({
          (host.testFrames[list.id]?.width ?? 0) > 0 && host.nodes[prefix + "2-picture"] != nil
        }),
        let frame = host.testFrames[list.id]
      else { return "grid sizing \(list.id)" }
      let picture = prefix + "0-picture"
      guard
        await wait({
          guard let rendered = host.testFrames[picture],
            let side = host.nodes[picture]?.thumbnailSize
          else { return false }
          return abs(rendered.width - side) < 1 && abs(rendered.height - side) < 1
            && rendered.intersects(frame)
        })
      else { return "thumbnail size \(String(describing:host.testFrames[picture])) in \(frame)" }
      let columns = max(1, Int(frame.width / max(1, list.number("item-width"))))
      let range = GridRange(start: 1, original: [0, 1, 2, 3, 4])
      guard range.selection(to: 3, excluding: []) == [0, 4],
        range.selection(to: 2, excluding: []) == [0, 3, 4]
      else { return "grid deselection" }
      #if os(iOS)
        func marker(_ root: UIView?) -> GridPan.Marker? {
          if let grid = root as? GridPan.Marker { return grid }
          for child in root?.subviews ?? [] {
            if let match = marker(child) { return match }
          }
          return nil
        }
        guard await wait({ marker(sceneWindow)?.attached == true }),
          let surface = marker(sceneWindow), let pan = surface.config,
          pan.index(CGPoint(x: 1, y: 1), size: surface.bounds.size) == 0,
          pan.index(CGPoint(x: 1, y: pan.rowHeight + 2), size: surface.bounds.size) == pan.columns
        else { return "grid recognizer" }
        pan.move(1, 3, .began)
        guard host.selections[list.id] == "1-3" else { return "touch range" }
        pan.move(1, 2, .changed)
        guard host.selections[list.id] == "1-2" else { return "touch contraction" }
        pan.move(1, nil, .cancelled)
        guard host.selections[list.id] == "" else { return "touch cancellation" }
      #endif
      var cursor = GridCursor()
      func key(_ code: KeyEquivalent, _ mods: EventModifiers = []) -> Bool {
        cursor.key(
          code, modifiers: mods, host: host, node: list, count: count, columns: columns, rows: 2)
      }
      guard key(.home), key(.rightArrow), key(.downArrow, .shift),
        host.selections[list.id] == "1-\(columns+1)", key(.upArrow, .shift),
        host.selections[list.id] == "1"
      else { return "grid shift \(columns) \(host.selections[list.id] ?? "-")" }
      cursor.select(3, modifiers: .command, host: host, node: list, count: count)
      guard host.selections[list.id] == "1 3", key("a", .command),
        host.selections[list.id] == "all",
        key(.end),
        await wait({ host.nodes[prefix + "23-picture"] != nil && host.reveal[list.id] == nil }),
        let path = host.nodes[prefix + "23-picture"]?["path"], key(.return),
        await wait({
          host.nodes["one-stage"] != nil
            && host.nodes.values.contains { $0.kind == "file-preview" && $0["path"] == path }
        })
      else {
        return
          "grid open \(host.selections[list.id] ?? "-") \(host.nodes["one-stage"] != nil) \(host.issue)"
      }
      if let issue = await checkMagnification(host) { return issue }
      guard let back = host.nodes["do-back"] else { return "grid back" }
      host.event(back, "press")
      guard await wait({ host.nodes["one-stage"] == nil && grid() != nil }) else {
        return "grid return"
      }
      func tileIndex(_ tile: Node) -> Int? {
        var item: Node? = tile
        while let value = item {
          if value.kind == "list-item" { return Int(value["index"]) }
          item = value.parent.flatMap { host.nodes[$0] }
        }
        return nil
      }
      guard let poster = await PageImage.poster(clip, type: "video/quicktime", detail: 128),
        poster.image.width == 128, poster.image.height == 96,
        let tile = host.nodes.values.first(where: {
          $0.kind == "thumbnail" && $0["path"].hasSuffix("Silent.mov")
        }),
        let index = tileIndex(tile)
      else { return "grid movie poster or tile" }
      cursor.select(index, modifiers: [], host: host, node: list, count: count)
      guard key(.return),
        await wait({ host.players.values.contains { $0.path.hasSuffix("Silent.mov") } }),
        let media = host.players.values.first(where: { $0.path.hasSuffix("Silent.mov") }),
        media.state == "idle", media.player.currentItem == nil
      else { return "grid movie lazy preview" }
      media.player.isMuted = true
      media.command("play", [:])
      guard await wait({ media.position > 0 && media.duration != nil }) else {
        return "movie playback " + (media.failure ?? media.state)
      }
      guard let done = host.nodes["do-back"] else { return "movie back" }
      host.event(done, "press")
      guard await wait({ host.nodes["one-stage"] == nil && media.player.currentItem == nil }) else {
        return "preview release"
      }
      host.applyListMessage(list.id, kind: "select", value: "1-3")
      guard host.reveal[list.id]?.index == 3, key(.rightArrow, .shift),
        host.selections[list.id] == "1-4", key(.leftArrow, .shift),
        host.selections[list.id] == "1-3"
      else { return "grid restored range" }
      return nil
    }
  }
#endif
