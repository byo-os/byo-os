// Elements of ours in something of AppKit, such as a toolbar

import AppKit
import SwiftUI

extension NSView {
  /// The content of the window that it is in
  var stageAround: Stage? { window?.contentView as? Stage }
}

@MainActor final class Island: NSView, Keeper {
  let item: Item
  private let isFlexible: Bool
  /// Only for one in a toolbar, as others are in the content themselves
  private weak var given: Stage?
  private var around: Stage? { given ?? stageAround }
  private let width: NSLayoutConstraint
  private let height: NSLayoutConstraint
  /// The least that something flexible in a toolbar needs, as in services/controls/TOOLBARS.md
  private static let least: CGFloat = 48

  /// A flexible one gets its width from what it is in, and tells the element. Others are as wide as that.
  init(item: Item, isFlexible: Bool, stage: Stage? = nil) {
    self.item = item
    self.isFlexible = isFlexible
    given = stage
    let host = NSHostingView(rootView: IslandView(item: item))
    let size = NSSize(width: max(item.rect.width, 1), height: max(item.rect.height, 1))
    width = host.widthAnchor.constraint(equalToConstant: size.width)
    height = host.heightAnchor.constraint(equalToConstant: size.height)
    super.init(frame: NSRect(origin: .zero, size: size))
    translatesAutoresizingMaskIntoConstraints = false
    host.translatesAutoresizingMaskIntoConstraints = false
    host.sizingOptions = []
    host.safeAreaRegions = []
    addSubview(host)
    var all: [NSLayoutConstraint] = [
      host.leadingAnchor.constraint(equalTo: leadingAnchor),
      host.trailingAnchor.constraint(equalTo: trailingAnchor),
      host.topAnchor.constraint(equalTo: topAnchor),
      host.bottomAnchor.constraint(equalTo: bottomAnchor),
      height,
    ]
    if isFlexible {
      all.append(widthAnchor.constraint(greaterThanOrEqualToConstant: Island.least))
      // As wide as there is space. It is weaker than what asks how narrow it can be.
      let wide: NSLayoutConstraint = widthAnchor.constraint(equalToConstant: 10_000)
      wide.priority = NSLayoutConstraint.Priority(
        NSLayoutConstraint.Priority.fittingSizeCompression.rawValue - 1)
      all.append(wide)
      setContentHuggingPriority(NSLayoutConstraint.Priority(1), for: .horizontal)
    } else {
      all.append(width)
    }
    NSLayoutConstraint.activate(all)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    tell()
  }

  func tell() {
    let size: CGSize = item.rect.size
    if size.width > 0, width.constant != size.width { width.constant = size.width }
    if size.height > 0, height.constant != size.height { height.constant = size.height }
    guard let place = around?.place(of: self), place.width > 0 else { return }
    item.put(at: place.origin, width: isFlexible ? place.width : nil, height: nil)
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let found = super.hitTest(point), let stage = around, let above = superview,
      let place = stage.place(NSRect(origin: point, size: .zero), of: above)
    else { return nil }
    return stage.receiver(at: place.origin, found)
  }
}
