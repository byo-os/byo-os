import SwiftUI
import UniformTypeIdentifiers

/// BYO descriptors supply the handlers and defaults. Uniform Type Identifiers
/// supply the mapping for file extensions and native aliases.
enum Handlers {
  static let registered =
    resources.object(forInfoDictionaryKey: "DocumentMIMETypes") as? [String: [String]] ?? [:]
  static let portable =
    resources.object(forInfoDictionaryKey: "PortableMIMETypes") as? [String: String] ?? [:]
  static let extensions =
    resources.object(forInfoDictionaryKey: "DocumentExtensions") as? [String: [String]] ?? [:]
  static let identifiers: [String: [String]] = {
    var map: [String: [String]] = [:]
    for id in extensions.keys.sorted() {
      for ext in extensions[id] ?? [] where !ext.isEmpty {
        map[ext.lowercased(), default: []].append(id)
      }
    }
    return map
  }()
  static let contentTypes: [UTType] = {
    var types = Set(registered.keys.compactMap { UTType($0) })
    // Devices may assign a different or dynamic identifier to a supported
    // suffix. Include that exact identifier in the native picker as well.
    for ext in Set(identifiers.keys).union(portable.keys) where !ext.contains(".") {
      if let type = UTType(filenameExtension: ext), type != .data {
        types.insert(type)
      }
    }
    return types.sorted { $0.identifier < $1.identifier }
  }()
  static let defaults =
    resources.object(forInfoDictionaryKey: "DefaultHandlers") as? [String: String] ?? [:]
  static let supported = catalog.mapValues { descriptor in
    Set((descriptor["MimeType"] ?? "").split(separator: ";").map(String.init))
  }
  static func choices(_ url: URL) -> [String] {
    guard url.isFileURL, !url.hasDirectoryPath, !url.pathExtension.isEmpty else { return [] }
    let ext = url.pathExtension.lowercased()
    let type = UTType(filenameExtension: ext)
    var types: [String] = []
    let name = url.lastPathComponent.lowercased()
    // Longest compound suffix wins, as in the shared portable database.
    for dot in name.indices where name[dot] == "." {
      if let mime = portable[String(name[name.index(after: dot)...])] {
        types.append(mime)
        break
      }
    }
    types += type.flatMap { registered[$0.identifier] } ?? []
    // A simulator or device can report a dynamic type for a declared
    // desktop format. Keep the descriptor's exact extension mapping.
    for id in identifiers[ext] ?? [] { types += registered[id] ?? [] }
    types += type?.tags[.mimeType] ?? []
    if type?.conforms(to: .plainText) == true { types.append("text/plain") }
    var matches: [String] = []
    for mime in types {
      let names = supported.keys.filter { supported[$0]?.contains(mime) == true }.sorted()
      if let first = defaults[mime], names.contains(first), !matches.contains(first) {
        matches.append(first)
      }
      matches += names.filter { !matches.contains($0) }
    }
    return matches
  }
}

extension Library {
  /// Whatever the system has for this app: a file, one of its own addresses,
  /// or, on iOS, another of our apps that wants it to open
  func receive(_ url: URL) {
    guard let application else { return }
    if let arguments = Installed.arguments(url) {
      if current.name.isEmpty || !arguments.isEmpty { open(application, arguments: arguments) }
    } else if url.isFileURL {
      receiveDocument(url)
    } else if Installed.owns(url) {
      open(application, link: url)
    }
  }

  // Only system-delivered file URLs reach this entry. Hold the security scope
  // with the controller while its tabs can still save to the original file.
  @discardableResult func receiveDocument(_ url: URL) -> Bool {
    guard url.isFileURL, url.host == nil || url.host == "" || url.host == "localhost",
      !url.path.contains("\n"), !url.path.contains("\r")
    else { return false }
    var acquired = url.startAccessingSecurityScopedResource()
    defer { if acquired { url.stopAccessingSecurityScopedResource() } }
    guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
      let name = application ?? Handlers.choices(url).first, openDocument(url, with: name)
    else {
      current.documentError =
        CocoaError(.fileReadUnknown, userInfo: [NSURLErrorKey: url]).localizedDescription
      return false
    }
    current.documentError = nil
    if acquired && current.files.scoped.insert(url).inserted { acquired = false }
    return true
  }

  func openDocument(_ url: URL, with name: String) -> Bool {
    guard Handlers.choices(url).contains(name), !url.path.contains("\n"),
      FileManager.default.isReadableFile(atPath: url.path)
    else { return false }
    if let application, name != application {
      // iOS has no way to hand a file to a certain app. Show it here instead.
      #if os(macOS)
        guard Installed.has(name) else { return NSWorkspace.shared.open(url) }
        open(name, document: url)
        return true
      #else
        return false
      #endif
    }
    open(name, document: url)
    return current.name == name && current.issue.isEmpty
  }
}

extension Host {
  /// A controller can ask to open a file selected in native UI. Only honor
  /// the exact path granted by the user, and recheck the directory boundary.
  func offer(_ url: URL, within: String) {
    guard Directory.allowed(url, within: within) else { return }
    files.pendingOpen = (url, within)
  }

  func handleOpen(_ path: String) -> Object {
    guard let (url, root) = files.pendingOpen, path == url.path,
      Directory.allowed(url, within: root)
    else { return ["error": "no-app"] }
    files.pendingOpen = nil
    if let app = Handlers.choices(url).first, openFile?(url, app) == true {
      return ["app": app]
    }
    preview = url
    return [:]
  }
}
