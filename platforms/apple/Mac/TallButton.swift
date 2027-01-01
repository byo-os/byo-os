// Buttons of AppKit have a few heights. This is for those that our layout has made higher, such as the keys of a calculator.

import SwiftUI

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
