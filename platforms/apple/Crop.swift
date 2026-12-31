import ImageIO
import PhotosUI
import SwiftUI

// Positions are in oriented image pixels, with the origin at the top left.
// Keep the original across edits so repeated turns and previews never resample it.
struct CropEdit {
  let original: CGSize
  let fixed: CGSize?
  let ratio: CGFloat?
  var turns = 0
  var flipped = false
  var degrees = 0.0
  var area = CGRect.zero

  static func size(_ w: String, _ h: String) -> CGSize? {
    guard let x = Int(w), let y = Int(h), (1...16384).contains(x), (1...16384).contains(y) else {
      return nil
    }
    return CGSize(width: x, height: y)
  }
  init(_ image: CGImage, _ n: Node? = nil) {
    original = CGSize(width: image.width, height: image.height)
    fixed = Self.size(n?["width"] ?? "", n?["height"] ?? "")
    ratio =
      fixed.map { $0.width / $0.height } ?? Self.aspect(n?["ratio"] ?? "")
      ?? (n?["shape"] == "round" ? 1 : nil)
    fit(ratio)
  }
  static func aspect(_ text: String) -> CGFloat? {
    let parts = text.components(separatedBy: CharacterSet(charactersIn: ":/x"))
    guard parts.count <= 2, let w = Double(parts[0].trimmingCharacters(in: .whitespaces)),
      let h = parts.count == 2 ? Double(parts[1].trimmingCharacters(in: .whitespaces)) : 1,
      (0.01...100).contains(w / h)
    else { return nil }
    return w / h
  }

  var size: CGSize {
    turns % 2 == 0 ? original : CGSize(width: original.height, height: original.width)
  }
  var angle: Double { 90 * Double(turns) + degrees }
  var fill: CGFloat {
    let a = abs(degrees) * .pi / 180
    return cos(a) + sin(a) * max(size.width / size.height, size.height / size.width)
  }
  mutating func fit(_ aspect: CGFloat?) {
    guard let r = ratio ?? aspect else {
      area = CGRect(origin: .zero, size: size)
      return
    }
    let w = min(size.width, size.height * r)
    let h = min(size.height, size.width / r)
    area = CGRect(x: (size.width - w) / 2, y: (size.height - h) / 2, width: w, height: h)
  }
  mutating func turn() {
    let before = size
    let previous = area
    turns = (turns + 1) % 4
    if flipped { turns = (turns + 2) % 4 }
    area = CGRect(
      x: before.height - previous.maxY, y: previous.minX, width: previous.height,
      height: previous.width)
    if ratio != nil { fit(ratio) }
  }
  mutating func flip() {
    flipped.toggle()
    area.origin.x = max(0, size.width - area.maxX)
  }
  mutating func place(_ rect: CGRect) {
    area = CGRect(
      x: min(max(rect.minX, 0), max(0, size.width - rect.width)),
      y: min(max(rect.minY, 0), max(0, size.height - rect.height)),
      width: rect.width, height: rect.height)
  }
  mutating func zoom(_ base: CGRect, by factor: CGFloat) {
    let maxScale = min(size.width / base.width, size.height / base.height)
    let k = min(maxScale, max(1 / max(factor, 0.01), 1 / min(base.width, base.height)))
    place(
      CGRect(
        x: base.midX - base.width * k / 2, y: base.midY - base.height * k / 2,
        width: base.width * k, height: base.height * k))
  }
  mutating func resize(from anchor: CGPoint, to point: CGPoint) {
    let dx = min(size.width, max(0, point.x)) - anchor.x
    let dy = min(size.height, max(0, point.y)) - anchor.y
    let w = min(abs(dx), ratio.map { abs(dy) * $0 } ?? abs(dx))
    let h = ratio.map { w / $0 } ?? abs(dy)
    guard w >= 1, h >= 1 else { return }
    place(
      CGRect(
        x: dx < 0 ? anchor.x - w : anchor.x, y: dy < 0 ? anchor.y - h : anchor.y, width: w,
        height: h))
  }

  func render(_ image: CGImage, limit: Int, cut: Bool, opaque: Bool) -> CGImage? {
    let scale = limit > 0 ? min(1, CGFloat(limit) / max(area.width, area.height)) : 1
    let w = Int(fixed?.width ?? max(1, (area.width * scale).rounded()))
    let h = Int(fixed?.height ?? max(1, (area.height * scale).rounded()))
    guard w * h <= 64 * 1024 * 1024,
      let c = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
          | CGBitmapInfo.byteOrder32Big.rawValue)
    else { return nil }
    let bounds = CGRect(x: 0, y: 0, width: w, height: h)
    if opaque {
      c.setFillColor(gray: 1, alpha: 1)
      c.fill(bounds)
    }
    if cut {
      c.addEllipse(in: bounds)
      c.clip()
    }
    c.interpolationQuality = .high
    c.scaleBy(x: CGFloat(w) / area.width, y: CGFloat(h) / area.height)
    c.translateBy(x: size.width / 2 - area.minX, y: area.maxY - size.height / 2)
    c.scaleBy(x: flipped ? -fill : fill, y: fill)
    c.rotate(by: -angle * .pi / 180)
    c.draw(
      image,
      in: CGRect(
        x: -original.width / 2, y: -original.height / 2, width: original.width,
        height: original.height))
    return c.makeImage()
  }

  func export(_ image: CGImage, options: [String: String], source: String) throws -> [String:
    String]
  {
    let cut = options["shape"] == "round" && options["cut-out"] != nil
    let request = options["format"] ?? ""
    let jpeg = ["jpeg", "jpg", "image/jpeg"].contains(request) && !cut
    guard
      let result = render(image, limit: Int(options["max-size"] ?? "") ?? 0, cut: cut, opaque: jpeg)
    else { throw CocoaError(.fileWriteUnknown) }
    let format: String
    if ["webp", "image/webp"].contains(request) {
      format = "webp"
    } else if cut || ["png", "image/png"].contains(request) {
      format = "png"
    } else if jpeg {
      format = "jpeg"
    } else {
      // The bitmap context above always has an alpha channel. Test the actual crop.
      guard let data = result.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else {
        throw CocoaError(.fileReadUnknown)
      }
      let transparent = (0..<result.height).contains { y in
        let row = bytes.advanced(by: y * result.bytesPerRow)
        return (0..<result.width).contains { row[$0 * 4 + 3] != 255 }
      }
      format = transparent ? "png" : "jpeg"
    }
    guard let bytes = PictureFile.encode(result, format: format) else {
      throw CocoaError(.fileWriteUnknown)
    }
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent(
      "BYO-Pictures", isDirectory: true)
    try FileManager.default.createDirectory(
      at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    let old = Date().addingTimeInterval(-86400)
    for item
      in (try? FileManager.default.contentsOfDirectory(
        at: folder, includingPropertiesForKeys: [.creationDateKey])) ?? []
    {
      if UUID(uuidString: item.deletingPathExtension().lastPathComponent) != nil,
        let date = try? item.resourceValues(forKeys: [.creationDateKey]).creationDate, date < old
      {
        try? FileManager.default.removeItem(at: item)
      }
    }
    let target = folder.appendingPathComponent(UUID().uuidString).appendingPathExtension(
      format == "jpeg" ? "jpg" : format)
    try bytes.write(to: target, options: .atomic)
    var resultProps = [
      "path": target.path, "type": "image/" + format, "width": String(result.width),
      "height": String(result.height),
    ]
    if !source.isEmpty { resultProps["source"] = source }
    return resultProps
  }
}

struct CropSurface: View {
  let image: CGImage
  let round: Bool
  @Binding var edit: CropEdit
  @State private var start: CGRect?
  @State private var magnifying: CGRect?

  func drag(_ scale: CGFloat) -> some Gesture {
    DragGesture(minimumDistance: 1).onChanged { d in
      let origin = start ?? edit.area
      start = origin
      let p = CGPoint(x: d.startLocation.x / scale, y: d.startLocation.y / scale)
      let next = CGPoint(x: d.location.x / scale, y: d.location.y / scale)
      let corner = CGPoint(
        x: p.x < origin.midX ? origin.minX : origin.maxX,
        y: p.y < origin.midY ? origin.minY : origin.maxY)
      if hypot(corner.x - p.x, corner.y - p.y) * scale <= 30 {
        edit.resize(
          from: CGPoint(x: 2 * origin.midX - corner.x, y: 2 * origin.midY - corner.y), to: next)
      } else if origin.contains(p), origin.size != edit.size {
        edit.place(origin.offsetBy(dx: next.x - p.x, dy: next.y - p.y))
      } else {
        edit.resize(from: p, to: next)
      }
    }.onEnded { _ in start = nil }
  }

  var body: some View {
    GeometryReader { geo in
      let size = edit.size
      let s = max(0.0001, min(geo.size.width / size.width, geo.size.height / size.height))
      let box = edit.area.applying(CGAffineTransform(scaleX: s, y: s))
      let bounds = CGRect(x: 0, y: 0, width: size.width * s, height: size.height * s)
      ZStack(alignment: .topLeading) {
        Color.clear
        Image(decorative: image, scale: 1).resizable()
          .frame(width: edit.original.width * s, height: edit.original.height * s)
          .rotationEffect(.degrees(edit.angle))
          .scaleEffect(x: edit.flipped ? -edit.fill : edit.fill, y: edit.fill)
          .position(x: bounds.midX, y: bounds.midY).frame(
            width: bounds.width, height: bounds.height
          ).clipped()
        Canvas { context, _ in
          var outline = Path()
          if round { outline.addEllipse(in: box) } else { outline.addRect(box) }
          var mask = outline
          mask.addRect(bounds)
          context.fill(mask, with: .color(.black.opacity(0.55)), style: FillStyle(eoFill: true))
          context.stroke(outline, with: .color(.white), lineWidth: 1.5)
          if start != nil || magnifying != nil || edit.degrees != 0 {
            context.clip(to: outline)
            var grid = Path()
            for i in [CGFloat(1) / 3, CGFloat(2) / 3] {
              let x = box.minX + i * box.width
              let y = box.minY + i * box.height
              grid.move(to: CGPoint(x: x, y: box.minY))
              grid.addLine(to: CGPoint(x: x, y: box.maxY))
              grid.move(to: CGPoint(x: box.minX, y: y))
              grid.addLine(to: CGPoint(x: box.maxX, y: y))
            }
            context.stroke(grid, with: .color(.white.opacity(0.7)), lineWidth: 0.8)
          }
        }
        ForEach(0..<4, id: \.self) { i in
          Circle().fill(.white).frame(width: 14, height: 14).shadow(radius: 2)
            .position(x: i % 2 == 0 ? box.minX : box.maxX, y: i < 2 ? box.minY : box.maxY)
        }
      }.frame(width: bounds.width, height: bounds.height).contentShape(Rectangle())
        .gesture(
          MagnifyGesture().onChanged { g in
            let base = magnifying ?? edit.area
            magnifying = base
            edit.zoom(base, by: g.magnification)
          }.onEnded { _ in magnifying = nil }.exclusively(before: drag(s))
        )
        .position(x: geo.size.width / 2, y: geo.size.height / 2)
    }.padding(8)
  }
}

struct CropDialog: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var image: CGImage?
  @State private var edit: CropEdit?
  @State private var source = ""
  @State private var error = ""
  @State private var photo: PhotosPickerItem?
  @State private var files = false
  @State private var photos = false
  @State private var busy = false

  func load(_ url: URL?, bytes: Data? = nil) async {
    busy = true
    defer { busy = false }
    let decoded = await Task.detached(priority: .userInitiated) { () -> CGImage? in
      let input =
        url.flatMap { CGImageSourceCreateWithURL($0 as CFURL, nil) }
        ?? bytes.flatMap { CGImageSourceCreateWithData($0 as CFData, nil) }
      guard let input,
        let meta = CGImageSourceCopyPropertiesAtIndex(input, 0, nil) as? [CFString: Any],
        let w = meta[kCGImagePropertyPixelWidth] as? Int,
        let h = meta[kCGImagePropertyPixelHeight] as? Int,
        (1...65535).contains(w), (1...65535).contains(h), w * h <= 64 * 1024 * 1024
      else { return nil }
      let options: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: max(w, h),
      ]
      return CGImageSourceCreateThumbnailAtIndex(input, 0, options as CFDictionary)
    }.value
    guard let decoded else {
      error = "Unable to read the image."
      return
    }
    error = ""
    source = url?.path ?? ""
    image = decoded
    edit = CropEdit(decoded, n)
  }
  func finish() {
    guard let image, let edit else { return }
    var options = n.props.compactMapValues { $0 as? String }
    options["cut-out"] = n.has("cut-out") ? "1" : nil
    let path = source
    let fields = options
    busy = true
    Task {
      defer { busy = false }
      do {
        let props = try await Task.detached(priority: .userInitiated) {
          try edit.export(image, options: fields, source: path)
        }.value
        guard host.nodes[n.id] != nil else { return }
        host.event(n, "select", props)
      } catch { self.error = error.localizedDescription }
    }
  }
  @ViewBuilder func tools(_ image: CGImage, _ value: Binding<CropEdit>) -> some View {
    Group {
      Button("Rotate", systemImage: "rotate.right") { value.wrappedValue.turn() }
      Button("Flip", systemImage: "arrow.left.and.right.righttriangle.left.righttriangle.right") {
        value.wrappedValue.flip()
      }
      if value.wrappedValue.ratio == nil {
        Menu("Aspect Ratio", systemImage: "aspectratio") {
          Button("Original") { value.wrappedValue.fit(nil) }
          ForEach(["1:1", "4:3", "3:4", "16:9", "9:16"], id: \.self) { name in
            Button(name) {
              value.wrappedValue.fit(CropEdit.aspect(name))
            }
          }
        }
      }
      Button("Zoom Out", systemImage: "minus.magnifyingglass") {
        value.wrappedValue.zoom(value.wrappedValue.area, by: 0.8)
      }
      Button("Zoom In", systemImage: "plus.magnifyingglass") {
        value.wrappedValue.zoom(value.wrappedValue.area, by: 1.25)
      }
      Button("Reset", systemImage: "arrow.counterclockwise") {
        value.wrappedValue = CropEdit(image, n)
      }
    }.labelStyle(.iconOnly)
  }
  var accept: some View {
    let role: ButtonRole? = {
      if #available(iOS 26, macOS 26, *) { return .confirm }
      return nil
    }()
    return Button(n["accept"].isEmpty ? "Choose" : n["accept"], role: role) { finish() }
      .disabled(image == nil || busy).keyboardShortcut(.defaultAction)
  }
  var cancel: some View {
    Button("Cancel", role: .cancel) { host.event(n, "close") }.keyboardShortcut(.cancelAction)
      .disabled(busy)
  }
  var body: some View {
    #if os(iOS)
      NavigationStack {
        editor.navigationTitle(n.title.isEmpty ? "Choose Image" : n.title)
          .navigationBarTitleDisplayMode(.inline)
          .toolbar {
            ToolbarItem(placement: .cancellationAction) { cancel }
            if let image, let value = Binding($edit) {
              ToolbarItem(placement: .topBarTrailing) {
                Menu("Choose a Picture", systemImage: "photo.badge.plus") {
                  Button("Photos", systemImage: "photo.on.rectangle") { photos = true }
                  Button("Files", systemImage: "folder") { files = true }
                }.disabled(busy)
              }
              ToolbarItemGroup(placement: .bottomBar) { tools(image, value).disabled(busy) }
            }
            ToolbarItem(placement: .confirmationAction) { accept }
          }
      }
    #else
      editor.frame(minWidth: 480, minHeight: 360)
    #endif
  }
  @ViewBuilder var sourceButtons: some View {
    Button("Photos", systemImage: "photo.on.rectangle") { photos = true }
    Button("Files", systemImage: "folder") { files = true }
  }
  var editor: some View {
    VStack(spacing: 12) {
      #if os(macOS)
        Text(n.title.isEmpty ? "Choose Image" : n.title).font(.headline)
      #endif
      if let image, let value = Binding($edit) {
        CropSurface(image: image, round: n["shape"] == "round", edit: value)
        HStack {
          Image(systemName: "level")
          Slider(
            value: Binding(
              get: { value.wrappedValue.degrees },
              set: { value.wrappedValue.degrees = ($0 * 2).rounded() / 2 }), in: -45...45
          ) { Text("Straighten") }.labelsHidden()
          Text(value.wrappedValue.degrees.formatted() + "°").monospacedDigit().frame(minWidth: 52)
        }
        #if os(macOS)
          HStack { tools(image, value) }.buttonStyle(.bordered)
        #endif
      } else if !busy {
        ContentUnavailableView("Choose a Picture", systemImage: "photo")
      }
      if !error.isEmpty { Text(error) }
      #if os(macOS)
        HStack {
          sourceButtons
          Spacer()
          cancel
          accept
        }
      #else
        if image == nil { HStack { sourceButtons } }
      #endif
    }.padding().frame(idealWidth: 620, idealHeight: 480)
      .disabled(busy).overlay { if busy { ProgressView() } }
      .task { if !n["path"].isEmpty { await load(URL(fileURLWithPath: n["path"])) } }
      .photosPicker(isPresented: $photos, selection: $photo, matching: .images)
      .task(id: photo) {
        guard let photo else { return }
        busy = true
        defer { busy = false }
        do {
          let data = try await photo.loadTransferable(type: Data.self)
          await load(nil, bytes: data)
        } catch { self.error = error.localizedDescription }
      }
      .fileImporter(isPresented: $files, allowedContentTypes: [.image]) { result in
        switch result {
        case .success(let url):
          if !host.files.scoped.contains(url), url.startAccessingSecurityScopedResource() {
            host.files.scoped.insert(url)
          }
          host.files.allowed.insert(url)
          Task { await load(url) }
        case .failure(let issue): error = issue.localizedDescription
        }
      }.fileDialogDefaultDirectory(n["folder"].isEmpty ? nil : URL(fileURLWithPath: n["folder"]))
  }
}
