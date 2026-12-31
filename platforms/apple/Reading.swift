import SwiftUI

struct Reading: Equatable {
  var scale: CGFloat = 1
  var reduceMotion = false
  var highContrast = false

  #if os(iOS)
    // Select the nearest native category relative to the user's setting.
    // Do not move an accessibility category down to ordinary sizes.
    func size(relativeTo system: DynamicTypeSize) -> DynamicTypeSize {
      guard scale != 1 else { return system }
      func points(_ size: DynamicTypeSize) -> CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        return UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits).pointSize
      }
      let target = points(system) * scale
      return DynamicTypeSize.allCases.filter {
        !system.isAccessibilitySize || $0.isAccessibilitySize
      }
      .min { abs(points($0) - target) < abs(points($1) - target) } ?? system
    }
  #endif

  func font(_ style: Font.TextStyle) -> Font {
    #if os(macOS)
      if scale != 1 {
        let native: NSFont.TextStyle
        switch style {
        case .headline: native = .headline
        case .subheadline: native = .subheadline
        case .caption: native = .caption1
        case .title: native = .title1
        case .title2: native = .title2
        default: native = .body
        }
        let original = NSFont.preferredFont(forTextStyle: native)
        return Font(
          NSFont(descriptor: original.fontDescriptor, size: original.pointSize * scale) ?? original)
      }
    #endif
    return .system(style)
  }
}

extension EnvironmentValues {
  @Entry var reading = Reading()
}
