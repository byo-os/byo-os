// Which files can be chosen in a dialog

import Foundation
import UniformTypeIdentifiers

/// Names of files that can be chosen, such as `*.png`
struct FileFilter {
  let name: String
  let patterns: [String]

  /// As in services/files/src/dialog.rs
  static func all(_ text: String) -> [FileFilter] {
    text.split(separator: ";").compactMap { (part: Substring) -> FileFilter? in
      guard let colon = part.firstIndex(of: ":") else { return nil }
      let name: String = part[..<colon].trimmingCharacters(in: .whitespaces)
      let patterns: [Substring] = part[part.index(after: colon)...].split {
        $0 == " " || $0 == ","
      }
      return FileFilter(name: name, patterns: patterns.map { String($0) })
    }
  }

  /// What is after the dot, for patterns that are only about that
  var endings: [String] {
    patterns.compactMap { (pattern: String) -> String? in
      guard pattern.hasPrefix("*.") else { return nil }
      let ending = String(pattern.dropFirst(2))
      let isPlain: Bool = !ending.isEmpty && !ending.contains("*") && !ending.contains("?")
      return isPlain ? ending : nil
    }
  }

  func allows(_ name: String) -> Bool {
    if patterns.isEmpty { return true }
    return patterns.contains { fnmatch($0.lowercased(), name.lowercased(), 0) == 0 }
  }

  /// With the first ending if it has none of them
  func named(_ name: String) -> String {
    guard !allows(name), let ending = endings.first else { return name }
    return name + "." + ending
  }

  /// What Apple calls these, or nothing if some are about more than the ending
  var types: [UTType] {
    guard endings.count == patterns.count else { return [] }
    let all: [UTType?] = endings.map { (ending: String) -> UTType? in
      // It only looks at the last part of `tar.gz`.
      UTType(filenameExtension: ending.components(separatedBy: ".").last ?? ending)
    }
    let known: [UTType] = all.compactMap { $0 }
    return known.count == all.count ? known : []
  }
}
