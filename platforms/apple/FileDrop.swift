import CoreTransferable
import SwiftUI
import UniformTypeIdentifiers

// Only a drag previously exported by this process can request a move. A
// transferable from Finder, Files or another application is always copied.
actor LocalDrags {
  static let shared = LocalDrags()
  private var pending: [Data: [FileReference]] = [:]
  func begin(_ urls: [URL]) throws -> Data {
    let key = Data(UUID().uuidString.utf8)
    pending[key] = try urls.map(FileReference.init)
    Task {
      try? await Task.sleep(for: .seconds(120))
      pending[key] = nil
    }
    return key
  }
  func take(_ key: Data) throws -> FileDrag {
    guard let files = pending.removeValue(forKey: key), !files.isEmpty else {
      throw CocoaError(.fileReadNoSuchFile)
    }
    return FileDrag(urls: files.map(\.url), local: files)
  }
}

struct FileDrag: Transferable {
  let urls: [URL]
  var local: [FileReference]?
  static let localType = UTType(exportedAs: "org.byo.native.file-drag")
  static var transferRepresentation: some TransferRepresentation {
    DataRepresentation(contentType: localType) { item in
      try await LocalDrags.shared.begin(item.urls)
    } importing: { data in
      try await LocalDrags.shared.take(data)
    }.visibility(.ownProcess)
    ProxyRepresentation(exporting: { $0.urls[0] }, importing: { FileDrag(urls: [$0]) })
  }
}

extension FileSession {
  func accept(_ items: [FileDrag], into target: URL, copy: Bool = false, move: Bool = false) -> Bool
  {
    guard !operations.busy, node.has("editable"), !items.isEmpty,
      Directory.allowed(target, within: within)
    else { return false }
    do {
      let destination = try FileReference(target)
      var transfers: [FileReference] = []
      var moves = Set<URL>()
      var acquired: [URL] = []
      defer { for url in acquired { url.stopAccessingSecurityScopedResource() } }
      for item in items {
        if let local = item.local {
          for reference in local {
            if !copy && (move || reference.sameVolume(as: destination)) {
              moves.insert(reference.url)
            }
            transfers.append(reference)
          }
        } else {
          for url in item.urls {
            guard url.isFileURL else { return false }
            if url.startAccessingSecurityScopedResource() { acquired.append(url) }
            transfers.append(try FileReference(url))
          }
        }
      }
      guard !transfers.isEmpty, transfers.allSatisfy({ Directory.allowed($0.url, within: within) })
      else { return false }
      operations.perform(
        "drop", in: self,
        drop: FileDrop(target: target, files: transfers, moves: moves, scopes: acquired))
      acquired = []
      return true
    } catch {
      operationError = error.localizedDescription
      return false
    }
  }
}

struct FileDrop: Sendable {
  let target: URL
  let files: [FileReference]
  let moves: Set<URL>
  let scopes: [URL]
}

struct FolderDestination: ViewModifier {
  @ObservedObject var session: FileSession
  let folder: URL?
  @State private var targeted = false
  func body(content: Content) -> some View {
    if let folder, session.node.has("editable") {
      content.contentShape(Rectangle())
        .background(targeted ? Color.accentColor.opacity(0.18) : .clear)
        .dropDestination(for: FileDrag.self) { items, _ in
          #if os(macOS)
            let flags = NSEvent.modifierFlags
            return session.accept(
              items, into: folder, copy: flags.contains(.option) || flags.contains(.control),
              move: flags.contains(.shift))
          #else
            return session.accept(items, into: folder)
          #endif
        } isTargeted: {
          targeted = $0
        }
    } else {
      content
    }
  }
}

// Prefer an in-process selection over the single URL exported to other apps.
// Plain text never grants file access, even if it looks like a path.
enum IncomingItem: Transferable {
  case selection(FileDrag)
  case text(String)
  static var transferRepresentation: some TransferRepresentation {
    ProxyRepresentation(importing: { (item: FileDrag) in IncomingItem.selection(item) })
    ProxyRepresentation(importing: { (text: String) in IncomingItem.text(text) })
  }
}

struct IncomingDrop {
  let receiver: String
  let fields: Object
  let urls: [URL]
  let text: String
  var accepted = false
}

extension Host {
  func dropFiles(_ urls: [URL], at point: CGPoint, on node: Node) -> Bool {
    receiveDrop([.selection(FileDrag(urls: urls))], at: point, on: node)
  }

  func receiveDrop(_ items: [IncomingItem], at point: CGPoint, on node: Node) -> Bool {
    guard channel != nil, nodes[node.id]?.inputEvents.contains("dragover") == true,
      !node.has("disabled"), !items.isEmpty, files.drops.count < 128
    else { return false }
    var urls: [URL] = []
    var strings: [String] = []
    for item in items {
      switch item {
      case .selection(let selection):
        do { for file in selection.local ?? [] { try file.validate() } } catch { return false }
        for url in selection.urls {
          if url.isFileURL {
            guard !url.path.contains("\n"), !url.path.contains("\r") else { return false }
            urls.append(url)
          } else if ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
            strings.append(url.absoluteString)
          } else {
            return false
          }
        }
      case .text(let value):
        strings.append(value)
      }
    }
    guard urls.isEmpty != strings.isEmpty else { return false }
    let text =
      urls.isEmpty
      ? strings.joined(separator: "\n")
      : urls.map { $0.absoluteString + "\r\n" }.joined()
    guard !text.isEmpty, text.utf8.count <= 4 * 1024 * 1024 else { return false }
    let id = "host:drop-" + UUID().uuidString
    let fields: Object = [
      "drag": id, "types": urls.isEmpty ? "text/plain;charset=utf-8,text/plain" : "text/uri-list",
      "actions": "copy", "action": "copy", "target": node.id,
      "x": String(Int(point.x)), "y": String(Int(point.y)),
    ]
    files.drops[id] = IncomingDrop(receiver: node.id, fields: fields, urls: urls, text: text)
    event(node, "dragover", fields)
    Task { @MainActor [weak self] in
      try? await Task.sleep(for: .seconds(30))
      self?.files.drops[id] = nil
    }
    return true
  }

  func answerDrop(_ id: String, accepted: Bool) {
    guard let drop = files.drops[id], !drop.accepted else { return }
    guard let node = nodes[drop.receiver], node.inputEvents.contains("dragover"),
      !node.has("disabled")
    else {
      files.drops[id] = nil
      return
    }
    guard accepted else {
      files.drops[id] = nil
      event(node, "dragleave", drop.fields)
      return
    }
    files.drops[id]?.accepted = true
    event(node, "drop", drop.fields)
  }

  func dropReply(_ id: String, types: String?) -> Object {
    guard let drop = files.drops[id], drop.accepted else {
      return ["error": "Unknown or unaccepted drag"]
    }
    let mime = drop.urls.isEmpty ? "text/plain" : "text/uri-list"
    let requested = (types ?? "").split(separator: ",").map {
      $0.prefix(while: { $0 != ";" }).trimmingCharacters(in: .whitespaces).lowercased()
    }
    guard requested.isEmpty || requested.contains(mime) else {
      return ["error": "Unsupported drag format"]
    }
    files.drops[id] = nil
    var acquired = Set<URL>()
    for url in drop.urls {
      if !files.scoped.contains(url), !acquired.contains(url),
        url.startAccessingSecurityScopedResource()
      {
        acquired.insert(url)
      }
      guard FileManager.default.isReadableFile(atPath: url.path) else {
        for scoped in acquired { scoped.stopAccessingSecurityScopedResource() }
        return ["error": CocoaError(.fileReadNoPermission).localizedDescription]
      }
    }
    files.scoped.formUnion(acquired)
    return ["type": drop.urls.isEmpty ? "text/plain;charset=utf-8" : mime, "text": drop.text]
  }
}
