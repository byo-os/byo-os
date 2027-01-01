// An element with a view of its own. It is changed in place, so SwiftUI only evaluates what shows something that is different.

import CoreGraphics
import Observation

@MainActor @Observable final class Item: Identifiable {
  let id: NodeID
  private(set) var rect: CGRect = .zero
  private(set) var form = Form()
  private(set) var aria: [String: String] = [:]
  private(set) var look: Look = .nothing
  private(set) var children: [Item] = []
  /// What it is in a widget that it is in, such as `sidebar`
  private(set) var slot: String?
  /// Where a toolbar is, which can be in something of the platform
  var bar: BarPlace = .here
  /// How far up panes of the platform go, below the toolbar above them
  var reach: CGFloat = 0
  /// What someone has chosen in a widget, until its props say what is so
  var chosen: String?
  /// Someone drags it, so its value waits.
  @ObservationIgnored var isHeld = false
  /// What its widget does with a key that nobody else wants. Says whether it had a use for it.
  @ObservationIgnored var onKey: ((String) -> Bool)?
  /// What the platform has made for what is in it
  @ObservationIgnored weak var keeper: Keeper?
  /// Where a button of ours is that the engine doesn't know of, such as to go back
  @ObservationIgnored var ownButton: CGRect?
  @ObservationIgnored var stretch: Stretch = .unknown
  /// The icon that we have said there is no symbol for
  @ObservationIgnored var missingIcon: String?
  @ObservationIgnored weak var parent: Item?
  @ObservationIgnored weak var session: Session?
  @ObservationIgnored private var element: Element?

  init(id: NodeID, session: Session?) {
    self.id = id
    self.session = session
  }

  func take(_ new: Element) {
    let old = element
    element = new
    if rect != new.rect { rect = new.rect }
    if form != new.form { form = new.form }
    if aria != new.aria { aria = new.aria }
    if slot != new.slot { slot = new.slot }
    if old?.children != new.children {
      var next: [Item] = []
      for id in new.children {
        guard let child = session?.item(id) else { continue }
        child.parent = self
        next.append(child)
      }
      children = next
    }
    // If all is the same, nobody has answered, and it goes back. If only something else has changed, such as its place or the
    // focus, the answer is still to come.
    let isAnswer = old == new || old?.look.widget?.props != new.look.widget?.props
    if isAnswer && !isHeld && chosen != nil { chosen = nil }
    if look != new.look { look = new.look }
  }

  /// Where it is in its window. Nothing that has a widget in it is turned.
  var place: CGRect {
    var place = rect
    var next = parent
    while let above = next {
      place.origin.x += above.rect.minX
      place.origin.y += above.rect.minY
      next = above.parent
    }
    return place
  }

  /// That of its window, which has the same number
  var root: Item {
    var root: Item = self
    while let above = root.parent { root = above }
    return root
  }

  /// What is in front at a point of its parent, as for a pointer
  func front(at point: CGPoint) -> Item? {
    var place = CGPoint(x: point.x - rect.minX, y: point.y - rect.minY)
    let matrix = form.matrix(rect.size)
    if !matrix.isIdentity {
      guard abs(matrix.a * matrix.d - matrix.b * matrix.c) > 1e-6 else { return nil }
      place = place.applying(matrix.inverted())
    }
    let isInX = place.x >= 0 && place.x < rect.width
    let isInY = place.y >= 0 && place.y < rect.height
    if (isInX || !form.clipsX) && (isInY || !form.clipsY) {
      for child in children.reversed() {
        if let found = child.front(at: place) { return found }
      }
    }
    return isInX && isInY && !form.isInert ? self : nil
  }
}
