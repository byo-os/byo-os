import CoreImage
import ImageIO
import PDFKit
import SwiftUI

struct Mark {
  var fields: [String: String]
  var points: [CGPoint]
  var strokes: [[CGPoint]]
  init(_ row: [String: String]) {
    fields = row
    strokes = (row["at"] ?? "").split(separator: ";").map { stroke in
      stroke.split(separator: " ").compactMap { pair in
        let xy = pair.split(separator: ",").compactMap { Double($0) }
        guard xy.count >= 2, abs(xy[0]) < 1e6, abs(xy[1]) < 1e6 else { return nil }
        return CGPoint(x: xy[0], y: xy[1])
      }
    }
    points = strokes.flatMap { $0 }
  }
  var props: [String: String] {
    var values = fields
    if values["at"] == nil {
      values["at"] = points.map { "\($0.x),\($0.y)" }.joined(separator: " ")
    }
    return values
  }
  var kind: String { fields["kind"] ?? "pen" }
  // Selection moves every stroke together. Keep pressure samples and pen lifts
  // intact when re-emitting marks originally written by another runtime.
  func moved(by delta: CGSize) -> Mark {
    var copy = props
    copy["at"] = copy["at"]?.split(separator: ";").map { stroke in
      stroke.split(separator: " ").map { pair in
        var values = pair.components(separatedBy: ",")
        guard values.count >= 2, let x = Double(values[0]), let y = Double(values[1]) else {
          return String(pair)
        }
        values[0] = String(x + delta.width)
        values[1] = String(y + delta.height)
        return values.joined(separator: ",")
      }.joined(separator: " ")
    }.joined(separator: ";")
    return Mark(copy)
  }
  var width: Double {
    min(10000, max(0.1, Double(fields["width"] ?? "") ?? 4))
  }
  static func width(_ raw: String, kind: String, page: CGSize) -> String {
    let unit = max(0.2, max(page.width, page.height) / 1000)
    let factor: Double = ["marker", "note", "text", "number"].contains(kind) ? 5 : 1
    return String(min(64, max(0.5, Double(raw) ?? 4)) * unit * factor)
  }
  func hit(_ point: CGPoint, tolerance: CGFloat) -> Bool {
    let path = shape
    if ["note", "text", "number", "rect", "oval", "cover", "pixels", "blur"].contains(kind),
      path.contains(point)
    {
      return true
    }
    return path.strokedPath(
      StrokeStyle(lineWidth: width + tolerance * 2, lineCap: .round, lineJoin: .round)
    ).contains(point)
  }
  var shape: Path {
    var path = Path()
    guard let a = points.first, let b = points.last else { return path }
    let box = CGRect(x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y).standardized
    switch kind {
    case "number":
      path.addEllipse(
        in: CGRect(
          x: a.x - 0.95 * width, y: a.y - 0.95 * width, width: 1.9 * width, height: 1.9 * width))
    case "text", "note":
      let text = fields["text"] ?? ""
      let lines = text.components(separatedBy: "\n")
      let note = kind == "note"
      let length = max(1, lines.map { $0.count }.max() ?? 0)
      let count =
        note ? lines.reduce(0) { $0 + max(1, Int(ceil(Double($1.count) / 22))) } : lines.count
      path.addRect(
        CGRect(
          x: a.x, y: a.y, width: width * (note ? 15.4 : Double(length) * 0.65),
          height: width * (Double(count) * 1.3 + (note ? 1.4 : 0))))
    case "oval": path.addEllipse(in: box)
    case "rect", "cover", "pixels", "blur": path.addRect(box)
    case "line", "arrow":
      path.move(to: a)
      path.addLine(to: b)
      if kind == "arrow" {
        let angle = atan2(b.y - a.y, b.x - a.x)
        let extent = min(32, hypot(b.x - a.x, b.y - a.y) / 3)
        for delta in [-0.5, 0.5] {
          path.move(to: b)
          path.addLine(
            to: CGPoint(x: b.x - extent * cos(angle + delta), y: b.y - extent * sin(angle + delta)))
        }
      }
    default:
      if strokes.count > 1 {
        for stroke in strokes { path.addLines(stroke) }
      } else {
        path.addLines(points)
      }
    }
    return path
  }
  func draw(_ context: inout GraphicsContext, selected: Bool = false) {
    if ["pixels", "blur"].contains(kind) && !selected { return }
    let color = kind == "cover" ? Color.black : Color.resolve(fields["color"] ?? "") ?? .black
    if let text = fields["text"], let point = points.first {
      let label = Text(verbatim: text).font(.system(size: width))
      if kind == "number" {
        context.fill(shape, with: .color(color))
        context.draw(label.foregroundColor(.white), at: point, anchor: .center)
      } else if kind == "note" {
        let paper = shape.boundingRect
        context.fill(shape, with: .color(Color(red: 1, green: 0.945, blue: 0.6)))
        context.draw(
          label.foregroundColor(.black), in: paper.insetBy(dx: 0.7 * width, dy: 0.7 * width))
      } else {
        context.draw(label.foregroundColor(color), at: point, anchor: .topLeading)
      }
    } else if fields["fill"] == "true" || kind == "cover" {
      context.fill(shape, with: .color(color))
    } else {
      context.stroke(
        shape, with: .color(color.opacity(kind == "marker" ? 0.4 : 1)),
        style: StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round))
    }
    if selected {
      context.stroke(
        Path(shape.boundingRect.insetBy(dx: -6, dy: -6)), with: .color(.accentColor), lineWidth: 2)
    }
  }
}

extension Host {
  func readMarks(_ text: String) -> [Mark]? {
    if text.isEmpty { return [] }
    guard let data = channel?.exchange(Data(json(["marks": text]).utf8), feed: false),
      let items = try? JSONDecoder().decode([[String: String]].self, from: data)
    else { return nil }
    return items.map(Mark.init)
  }
  func changedMarks(_ items: [Mark], _ n: Node) {
    let payload: Object = ["page": Int(n["page"]) ?? 1, "items": items.map(\.props)]
    if let data = channel?.exchange(Data(json(["marks": payload]).utf8), feed: false), !data.isEmpty
    {
      event(n, "change", ["data": String(decoding: data, as: UTF8.self), "undo": true])
    }
  }
  func savePage(_ node: Node, _ fields: Object) async throws -> Object {
    let original = URL(fileURLWithPath: node["path"])
    let ext = original.pathExtension.lowercased()
    let path = fields["to"] as? String
    func pictureFormat(_ name: String?) -> String? {
      switch name?.lowercased() {
      case "png", "image/png": return "png"
      case "jpg", "jpeg", "image/jpeg", "image/jpg": return "jpg"
      case "webp", "image/webp": return "webp"
      default: return nil
      }
    }
    let requested = pictureFormat(fields["format"] as? String)
    let suffix = ext == "pdf" ? ext : requested ?? pictureFormat(ext) ?? "png"
    let destination = path.map { URL(fileURLWithPath: $0) } ?? PictureFile.temporary(suffix)
    guard path == nil || files.allowed.contains(destination) else {
      throw CocoaError(.fileWriteNoPermission)
    }
    let data = fields["data"] as? String ?? node["data"]
    if ext == "pdf" {
      return try await Task.detached(priority: .userInitiated) {
        try PDFMarks.save(original, to: destination, marks: data)
      }.value
    }
    guard let marks = readMarks(data) else { throw CocoaError(.fileWriteUnsupportedScheme) }
    func render(_ i: Int) throws -> CGImage {
      guard let source = PageImage.read(original, i, 6400) else {
        throw CocoaError(.fileReadCorruptFile)
      }
      let size = source.sizes[i - 1]
      if max(size.width, size.height) > 6400 { throw CocoaError(.fileReadTooLarge) }
      let selected = marks.filter { $0.fields["page"] == String(i) }
      if selected.isEmpty { return source.image }
      let renderer = ImageRenderer(
        content: MarkedPage(image: source.image, dimensions: size, marks: selected)
          .frame(width: size.width, height: size.height))
      renderer.scale = CGFloat(source.image.width) / size.width
      guard let image = renderer.cgImage else { throw CocoaError(.fileWriteUnknown) }
      return image
    }
    guard let format = requested ?? pictureFormat(destination.pathExtension) else {
      throw CocoaError(.fileWriteUnsupportedScheme)
    }
    // Flattening writes one frame. Never replace a multiframe original with it.
    if original.resolvingSymlinksInPath() == destination.resolvingSymlinksInPath(),
      let input = CGImageSourceCreateWithURL(original as CFURL, nil),
      CGImageSourceGetCount(input) > 1
    {
      throw CocoaError(.fileWriteUnsupportedScheme)
    }
    guard let bytes = PictureFile.encode(try render(1), format: format) else {
      throw CocoaError(.fileWriteUnknown)
    }
    try bytes.write(to: destination, options: .atomic)
    return ["path": destination.path, "flattened": true]
  }
}

private let effects = CIContext()
struct MarkedPage: View {
  let image: CGImage
  let dimensions: CGSize
  let marks: [Mark]
  var selected: Int?
  var processed: CGImage {
    var source = CIImage(cgImage: image)
    let sx = CGFloat(image.width) / dimensions.width
    let sy = CGFloat(image.height) / dimensions.height
    var changed = false
    for mark in marks where mark.kind == "blur" || mark.kind == "pixels" {
      let box = mark.shape.boundingRect
      let rect = CGRect(
        x: box.minX * sx, y: (dimensions.height - box.maxY) * sy, width: box.width * sx,
        height: box.height * sy
      ).intersection(source.extent)
      guard !rect.isEmpty else { continue }
      let amount = max(5, min(100, source.extent.width / 60))
      let filtered =
        mark.kind == "blur"
        ? source.clampedToExtent().applyingFilter(
          "CIGaussianBlur", parameters: [kCIInputRadiusKey: amount])
        : source.applyingFilter("CIPixellate", parameters: [kCIInputScaleKey: amount])
      source = filtered.cropped(to: rect).composited(over: source)
      changed = true
    }
    return changed ? effects.createCGImage(source, from: source.extent) ?? image : image
  }
  var body: some View {
    Image(decorative: processed, scale: 1).resizable().overlay {
      Canvas { context, size in
        context.scaleBy(x: size.width / dimensions.width, y: size.height / dimensions.height)
        for (index, mark) in marks.enumerated() { mark.draw(&context, selected: selected == index) }
      }
    }
  }
}

struct Markup: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State var page: PageImage?
  @State var marks: [Mark] = []
  @State var draft: Mark?
  @State var moving: (index: Int, original: Mark)?
  @State var selected: Int?
  @State var writing = false
  @State var text = ""
  var number: Int { max(1, Int(n["page"]) ?? 1) }
  func commit() {
    guard var mark = draft else { return }
    draft = nil
    if ["line", "arrow", "rect", "oval", "cover", "pixels", "blur"].contains(mark.kind),
      let a = mark.points.first, let b = mark.points.last
    {
      mark.points = [a, b]
    }
    if ["note", "text"].contains(mark.kind) { mark.fields["text"] = text }
    if mark.kind == "number" {
      mark.fields["text"] = String(marks.filter { $0.kind == "number" }.count + 1)
    }
    marks.append(mark)
    host.changedMarks(marks, n)
  }
  func select(_ i: Int?) {
    selected = i
    host.event(n, "select", i == nil ? [:] : ["selected": true])
  }
  func command(_ op: Object) {
    let name = op["name"] as? String
    if name == "sign" {
      host.requestSignature(n)
      return
    }
    if name == "clear" {
      marks.removeAll()
      select(nil)
    } else if name == "deselect" {
      select(nil)
      return
    } else if let selected, marks.indices.contains(selected) {
      switch name {
      case "delete":
        marks.remove(at: selected)
        select(nil)
      case "fill":
        marks[selected].fields["fill"] = marks[selected].fields["fill"] == "true" ? nil : "true"
      case "color": marks[selected].fields["color"] = op["value"] as? String
      case "width":
        guard let page, number <= page.sizes.count, let value = op["value"] as? String else {
          return
        }
        marks[selected].fields["width"] = Mark.width(
          value, kind: marks[selected].kind, page: page.sizes[number - 1])
      default: return
      }
    } else {
      return
    }
    host.changedMarks(marks, n)
  }
  var body: some View {
    Group {
      if let page, number <= page.sizes.count {
        let size = page.sizes[number - 1]
        GeometryReader { geo in
          MarkedPage(
            image: page.image, dimensions: size,
            marks: marks
              + (draft.flatMap { ["select", "eraser", "signature"].contains($0.kind) ? nil : [$0] }
                ?? []),
            selected: selected
          )
          .contentShape(Rectangle()).gesture(
            DragGesture(minimumDistance: 0).onChanged { value in
              let point = CGPoint(
                x: value.location.x * size.width / max(1, geo.size.width),
                y: value.location.y * size.height / max(1, geo.size.height))
              if draft == nil {
                let kind = n["tool"].isEmpty ? "pen" : n["tool"]
                var mark = Mark([
                  "kind": kind, "width": Mark.width(n["width"], kind: kind, page: size),
                  "color": n["color"],
                ])
                if n.has("fill") && ["rect", "oval"].contains(kind) {
                  mark.fields["fill"] = "true"
                }
                draft = mark
                if kind == "select" || kind == "eraser" {
                  let tolerance = 10 * size.width / max(1, geo.size.width)
                  let hit = marks.lastIndex { $0.hit(point, tolerance: tolerance) }
                  select(hit)
                  if kind == "select", let hit { moving = (hit, marks[hit]) }
                }
              }
              if let moving, marks.indices.contains(moving.index) {
                let delta = CGSize(
                  width: value.translation.width * size.width / max(1, geo.size.width),
                  height: value.translation.height * size.height / max(1, geo.size.height))
                marks[moving.index] = moving.original.moved(by: delta)
              }
              draft?.points.append(point)
            }.onEnded { _ in
              guard let mark = draft, !mark.points.isEmpty else { return }
              switch mark.kind {
              case "select", "eraser":
                draft = nil
                if let moving, marks.indices.contains(moving.index),
                  marks[moving.index].points != moving.original.points
                {
                  host.changedMarks(marks, n)
                }
                moving = nil
                if mark.kind == "eraser" { command(["name": "delete"]) }
              case "signature":
                draft = nil
                if let point = mark.points.first {
                  host.requestSignature(n, at: point, pageWidth: size.width)
                }
              case "note", "text":
                text = ""
                writing = true
              default: commit()
              }
            }
          ).allowsHitTesting(!n.has("read-only"))
        }
      } else {
        ProgressView()
      }
    }
    .task(id: [n["path"], n["page"], n["modified"], n["detail"]]) {
      let url = URL(fileURLWithPath: n["path"])
      let index = number
      let detail = Int(n["detail"]) ?? 2000
      let result = await Task.detached { PageImage.read(url, index, detail, editing: true) }.value
      if !Task.isCancelled {
        page = result
        guard let result, index <= result.sizes.count else {
          host.event(n, "load", ["error": "Unable to open page"])
          return
        }
        let data = host.nodes[n.id]?["data"] ?? n["data"]
        marks = host.readMarks(data.isEmpty ? result.embeddedMarks : data) ?? []
        let size = result.sizes[index - 1]
        var info = result.information
        info["kind"] = result.type
        info["width"] = String(Int(size.width))
        info["height"] = String(Int(size.height))
        if !result.embeddedMarks.isEmpty { info["data"] = result.embeddedMarks }
        host.event(n, "load", info)
      }
    }
    .onChange(of: n["data"], initial: true) { _, data in
      marks = host.readMarks(data.isEmpty ? page?.embeddedMarks ?? "" : data) ?? []
    }
    .onReceive(host.signaturePlaced) { id, mark in
      guard id == n.id else { return }
      marks.append(mark)
      host.event(n, "tool", ["value": "select"])
      select(marks.count - 1)
      host.changedMarks(marks, n)
    }
    .onReceive(host.markupCommands) { id, op in if id == n.id { command(op) } }
    .alert(n.title, isPresented: $writing) {
      TextField("Text", text: $text)
      Button("Add") { commit() }
      Button("Cancel", role: .cancel) { draft = nil }
    }
  }
}
