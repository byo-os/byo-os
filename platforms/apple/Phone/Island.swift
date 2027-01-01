// Elements of ours in something of UIKit, such as a bar or a page

import SwiftUI
import UIKit

extension UIView {
  /// The content of the window that it is in
  var stageAround: Stage? {
    var next: UIView? = self
    while let view = next {
      if let stage = view as? Stage { return stage }
      next = view.superview
    }
    return nil
  }
}

/// It gets the fingers that are on what we draw in it, and gives them to the engine. They have to be for something in there, or
/// else what it is in can't tell that someone swipes back.
@MainActor class TouchView: UIView {
  override init(frame: CGRect) {
    super.init(frame: frame)
    isMultipleTouchEnabled = true
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    stageAround?.touchesBegan(touches, with: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    stageAround?.touchesMoved(touches, with: event)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    stageAround?.touchesEnded(touches, with: event)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    stageAround?.touchesCancelled(touches, with: event)
  }
}

@MainActor final class Island: TouchView, Keeper {
  let item: Item
  private let isFlexible: Bool
  private let host: UIHostingController<IslandView>
  private var size: CGSize

  /// A flexible one gets its width from what it is in, and tells the element. Others are as wide as that.
  init(item: Item, isFlexible: Bool) {
    self.item = item
    self.isFlexible = isFlexible
    size = item.rect.size
    host = UIHostingController(rootView: IslandView(item: item))
    super.init(frame: CGRect(origin: .zero, size: item.rect.size))
    host.sizingOptions = []
    host.safeAreaRegions = []
    host.view.backgroundColor = .clear
    host.view.frame = bounds
    host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    addSubview(host.view)
    let priority: UILayoutPriority = isFlexible ? .defaultLow : .required
    setContentHuggingPriority(priority, for: .horizontal)
    setContentCompressionResistancePriority(priority, for: .horizontal)
  }

  override var intrinsicContentSize: CGSize {
    let width: CGFloat = isFlexible ? UIView.layoutFittingExpandedSize.width : size.width
    return CGSize(width: width, height: size.height)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    tell()
  }

  func tell() {
    let wanted: CGSize = item.rect.size
    if wanted != size, wanted.width > 0, wanted.height > 0 {
      size = wanted
      invalidateIntrinsicContentSize()
    }
    guard window != nil, let stage = stageAround else { return }
    let place: CGRect = convert(bounds, to: stage)
    // What is in it isn't higher than it wants to be, and in the middle.
    let y: CGFloat = place.midY - size.height / 2
    host.view.frame = CGRect(
      x: 0, y: bounds.midY - size.height / 2, width: bounds.width, height: size.height)
    item.put(at: CGPoint(x: place.minX, y: y), width: isFlexible ? place.width : nil, height: nil)
  }
}
