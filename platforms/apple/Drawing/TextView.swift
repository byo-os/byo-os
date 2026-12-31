// Letters that the engine has placed already. Core Text only draws their shapes.

import CoreGraphics
import CoreText
import SwiftUI

struct TextView: View {
  let text: DrawnText
  let isHidden: Bool

  var body: some View {
    let bleed: CGFloat = text.bleed
    let drawing = TextDrawing(text)
    Canvas { (context: inout GraphicsContext, size: CGSize) in
      var moved: GraphicsContext = context
      moved.translateBy(x: bleed, y: bleed)
      drawing.draw(moved, height: size.height - 2 * bleed)
    }
    .padding(-bleed)
    .accessibilityElement()
    .accessibilityLabel(Text(verbatim: text.content))
    .accessibilityAddTraits(.isStaticText)
    .accessibilityHidden(isHidden || text.content.isEmpty)
  }
}

extension DrawnText {
  /// Letters can be larger than their line.
  fileprivate var bleed: CGFloat {
    let largest: Double = runs.map { $0.size }.max() ?? 0
    var far: Double = 0
    if let shadow = shadow { far = max(abs(shadow.offset.x), abs(shadow.offset.y)) }
    return CGFloat((largest / 2 + far).rounded(.up))
  }
}

/// A text with its fonts and pictures
private struct TextDrawing {
  private struct Run {
    let font: CTFont
    let color: CGColor
    let glyphs: [CGGlyph]
    let places: [CGPoint]
  }

  private let text: DrawnText
  private let runs: [Run]
  private let images: [CGImage?]

  @MainActor init(_ text: DrawnText) {
    self.text = text
    var runs: [Run] = []
    for run in text.runs {
      guard let font = Assets.shared.font(run.font, run.size) else { continue }
      let glyphs: [CGGlyph] = run.glyphs.map { CGGlyph($0.number) }
      let places: [CGPoint] = run.glyphs.map { CGPoint(x: $0.x, y: $0.y) }
      runs.append(Run(font: font, color: run.color.cgColor, glyphs: glyphs, places: places))
    }
    self.runs = runs
    images = text.pictures.map { Assets.shared.pictures[$0.id] }
  }

  func draw(_ context: GraphicsContext, height: CGFloat) {
    for mark in text.below { drawMark(mark, context) }
    if let shadow = text.shadow {
      var moved: GraphicsContext = context
      moved.translateBy(x: CGFloat(shadow.offset.x), y: CGFloat(shadow.offset.y))
      drawLetters(moved, height, shadow.color.cgColor)
    }
    drawLetters(context, height, nil)
    for (picture, image) in zip(text.pictures, images) {
      if let image = image { drawPart(image, picture.from, picture.to.rect, context) }
    }
    for mark in text.above { drawMark(mark, context) }
  }

  private func drawMark(_ mark: Mark, _ context: GraphicsContext) {
    let rect: CGRect = mark.rect.rect
    let radii = Four(mark.radius, mark.radius, mark.radius, mark.radius)
    let path: Path = roundedPath(rect, Corners(radii, in: rect.size))
    context.fill(path, with: .color(mark.color.color))
  }

  private func drawLetters(
    _ context: GraphicsContext, _ height: CGFloat, _ color: CGColor?
  ) {
    context.withCGContext { (cg: CGContext) in
      cg.saveGState()
      // Core Text goes up, and so do its letters.
      cg.translateBy(x: 0, y: height)
      cg.scaleBy(x: 1, y: -1)
      cg.textMatrix = .identity
      cg.setShouldAntialias(true)
      // This would make them bolder than ours.
      cg.setShouldSmoothFonts(false)
      cg.setAllowsFontSubpixelPositioning(true)
      cg.setShouldSubpixelPositionFonts(true)
      cg.setAllowsFontSubpixelQuantization(false)
      for run in runs {
        cg.setFillColor(color ?? run.color)
        let places: [CGPoint] = run.places.map { CGPoint(x: $0.x, y: height - $0.y) }
        CTFontDrawGlyphs(run.font, run.glyphs, places, run.glyphs.count, cg)
      }
      cg.restoreGState()
    }
  }
}
