// A button in a bar of UIKit, which has its glass if the system has any

import UIKit

@MainActor final class BarButton: UIButton, Keeper {
  let item: Item

  init(item: Item) {
    self.item = item
    super.init(frame: .zero)
    addAction(
      UIAction { [weak self] (_: UIAction) in self?.press() }, for: .touchUpInside)
    isPointerInteractionEnabled = true
    update()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  private var widget: Widget { item.look.widget ?? Widget(name: "button", props: [:]) }

  func update() {
    let widget: Widget = self.widget
    var look = UIButton.Configuration.plain()
    if let name = symbol(widget.text("icon")) {
      let size = UIImage.SymbolConfiguration(textStyle: .body, scale: .large)
      look.image = UIImage(systemName: name, withConfiguration: size)
    } else {
      look.title = widget.spoken
    }
    look.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8)
    look.baseForegroundColor = color
    configuration = look
    isEnabled = !widget.has("disabled")
    isSelected = widget.has("selected")
    isHighlighted = widget.has("pressed")
    accessibilityLabel = widget.spoken
    toolTip = widget.hint
    largeContentTitle = widget.spoken
    showsLargeContentViewer = true
    let hasRing: Bool = widget.hasFocus || widget.has("focused")
    layer.borderWidth = hasRing ? 3 : 0
    layer.borderColor = hasRing ? tintColor.cgColor : nil
    layer.cornerRadius = 12
  }

  private var color: UIColor? {
    switch widget.text("tone") {
    case "danger": return .systemRed
    case "quiet": return .secondaryLabel
    default: return nil
    }
  }

  func tell() {
    guard window != nil, let stage = stageAround else { return }
    item.put(convert(bounds, to: stage))
  }

  private func press() {
    tell()
    Act(item: item).press(at: stageAround.map { convert(bounds, to: $0) })
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    tell()
  }
}

/// Buttons that belong together
@MainActor final class BarGroup: UIStackView, Keeper {
  private let item: Item
  private var buttons: [BarButton] = []

  init(item: Item) {
    self.item = item
    super.init(frame: .zero)
    axis = .horizontal
    update()
  }

  @available(*, unavailable)
  required init(coder: NSCoder) { fatalError("it isn't in a file") }

  func update() {
    let wanted: [Item] = item.buttons
    let isSame: Bool =
      wanted.count == buttons.count && zip(wanted, buttons).allSatisfy { $0 === $1.item }
    if !isSame {
      for button in buttons { button.removeFromSuperview() }
      buttons = wanted.map { BarButton(item: $0) }
      for button in buttons { addArrangedSubview(button) }
    }
    for button in buttons { button.update() }
    accessibilityContainerType = .semanticGroup
    accessibilityLabel = item.look.widget?.spoken
  }

  func tell() {
    guard window != nil, let stage = stageAround else { return }
    item.put(convert(bounds, to: stage))
    for button in buttons { button.tell() }
  }
}
