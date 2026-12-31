// A box: shadows, background, gradients, a picture, rings and a border, as with CSS

import CoreGraphics
import SwiftUI

struct BoxView: View {
  let look: BoxLook
  let radii: Four

  var body: some View {
    if look.isPlain {
      // No pixels of its own, however large it is
      PlainBox(radii: radii).fill(look.background.color)
    } else {
      drawn
    }
  }

  private var drawn: some View {
    let (look, radii) = (self.look, self.radii)
    let bleed: CGFloat = look.bleed
    let image: CGImage? = look.image.flatMap { Assets.shared.pictures[$0.id] }
    return Canvas { (context: inout GraphicsContext, size: CGSize) in
      let rect = CGRect(origin: .zero, size: size).insetBy(dx: bleed, dy: bleed)
      let drawing = BoxDrawing(
        look: look, rect: rect, corners: Corners(radii, in: rect.size), image: image)
      drawing.draw(context)
    }
    .padding(-bleed)
  }
}

struct PlainBox: Shape {
  let radii: Four

  func path(in rect: CGRect) -> Path { roundedPath(rect, Corners(radii, in: rect.size)) }
}

/// The outlines are on top of what is in the box.
struct OutlineView: View {
  let outlines: [OutlineLook]
  let radii: Four

  var body: some View {
    let widths: [Double] = outlines.map { $0.isInside ? 0 : $0.width }
    let bleed: CGFloat = CGFloat((widths.max() ?? 0).rounded(.up))
    Canvas { (context: inout GraphicsContext, size: CGSize) in
      let rect = CGRect(origin: .zero, size: size).insetBy(dx: bleed, dy: bleed)
      let corners = Corners(radii, in: rect.size)
      for outline in outlines {
        let out: Double = outline.isInside ? 0 : -outline.width
        let into: Double = outline.isInside ? outline.width : 0
        let path = ringPath(
          rect.inset(out), corners.inset(out), rect.inset(into), corners.inset(into))
        context.fill(path, with: .color(outline.color.color), style: ringStyle)
      }
    }
    .padding(-bleed)
  }
}

extension BoxLook {
  /// How far its shadows go beyond it
  fileprivate var bleed: CGFloat {
    var most: Double = 0
    for shadow in shadows {
      let far: Double = max(abs(shadow.x), abs(shadow.y))
      // Three times the standard deviation is as good as all of it.
      most = max(most, far + max(0, shadow.spread) + 1.5 * shadow.blur)
    }
    return CGFloat(most.rounded(.up))
  }
}

private struct BoxDrawing {
  let look: BoxLook
  let rect: CGRect
  let corners: Corners
  let image: CGImage?

  func draw(_ context: GraphicsContext) {
    let shape: Path = roundedPath(rect, corners)
    for shadow in look.shadows.reversed() { drawShadow(shadow, shape, context) }
    if look.background.d > 0 { context.fill(shape, with: .color(look.background.color)) }
    for gradient in look.gradients { drawGradient(gradient, shape, context) }
    if let image = image, let place = look.image { drawImage(image, place, shape, context) }
    for index in look.rings.indices { drawRing(look.rings[index], index, context) }
    drawBorder(context)
  }

  private func drawShadow(_ shadow: ShadowLook, _ shape: Path, _ context: GraphicsContext) {
    let grown: CGRect = rect.insetBy(dx: CGFloat(-shadow.spread), dy: CGFloat(-shadow.spread))
    guard !grown.isNull, shadow.color.d > 0 else { return }
    let place: CGRect = grown.offsetBy(dx: CGFloat(shadow.x), dy: CGFloat(shadow.y))
    let path: Path = roundedPath(place, corners.inset(-shadow.spread))
    var around: GraphicsContext = context
    // Nothing is below the box itself, which one can see through.
    around.clip(to: shape, options: .inverse)
    around.drawLayer { (layer: inout GraphicsContext) in
      if shadow.blur > 0 { layer.addFilter(.blur(radius: CGFloat(shadow.blur / 2))) }
      layer.fill(path, with: .color(shadow.color.color))
    }
  }

  private func drawGradient(_ look: GradientLook, _ shape: Path, _ context: GraphicsContext) {
    // One that repeats begins again after its last color, not at the end of the line.
    var (first, last): (Double, Double) = (0, 1)
    if look.repeats, let start = look.stops.first?.at, let end = look.stops.last?.at, end > start {
      (first, last) = (start, end)
    }
    let stops: [Gradient.Stop] = look.stops.map {
      Gradient.Stop(color: $0.color.color, location: CGFloat(($0.at - first) / (last - first)))
    }
    let gradient = Gradient(stops: stops)
    let options: GraphicsContext.GradientOptions = look.repeats ? .repeat : []
    switch look.shape {
    case .linear(let line):
      func along(_ at: Double) -> CGPoint {
        let x: Double = line.from.x + (line.to.x - line.from.x) * at
        let y: Double = line.from.y + (line.to.y - line.from.y) * at
        return CGPoint(x: rect.minX + CGFloat(x), y: rect.minY + CGFloat(y))
      }
      let shading: GraphicsContext.Shading = .linearGradient(
        gradient, startPoint: along(first), endPoint: along(last), options: options)
      context.fill(shape, with: shading)
    case .radial(let oval):
      guard oval.radius.x > 0, oval.radius.y > 0 else { return }
      // An ellipse is a circle that is stretched.
      let stretch: CGFloat = CGFloat(oval.radius.y / oval.radius.x)
      let center = CGPoint(
        x: rect.minX + CGFloat(oval.center.x), y: rect.minY + CGFloat(oval.center.y))
      let matrix = CGAffineTransform(translationX: center.x, y: center.y).scaledBy(x: 1, y: stretch)
      var stretched: GraphicsContext = context
      stretched.concatenate(matrix)
      let shading: GraphicsContext.Shading = .radialGradient(
        gradient, center: .zero, startRadius: CGFloat(oval.radius.x * first),
        endRadius: CGFloat(oval.radius.x * last), options: options)
      stretched.fill(shape.applying(matrix.inverted()), with: shading)
    }
  }

  private func drawImage(
    _ image: CGImage, _ look: ImageLook, _ shape: Path, _ context: GraphicsContext
  ) {
    var tinted: GraphicsContext = context
    if corners.largest > 0 { tinted.clip(to: shape) }
    let tint: Four = look.tint
    if tint.a != 1 || tint.b != 1 || tint.c != 1 {
      tinted.addFilter(.colorMultiply(Four(tint.a, tint.b, tint.c, 1).color))
    }
    tinted.opacity = tint.d
    for part in look.parts {
      let to: CGRect = part.to.rect.offsetBy(dx: rect.minX, dy: rect.minY)
      drawPart(image, part.from, to, tinted)
    }
  }

  private func drawRing(_ ring: Ring, _ index: Int, _ context: GraphicsContext) {
    let (from, to) = (Double(index), Double(index + 1))
    let outer: CGRect = rect.inset(from)
    let inner: CGRect = rect.inset(to)
    guard outer.width > 0, outer.height > 0 else { return }
    if ring.isDotted {
      drawDots(ring, outer, context)
      return
    }
    let path = ringPath(outer, corners.inset(from), inner, corners.inset(to))
    if ring.start == ring.end {
      context.fill(path, with: .color(ring.start.color), style: ringStyle)
      return
    }
    // The corners between both belong to the end.
    let half: CGFloat = min(outer.width, outer.height) / 2
    let isRound: Bool = corners.largest > 0
    let edge: CGFloat = isRound ? 0 : 1
    let reach: CGFloat = isRound ? half : 1
    let start: Path = polygon([
      CGPoint(x: outer.minX, y: outer.minY),
      CGPoint(x: outer.maxX - edge, y: outer.minY),
      CGPoint(x: outer.maxX - reach, y: outer.minY + reach),
      CGPoint(x: outer.minX + reach, y: outer.minY + reach),
      CGPoint(x: outer.minX + reach, y: outer.maxY - reach),
      CGPoint(x: outer.minX, y: outer.maxY - edge),
    ])
    var first: GraphicsContext = context
    first.clip(to: start)
    first.fill(path, with: .color(ring.start.color), style: ringStyle)
    var second: GraphicsContext = context
    second.clip(to: start, options: .inverse)
    second.fill(path, with: .color(ring.end.color), style: ringStyle)
  }

  /// Every other pixel, like the squares of a chessboard
  private func drawDots(_ ring: Ring, _ outer: CGRect, _ context: GraphicsContext) {
    let columns = Int(outer.width.rounded())
    let rows = Int(outer.height.rounded())
    var start = Path()
    var end = Path()
    for row in 0..<max(0, rows) {
      let isEdge: Bool = row == 0 || row == rows - 1
      let step: Int = isEdge ? 1 : max(1, columns - 1)
      for column in stride(from: 0, to: columns, by: step) where (row + column) % 2 == 0 {
        let x: CGFloat = outer.minX + CGFloat(column)
        let y: CGFloat = outer.minY + CGFloat(row)
        let dot = CGRect(x: x, y: y, width: 1, height: 1)
        if row == rows - 1 || column == columns - 1 { end.addRect(dot) } else { start.addRect(dot) }
      }
    }
    context.fill(start, with: .color(ring.start.color))
    context.fill(end, with: .color(ring.end.color))
  }

  private func drawBorder(_ context: GraphicsContext) {
    let border: Four = look.border
    let colors: [Four] = look.borderColors
    guard !border.isZero, colors.count == 4 else { return }
    let path = ringPath(rect, corners, rect.inset(border), corners.inset(border))
    if colors.allSatisfy({ $0 == colors[0] }) {
      context.fill(path, with: .color(colors[0].color), style: ringStyle)
      return
    }
    let widths: [Double] = [border.a, border.b, border.c, border.d]
    let sides: [Path] = borderSides()
    for side in 0..<4 where widths[side] > 0 && colors[side].d > 0 {
      var part: GraphicsContext = context
      part.clip(to: sides[side])
      part.fill(path, with: .color(colors[side].color), style: ringStyle)
    }
  }

  /// The parts of the box that belong to the top, right, bottom and left. They meet in the corners at an angle.
  private func borderSides() -> [Path] {
    let border: Four = look.border
    func meet(_ corner: CGPoint, _ x: Double, _ y: Double) -> CGPoint {
      // As far in as a round corner needs, but not beyond the middle
      let least: Double = max(0.5, min(abs(x), abs(y)))
      let far: Double = max(1, Double(corners.largest) / least)
      let wide: Double = Double(rect.width) / 2
      let high: Double = Double(rect.height) / 2
      let dx: Double = max(-wide, min(wide, x * far))
      let dy: Double = max(-high, min(high, y * far))
      return CGPoint(x: corner.x + CGFloat(dx), y: corner.y + CGFloat(dy))
    }
    let tl = CGPoint(x: rect.minX, y: rect.minY)
    let tr = CGPoint(x: rect.maxX, y: rect.minY)
    let br = CGPoint(x: rect.maxX, y: rect.maxY)
    let bl = CGPoint(x: rect.minX, y: rect.maxY)
    let inTL: CGPoint = meet(tl, border.d, border.a)
    let inTR: CGPoint = meet(tr, -border.b, border.a)
    let inBR: CGPoint = meet(br, -border.b, -border.c)
    let inBL: CGPoint = meet(bl, border.d, -border.c)
    return [
      polygon([tl, tr, inTR, inTL]), polygon([tr, br, inBR, inTR]),
      polygon([br, bl, inBL, inBR]), polygon([bl, tl, inTL, inBL]),
    ]
  }
}

/// Draw a part of a picture, which is flipped if its width or height is negative.
func drawPart(_ image: CGImage, _ from: Four, _ to: CGRect, _ context: GraphicsContext) {
  // This makes the width and height positive.
  let source: CGRect = from.rect.standardized
  guard source.width > 0, source.height > 0, to.width > 0, to.height > 0 else { return }
  var placed: GraphicsContext = context
  if from.c < 0 || from.d < 0 {
    placed.translateBy(x: to.midX, y: to.midY)
    placed.scaleBy(x: from.c < 0 ? -1 : 1, y: from.d < 0 ? -1 : 1)
    placed.translateBy(x: -to.midX, y: -to.midY)
  }
  let whole = CGRect(x: 0, y: 0, width: image.width, height: image.height)
  if source == source.integral && whole.contains(source) {
    // Nothing of what is next to it gets into its edges.
    guard let part: CGImage = source == whole ? image : image.cropping(to: source) else { return }
    placed.draw(Image(decorative: part, scale: 1), in: to)
    return
  }
  let x: CGFloat = to.width / source.width
  let y: CGFloat = to.height / source.height
  placed.clip(to: Path(to))
  let all = CGRect(
    x: to.minX - source.minX * x, y: to.minY - source.minY * y, width: whole.width * x,
    height: whole.height * y)
  placed.draw(Image(decorative: image, scale: 1), in: all)
}
