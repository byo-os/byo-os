// Pictures and fonts that the engine has given us

import CoreGraphics
import CoreText
import Foundation
import SwiftUI

@MainActor final class Assets {
  static let shared = Assets()

  private struct Sized: Hashable {
    let font: UInt64
    let size: Double
  }

  var pictures: [UInt64: CGImage] = [:]
  private var fonts: [UInt64: CTFontDescriptor] = [:]
  private var sized: [Sized: CTFont] = [:]

  func add(_ id: UInt64, _ data: Data, _ place: FontPlace) {
    guard let plain = Assets.descriptor(data, place.index) else {
      log("the font “\(place.family)” can't be read")
      return
    }
    // Core Text would choose an optical size of its own, also instead of that in the axes. San Francisco has one.
    var attributes: [String: Any] = [kCTFontOpticalSizeAttribute as String: "none"]
    if let optical = place.axes.first(where: { $0.tag == "opsz" }) {
      attributes[kCTFontOpticalSizeAttribute as String] = NSNumber(value: optical.value)
    }
    if !place.axes.isEmpty {
      var axes: [NSNumber: NSNumber] = [:]
      for axis in place.axes { axes[Assets.number(axis.tag)] = NSNumber(value: axis.value) }
      attributes[kCTFontVariationAttribute as String] = axes
    }
    fonts[id] = CTFontDescriptorCreateCopyWithAttributes(plain, attributes as CFDictionary)
  }

  private static func descriptor(_ data: Data, _ index: Int) -> CTFontDescriptor? {
    // From a variable font, the list below would have all its named styles.
    guard data.prefix(4) == Data("ttcf".utf8) else {
      return CTFontManagerCreateFontDescriptorFromData(data as CFData)
    }
    let all = CTFontManagerCreateFontDescriptorsFromData(data as CFData) as? [CTFontDescriptor]
    guard let found = all, found.indices.contains(index) else { return nil }
    return found[index]
  }

  /// The four letters of an axis as one number
  private static func number(_ tag: String) -> NSNumber {
    var number: UInt32 = 0
    for byte in tag.utf8 { number = number << 8 | UInt32(byte) }
    return NSNumber(value: number)
  }

  func font(_ id: UInt64, _ size: Double) -> CTFont? {
    let key = Sized(font: id, size: size)
    if let known = sized[key] { return known }
    guard let descriptor = fonts[id] else { return nil }
    let new: CTFont = CTFontCreateWithFontDescriptor(descriptor, CGFloat(size), nil)
    // Zooming goes through many sizes.
    if sized.count > 200 { sized.removeAll() }
    sized[key] = new
    return new
  }
}

extension Four {
  var color: Color { Color(.sRGB, red: a, green: b, blue: c, opacity: d) }
  var cgColor: CGColor {
    CGColor(srgbRed: CGFloat(a), green: CGFloat(b), blue: CGFloat(c), alpha: CGFloat(d))
  }
}
