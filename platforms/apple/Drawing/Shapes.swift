// Rectangles with corners that differ

import CoreGraphics
import SwiftUI

/// How round each corner is, in both directions
struct Corners: Equatable {
  var topLeft: CGSize = .zero
  var topRight: CGSize = .zero
  var bottomRight: CGSize = .zero
  var bottomLeft: CGSize = .zero

  init(_ radii: Four, in size: CGSize) {
    let most: Double = max(0, Double(min(size.width, size.height)) / 2)
    topLeft = Corners.round(min(radii.a, most))
    topRight = Corners.round(min(radii.b, most))
    bottomRight = Corners.round(min(radii.c, most))
    bottomLeft = Corners.round(min(radii.d, most))
  }

  private static func round(_ radius: Double) -> CGSize { CGSize(width: radius, height: radius) }

  /// Those of a rectangle that is smaller on each side by `by`, or larger if it is negative. Sharp ones stay sharp.
  func inset(_ by: Four) -> Corners {
    func less(_ size: CGSize, _ x: Double, _ y: Double) -> CGSize {
      guard size.width > 0, size.height > 0 else { return .zero }
      let width: CGFloat = max(0, size.width - CGFloat(x))
      let height: CGFloat = max(0, size.height - CGFloat(y))
      return CGSize(width: width, height: height)
    }
    var new = self
    new.topLeft = less(topLeft, by.d, by.a)
    new.topRight = less(topRight, by.b, by.a)
    new.bottomRight = less(bottomRight, by.b, by.c)
    new.bottomLeft = less(bottomLeft, by.d, by.c)
    return new
  }

  func inset(_ by: Double) -> Corners { inset(Four(by, by, by, by)) }

  var largest: CGFloat {
    let top: CGFloat = max(topLeft.width, topRight.width)
    let bottom: CGFloat = max(bottomLeft.width, bottomRight.width)
    return max(top, bottom)
  }
}

extension CGRect {
  /// Smaller by top, right, bottom and left, but never inside out
  func inset(_ by: Four) -> CGRect {
    let width: CGFloat = max(0, self.width - CGFloat(by.b + by.d))
    let height: CGFloat = max(0, self.height - CGFloat(by.a + by.c))
    return CGRect(x: minX + CGFloat(by.d), y: minY + CGFloat(by.a), width: width, height: height)
  }

  func inset(_ by: Double) -> CGRect { inset(Four(by, by, by, by)) }
}

func roundedPath(_ rect: CGRect, _ corners: Corners) -> Path {
  guard corners.largest > 0 else { return Path(rect) }
  // How far the handles of a curve are from the corner, for a quarter of a circle
  let k: CGFloat = 1 - 0.5522847498
  let (tl, tr) = (corners.topLeft, corners.topRight)
  let (br, bl) = (corners.bottomRight, corners.bottomLeft)
  var path = Path()
  path.move(to: CGPoint(x: rect.minX + tl.width, y: rect.minY))
  path.addLine(to: CGPoint(x: rect.maxX - tr.width, y: rect.minY))
  path.addCurve(
    to: CGPoint(x: rect.maxX, y: rect.minY + tr.height),
    control1: CGPoint(x: rect.maxX - tr.width * k, y: rect.minY),
    control2: CGPoint(x: rect.maxX, y: rect.minY + tr.height * k))
  path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - br.height))
  path.addCurve(
    to: CGPoint(x: rect.maxX - br.width, y: rect.maxY),
    control1: CGPoint(x: rect.maxX, y: rect.maxY - br.height * k),
    control2: CGPoint(x: rect.maxX - br.width * k, y: rect.maxY))
  path.addLine(to: CGPoint(x: rect.minX + bl.width, y: rect.maxY))
  path.addCurve(
    to: CGPoint(x: rect.minX, y: rect.maxY - bl.height),
    control1: CGPoint(x: rect.minX + bl.width * k, y: rect.maxY),
    control2: CGPoint(x: rect.minX, y: rect.maxY - bl.height * k))
  path.addLine(to: CGPoint(x: rect.minX, y: rect.minY + tl.height))
  path.addCurve(
    to: CGPoint(x: rect.minX + tl.width, y: rect.minY),
    control1: CGPoint(x: rect.minX, y: rect.minY + tl.height * k),
    control2: CGPoint(x: rect.minX + tl.width * k, y: rect.minY))
  path.closeSubpath()
  return path
}

/// What is between two of them. Fill it with `ringStyle`.
func ringPath(_ outer: CGRect, _ around: Corners, _ inner: CGRect, _ within: Corners) -> Path {
  var path = roundedPath(outer, around)
  path.addPath(roundedPath(inner, within))
  return path
}

let ringStyle = FillStyle(eoFill: true)

func polygon(_ points: [CGPoint]) -> Path {
  var path = Path()
  path.addLines(points)
  path.closeSubpath()
  return path
}

/// Cuts off what is outside of the border, only in the directions that are asked for.
struct Clip: Shape {
  let form: Form
  let border: Four

  func path(in rect: CGRect) -> Path {
    let inner: CGRect = rect.inset(border)
    if form.clipsX && form.clipsY && form.clipsCorners {
      return roundedPath(inner, Corners(form.radii, in: rect.size).inset(border))
    }
    let far: CGFloat = 100_000
    let x: CGFloat = form.clipsX ? inner.minX : -far
    let y: CGFloat = form.clipsY ? inner.minY : -far
    let width: CGFloat = form.clipsX ? inner.width : 2 * far
    let height: CGFloat = form.clipsY ? inner.height : 2 * far
    return Path(CGRect(x: x, y: y, width: width, height: height))
  }
}
