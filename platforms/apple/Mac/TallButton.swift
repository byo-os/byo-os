// Ordinary buttons have a few heights. These are for those that our layout has made higher.

import AppKit
import SwiftUI

/// A push button whose label gets smaller instead of being cut off
final class FittingButton: NSButton {
  /// What is between the label and the edges, on both sides together
  private static let around: CGFloat = 20
  /// How large the letters are if there is space for them
  var largest: CGFloat = NSFont.systemFontSize

  override func setFrameSize(_ size: NSSize) {
    super.setFrameSize(size)
    fit()
  }

  func fit() {
    var size: CGFloat = largest
    if frame.width > 0 && imagePosition != .imageOnly {
      let icon: CGFloat = image.map { $0.size.width + 4 } ?? 0
      let room: CGFloat = frame.width - FittingButton.around - icon
      let least: CGFloat = max(largest / 2, NSFont.smallSystemFontSize)
      while size > least && width(size) > room { size -= 1 }
    }
    if font?.pointSize != size { font = NSFont.systemFont(ofSize: size) }
  }

  private func width(_ size: CGFloat) -> CGFloat {
    (title as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: size)]).width
  }
}

/// The push button of AppKit that is as high as its place
struct TallButton: NSViewRepresentable {
  let widget: Widget
  let height: CGFloat
  let isPrimary: Bool
  let press: () -> Void

  @MainActor final class Coordinator: NSObject {
    var onPress: () -> Void = {}
    @objc func press(_: NSButton) { onPress() }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> FittingButton {
    let button = FittingButton(
      title: "", target: context.coordinator, action: #selector(Coordinator.press(_:)))
    button.bezelStyle = .flexiblePush
    button.imagePosition = .imageLeading
    for way in [NSLayoutConstraint.Orientation.horizontal, .vertical] {
      button.setContentHuggingPriority(.defaultLow, for: way)
      button.setContentCompressionResistancePriority(.defaultLow, for: way)
    }
    return button
  }

  func updateNSView(_ button: FittingButton, context: Context) {
    context.coordinator.onPress = press
    button.title = widget.props["label"] ?? widget.spoken
    button.image = symbol(widget.text("icon")).flatMap {
      NSImage(systemSymbolName: $0, accessibilityDescription: nil)
    }
    if button.image != nil && widget.text("label").isEmpty { button.imagePosition = .imageOnly }
    button.largest = TallLabel.size(height)
    button.fit()
    button.isEnabled = !widget.has("disabled")
    button.bezelColor = isPrimary ? .controlAccentColor : nil
    button.contentTintColor = widget.text("variant") == "danger" ? .systemRed : nil
    button.setAccessibilityLabel(widget.spoken)
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, nsView: FittingButton, context: Context
  ) -> CGSize? {
    let own: CGSize = nsView.intrinsicContentSize
    return CGSize(width: proposal.width ?? own.width, height: proposal.height ?? height)
  }
}

/// The same for one with an icon of ours in it, for which AppKit has no space
struct TallButtonStyle: ButtonStyle {
  let height: CGFloat
  let isPrimary: Bool
  let isDanger: Bool
  @Environment(\.isEnabled) private var isEnabled

  static func radius(_ height: CGFloat) -> CGFloat { hasGlass ? min(height / 4, 14) : 6 }

  func makeBody(configuration: Configuration) -> some View {
    let shape = RoundedRectangle(cornerRadius: TallButtonStyle.radius(height), style: .continuous)
    let edge: Color = isPrimary || hasGlass ? Color.clear : Color(nsColor: .separatorColor)
    let held: Color = isPrimary ? Color.black.opacity(0.15) : Color.primary.opacity(0.12)
    return configuration.label
      .foregroundStyle(text)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(back, in: shape)
      .overlay { shape.fill(configuration.isPressed ? held : Color.clear) }
      .overlay { shape.strokeBorder(edge, lineWidth: 1) }
      .opacity(isEnabled ? 1 : 0.5)
      .contentShape(shape)
  }

  private var text: Color {
    if isPrimary { return Color.white }
    return isDanger ? Color.red : Color.primary
  }

  private var back: Color {
    if isPrimary { return Color.accentColor }
    return Color(nsColor: hasGlass ? .systemFill : .controlColor)
  }
}
