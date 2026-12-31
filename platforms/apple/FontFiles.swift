import CoreText
import SwiftUI

extension Node {
  var fontItalic: Bool {
    ["italic", "oblique"].contains(self["font-style"]) || classes.contains("italic")
  }
  var fontWeight: (css: Int, swift: Font.Weight, trait: Double) {
    let names = [
      "thin", "extralight", "light", "normal", "medium", "semibold", "bold", "extrabold", "black",
    ]
    let weights: [Font.Weight] = [
      .ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
    ]
    let traits = [-0.8, -0.6, -0.4, 0, 0.23, 0.3, 0.4, 0.56, 0.62]
    let name =
      names.firstIndex { self["font-weight"] == $0 }
      ?? names.firstIndex { classes.contains("font-" + $0) } ?? 3
    let css = Int(min(1000, max(1, number("font-weight", Double(name + 1) * 100))))
    let i = min(8, max(0, (css + 50) / 100 - 1))
    return (css, weights[i], traits[i])
  }
}

/// File objects are scoped to one controller. Core Text retains the supplied
/// bytes without installing the face or making it visible to other windows.
final class FontFiles {
  private struct Face {
    let descriptor: CTFontDescriptor
    let bytes: Int
  }
  private var files: [String: Face] = [:]
  private var used = 0
  private static let limit = 64 * 1024 * 1024
  func remove(_ id: String) {
    if let old = files.removeValue(forKey: id) { used -= old.bytes }
  }
  func load(_ node: Node) {
    remove(node.id)
    let url = URL(fileURLWithPath: node["path"])
    let index = Int(node["index"].isEmpty ? "0" : node["index"])
    let limit = min(Self.limit, Self.limit * 4 - used)
    guard let index, index >= 0, node["path"].hasPrefix("/"),
      let attrs = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
      attrs.isRegularFile == true, let bytes = attrs.fileSize, bytes > 0, bytes <= limit,
      let handle = try? FileHandle(forReadingFrom: url)
    else { return }
    defer { try? handle.close() }
    guard let data = try? handle.read(upToCount: bytes + 1), data.count == bytes,
      let faces = CTFontManagerCreateFontDescriptorsFromData(data as CFData) as? [CTFontDescriptor],
      faces.indices.contains(index)
    else { return }
    files[node.id] = Face(descriptor: faces[index], bytes: bytes)
    used += bytes
  }

  func resolve(_ node: Node, size: CGFloat) -> CTFont? {
    guard !node["font-family"].isEmpty else { return nil }
    for raw in node["font-family"].split(separator: ",") {
      let name = String(raw).trimmingCharacters(in: CharacterSet(charactersIn: " \"'"))
      let base: CTFont
      if name.hasPrefix("$font("), name.hasSuffix(")") {
        guard let face = files[String(name.dropFirst(6).dropLast())] else { continue }
        base = CTFontCreateWithFontDescriptor(face.descriptor, size, nil)
      } else {
        let generic = [
          "serif": "Times New Roman", "monospace": "Menlo", "cursive": "Snell Roundhand",
        ]
        if ["system-ui", "sans-serif"].contains(name) { return nil }
        let family = generic[name] ?? name
        let traits: [CFString: Any] = [
          kCTFontWeightTrait: node.fontWeight.trait,
          kCTFontSlantTrait: node.fontItalic ? 0.2 : 0.0,
        ]
        let attributes: [CFString: Any] = [
          kCTFontFamilyNameAttribute: family, kCTFontTraitsAttribute: traits,
        ]
        let match = CTFontDescriptorCreateWithAttributes(attributes as CFDictionary)
        let candidate = CTFontCreateWithFontDescriptor(match, size, nil)
        if (CTFontCopyFamilyName(candidate) as String).caseInsensitiveCompare(family)
          == .orderedSame
        {
          base = candidate
        } else {
          let exact = CTFontCreateWithName(family as CFString, size, nil)
          guard
            (CTFontCopyPostScriptName(exact) as String).caseInsensitiveCompare(family)
              == .orderedSame
              || (CTFontCopyFullName(exact) as String).caseInsensitiveCompare(family)
                == .orderedSame
          else { continue }
          base = exact
        }
      }
      return vary(base, node)
    }
    return nil
  }

  private func vary(_ base: CTFont, _ node: Node) -> CTFont {
    guard let axes = CTFontCopyVariationAxes(base) as? [[CFString: Any]], !axes.isEmpty else {
      return base
    }
    var values: [UInt32: Double] = [:]
    if node.has("font-weight") { values[0x7767_6874] = Double(node.fontWeight.css) }
    for setting in node["font-variation-settings"].split(separator: ",") {
      let pair = setting.split(whereSeparator: { $0.isWhitespace })
      guard pair.count == 2, pair[0].utf8.count == 4, let value = Double(pair[1]), value.isFinite
      else { continue }
      let key = pair[0].utf8.reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
      values[key] = value
    }
    var variations: [NSNumber: Double] = [:]
    for axis in axes {
      guard let key = axis[kCTFontVariationAxisIdentifierKey] as? NSNumber,
        let requested = values[key.uint32Value],
        let low = axis[kCTFontVariationAxisMinimumValueKey] as? Double,
        let high = axis[kCTFontVariationAxisMaximumValueKey] as? Double
      else { continue }
      variations[key] = max(low, min(high, requested))
    }
    if variations.isEmpty { return base }
    let settings = [kCTFontVariationAttribute: variations] as CFDictionary
    return CTFontCreateCopyWithAttributes(
      base, 0, nil, CTFontDescriptorCreateWithAttributes(settings))
  }
}
