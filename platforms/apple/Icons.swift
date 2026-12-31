import SwiftUI

enum IconChoice: Equatable {
  case symbol(String)
  case emoji(String)

  private static let aliases =
    resources.object(forInfoDictionaryKey: "IconAliases") as? [String: String] ?? [:]

  private static func mime(_ name: String) -> String {
    let fields = name.split(separator: ";")
    switch fields.first {
    case "inode/directory":
      for field in fields.dropFirst() where field.hasPrefix("role=") {
        let role = String(field.dropFirst(5))
        switch role {
        case "home", "trash", "trash-full": return aliases["user-" + role] ?? "folder"
        case "drive": return "externaldrive"
        case "computer": return "desktopcomputer"
        case "public": return "person.2"
        default: return aliases["folder-" + role] ?? "folder"
        }
      }
      return "folder"
    case "application/pdf": return "doc.richtext"
    case "application/zip", "application/x-tar", "application/gzip": return "doc.zipper"
    default:
      switch name.split(separator: "/").first {
      case "image": return "photo"
      case "audio": return "music.note"
      case "video": return "film"
      case "text": return "doc.text"
      default: return "doc"
      }
    }
  }

  private static func available(_ name: String) -> Bool {
    #if os(macOS)
      NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil
    #else
      UIImage(systemName: name) != nil
    #endif
  }

  static func resolve(_ names: String) -> IconChoice? {
    for token in names.split(whereSeparator: { $0.isWhitespace }) {
      let parts = token.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
      let prefix = parts.count == 2 ? parts[0] : ""
      let name = String(parts.last ?? "")
      guard !name.isEmpty else { continue }
      let candidate: String?
      switch prefix {
      case "emoji": return .emoji(name)
      case "sf": candidate = name
      case "fd", "":
        let plain = name.hasSuffix("-symbolic") ? String(name.dropLast(9)) : name
        candidate = aliases[name] ?? aliases[plain] ?? (prefix.isEmpty ? name : nil)
      case "app":
        let key = name.hasPrefix("apps:") ? String(name.dropFirst(5)) : name
        candidate =
          catalog[key]?["Symbol"] ?? aliases[key]
          ?? catalog.values.first(where: { $0["StartupWMClass"] == key })?["Symbol"]
      case "mime": candidate = mime(name)
      default: continue
      }
      if let candidate, available(candidate) { return .symbol(candidate) }
    }
    return nil
  }
}
