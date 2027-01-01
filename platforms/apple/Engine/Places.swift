// Where the platform has put elements that are in something of its own, such as a toolbar. The engine has to know that for pointers,
// and for menus that open next to them.

import CoreGraphics

/// Something of AppKit or UIKit that has elements of ours in it
@MainActor protocol Keeper: AnyObject {
  /// Say where they are now. That is asked often, as nobody tells when something around them has moved.
  func tell()
}

/// Where an element is in its parent. Without a width or height, it is as large as it wants to be.
struct Placed {
  let x: Double
  let y: Double
  let width: Double?
  let height: Double?

  /// Less than that can't be seen, and would never come to an end.
  private static func isSame(_ a: Double?, _ b: Double?) -> Bool {
    guard let a = a, let b = b else { return a == nil && b == nil }
    return abs(a - b) < 0.01
  }

  func isSame(_ other: Placed) -> Bool {
    Placed.isSame(x, other.x) && Placed.isSame(y, other.y) && Placed.isSame(width, other.width)
      && Placed.isSame(height, other.height)
  }
}

/// Whether something in a toolbar takes the space that is left. Only our layout knows that.
enum Stretch {
  case unknown
  /// Our layout has been asked, in this frame.
  case asked(Int)
  /// It was so wide there, and is now as wide as it wants to be.
  case was(CGFloat, Int)
  case known(Bool)
}

extension Item {
  /// In the coordinates of its window
  func put(at origin: CGPoint, width: CGFloat?, height: CGFloat?) {
    // One still sees a page while it goes away, but nothing on it is there any more.
    guard parent?.isOnAwayPage != true else { return }
    let around: CGPoint = parent?.place.origin ?? .zero
    put(
      Placed(
        x: Double(origin.x - around.x), y: Double(origin.y - around.y),
        width: width.map { Double($0) }, height: height.map { Double($0) }))
  }

  func put(_ rect: CGRect) { put(at: rect.origin, width: rect.width, height: rect.height) }

  func put(_ placed: Placed?) { session?.place(id, placed) }

  /// It is there, but nobody can see it, so nobody may press it either. It keeps its size, as it is often back soon.
  func putAway(_ size: CGSize) {
    put(Placed(x: -Item.far, y: 0, width: Double(size.width), height: Double(size.height)))
  }

  private static let far: Double = 100_000

  /// Whether it is where nobody sees it, or in something that is
  var isOnAwayPage: Bool { place.minX < CGFloat(-Item.far / 2) }

  /// Our layout says again where it is, and what is in it.
  func giveBack() {
    put(nil)
    stretch = .unknown
    for child in children { child.giveBack() }
  }

  /// Once for each frame, until it is known whether it takes all the space that there is
  func learnStretch() -> Bool? {
    guard let around = parent, let session = session, around.rect.width > 0 else { return nil }
    let now: Int = session.frames
    let natural = Placed(x: 0, y: 0, width: nil, height: nil)
    switch stretch {
    case .unknown:
      put(nil)
      // Buttons are never stretched. Without them, there is space in the row for what is.
      for other in around.children where other.look.widget != nil {
        if !session.isPlaced(other.id) { other.put(natural) }
      }
      stretch = .asked(now)
      session.updateSoon()
      return nil
    case .asked(let then):
      guard now > then else { return nil }
      stretch = .was(rect.width, now)
      put(natural)
      session.updateSoon()
      return nil
    case .was(let width, let then):
      guard now > then else { return nil }
      let isStretched: Bool = width > rect.width + 1
      stretch = .known(isStretched)
      return isStretched
    case .known(let isStretched): return isStretched
    }
  }
}
