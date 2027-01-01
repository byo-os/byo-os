// What people choose in the panels of AppKit and UIKit for colors and fonts, as the engine says it

import SwiftUI

#if os(macOS)
  import AppKit
  typealias PlatformColor = NSColor
  typealias PlatformFont = NSFont
  typealias FontDescription = NSFontDescriptor
#else
  import UIKit
  typealias PlatformColor = UIColor
  typealias PlatformFont = UIFont
  typealias FontDescription = UIFontDescriptor
#endif

enum PickedColor {
  /// `#rrggbb` or `#rrggbbaa`
  static func read(_ text: String) -> PlatformColor? {
    let digits = String(text.dropFirst())
    guard text.hasPrefix("#"), digits.count == 6 || digits.count == 8,
      let number = UInt64(digits, radix: 16)
    else { return nil }
    let all: UInt64 = digits.count == 6 ? number << 8 | 0xff : number
    func part(_ shift: UInt64) -> CGFloat { CGFloat((all >> shift) & 0xff) / 255 }
    let (red, green, blue, alpha) = (part(24), part(16), part(8), part(0))
    #if os(macOS)
      return NSColor(srgbRed: red, green: green, blue: blue, alpha: alpha)
    #else
      return UIColor(red: red, green: green, blue: blue, alpha: alpha)
    #endif
  }

  /// Nothing if it is a pattern
  static func text(_ color: PlatformColor) -> String? {
    guard let space = CGColorSpace(name: CGColorSpace.sRGB),
      let plain = color.cgColor.converted(to: space, intent: .defaultIntent, options: nil),
      let parts = plain.components, parts.count == 4
    else { return nil }
    let bytes: [Int] = parts.map { (part: CGFloat) -> Int in
      Int((min(max(part, 0), 1) * 255).rounded())
    }
    let shown: [Int] = bytes[3] == 255 ? Array(bytes.prefix(3)) : bytes
    return "#" + shown.map { String(format: "%02x", $0) }.joined()
  }
}

enum PickedFont {
  /// What programs call the font of the system in which all letters are as wide as each other
  static let monospace = "monospace"

  /// How heavy each weight is for Apple
  private static let weights: [(Int, PlatformFont.Weight)] = [
    (100, .ultraLight), (200, .thin), (300, .light), (400, .regular), (500, .medium),
    (600, .semibold), (700, .bold), (800, .heavy), (900, .black),
  ]

  /// The font that the props of a dialog say
  static func read(_ state: DialogState) -> PlatformFont {
    let size: CGFloat = Double(state.text("size")).map { CGFloat($0) } ?? 14
    let wanted: Int = Int(state.text("weight")) ?? 400
    let closest = weights.min { abs($0.0 - wanted) < abs($1.0 - wanted) }
    let weight: PlatformFont.Weight = closest?.1 ?? .regular
    let family: String = state.text("family")
    var font: PlatformFont
    if family.isEmpty {
      font = PlatformFont.systemFont(ofSize: size, weight: weight)
    } else if family == monospace {
      font = PlatformFont.monospacedSystemFont(ofSize: size, weight: weight)
    } else {
      let traits: [FontDescription.TraitKey: Any] = [.weight: weight.rawValue]
      let all = FontDescription(fontAttributes: [.family: family, .traits: traits])
      font = made(all, size) ?? PlatformFont.systemFont(ofSize: size, weight: weight)
    }
    guard state.has("italic") else { return font }
    let traits = font.fontDescriptor.symbolicTraits
    #if os(macOS)
      let slanted: FontDescription? = font.fontDescriptor.withSymbolicTraits(traits.union(.italic))
    #else
      let slanted = font.fontDescriptor.withSymbolicTraits(traits.union(.traitItalic))
    #endif
    if let slanted = slanted, let new = made(slanted, size) { font = new }
    return font
  }

  private static func made(_ description: FontDescription, _ size: CGFloat) -> PlatformFont? {
    #if os(macOS)
      return NSFont(descriptor: description, size: size)
    #else
      return UIFont(descriptor: description, size: size)
    #endif
  }

  /// The fonts of the system have hidden names, which mean nothing to others.
  static func family(_ name: String) -> String {
    guard name.hasPrefix(".") else { return name }
    return name.lowercased().contains("mono") ? monospace : ""
  }

  #if os(macOS)
    static func props(_ font: NSFont) -> [[String]] {
      let traits = font.fontDescriptor.object(forKey: .traits) as? [NSFontDescriptor.TraitKey: Any]
      let heavy: CGFloat = (traits?[.weight] as? NSNumber).map { CGFloat($0.doubleValue) } ?? 0
      let closest = weights.min {
        abs($0.1.rawValue - heavy) < abs($1.1.rawValue - heavy)
      }
      let size: String = String(format: "%g", Double(font.pointSize))
      var all: [[String]] = [
        ["family", family(font.familyName ?? font.fontName)], ["size", size],
        ["weight", String(closest?.0 ?? 400)],
      ]
      if font.fontDescriptor.symbolicTraits.contains(.italic) { all.append(["italic", "true"]) }
      return all
    }
  #endif
}
