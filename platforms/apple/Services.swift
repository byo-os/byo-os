import AVKit
import SwiftUI
import UniformTypeIdentifiers
import WebKit

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

struct Pictures {
  var buffers: [String: CGImage] = [:]
  private var parts = Data()
  private var params: [String: String] = [:]
  private var images: [String: CGImage] = [:]
  mutating func receive(_ frame: String) -> Bool {
    let pieces = frame.split(separator: ";", maxSplits: 1)
    guard let head = pieces.first else { return false }
    for field in head.split(separator: ",") {
      let pair = field.split(separator: "=", maxSplits: 1)
      if pair.count == 2 { params[String(pair[0])] = String(pair[1]) }
    }
    if pieces.count == 2, let bytes = Data(base64Encoded: String(pieces[1])) { parts.append(bytes) }
    if params["m"] == "1", parts.count < 64 * 1024 * 1024 { return false }
    defer {
      params.removeAll()
      parts = Data()
    }
    guard let id = params["i"] else { return false }
    if params["a"] == "d" {
      images[id] = nil
      return true
    }
    if params["f"] == "100", let source = CGImageSourceCreateWithData(parts as CFData, nil) {
      images[id] = CGImageSourceCreateImageAtIndex(source, 0, nil)
      return true
    }
    guard let w = Int(params["s"] ?? ""), let h = Int(params["v"] ?? ""),
      (1...16384).contains(w), (1...16384).contains(h), parts.count == w * h * 4,
      let provider = CGDataProvider(data: parts as CFData)
    else { return false }
    images[id] = CGImage(
      width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
      space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
      provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    return true
  }
  func get(_ n: Node) -> CGImage? {
    for key in [
      "image", "background-image", "background", "src", "fill", "icon", "picture", "content",
    ] {
      let raw = n[key]
      if raw.hasPrefix("$buf(") {
        let image = buffers[String(raw.dropFirst(5).prefix(while: { $0 != ")" && $0 != " " }))]
        let rect = n["background-image-source"].split(separator: " ").compactMap { Double($0) }
        if rect.count == 4 && rect.allSatisfy({ $0.isFinite }) {
          return image?.cropping(
            to: CGRect(x: rect[0], y: rect[1], width: rect[2], height: rect[3]))
        }
        return image
      }
      if raw.hasPrefix("$img(") {
        return images[String(raw.dropFirst(5).prefix(while: { $0.isNumber }))]
      }
    }
    return nil
  }
}

final class Grants: NSObject {
  var drops: [String: IncomingDrop] = [:]
  var pendingOpen: (URL, String)?
  var allowed = Set<URL>()
  var scoped = Set<URL>()
  var finish: (([URL]) -> Void)?
  deinit { for url in scoped { url.stopAccessingSecurityScopedResource() } }
}
#if os(iOS)
  extension Grants: UIDocumentPickerDelegate {
    func documentPicker(
      _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
    ) {
      for url in urls where !scoped.contains(url) && url.startAccessingSecurityScopedResource() {
        scoped.insert(url)
      }
      let callback = finish
      finish = nil
      callback?(urls)
    }
    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
      let callback = finish
      finish = nil
      callback?([])
    }
  }
#endif

extension Host {
  func choose(_ p: Object, _ completion: @escaping ([URL]) -> Void) {
    chooseDocument(p) { urls, _ in completion(urls) }
  }
  func chooseDocument(_ p: Object, _ completion: @escaping ([URL], String?) -> Void) {
    let formats = DocumentFormats(p)
    let mode = p["mode"] as? String
    let filename = (p["name"] as? String ?? "Untitled") as NSString
    let multiple = p["multiple"] != nil
    let folder = mode == "folder" || mode == "directory"
    #if os(macOS)
      let panel: NSSavePanel
      if mode == "save" {
        panel = NSSavePanel()
        panel.nameFieldStringValue = filename.lastPathComponent
      } else {
        let open = NSOpenPanel()
        open.canChooseDirectories = folder
        open.canChooseFiles = !folder
        open.allowsMultipleSelection = multiple
        panel = open
      }
      panel.title = p["title"] as? String ?? ""
      panel.prompt = p["accept"] as? String
      if let folder = p["folder"] as? String { panel.directoryURL = URL(fileURLWithPath: folder) }
      let accessory = folder ? nil : PanelFormats(formats, panel: panel)
      let finish: (NSApplication.ModalResponse) -> Void = { answer in
        completion(
          answer == .OK ? ((panel as? NSOpenPanel)?.urls ?? [panel.url].compactMap { $0 }) : [],
          accessory?.selected?.label)
      }
      if let window = desktopWindow, window.isVisible {
        panel.beginSheetModal(for: window, completionHandler: finish)
      } else {
        panel.begin(completionHandler: finish)
      }
    #else
      guard files.finish == nil else {
        completion([], nil)
        return
      }
      let request = MobileDocumentRequest(
        host: self, props: p, formats: formats,
        name: filename.lastPathComponent, completion: completion)
      request.begin()
    #endif
  }
  func finishDialog(_ id: String, ticket: Int, urls: [URL], filter: String?) {
    guard pendingDialogs[id] == ticket else { return }
    pendingDialogs[id] = nil
    files.allowed.formUnion(urls)
    var fields = urls.isEmpty ? [:] : ["paths": urls.map(\.path).joined(separator: "\n")]
    if !urls.isEmpty, let filter { fields["filter"] = filter }
    send(["code": 40, "handle": ticket, "value": json(fields)])
  }
  func service(_ task: Object) {
    guard let ticket = task["ticket"] as? Int, let kind = task["kind"] as? String else { return }
    let p = task["props"] as? Object ?? [:]
    let target = task["target"] as? String ?? ""
    let reply: (Object) -> Void = { [weak self] values in
      self?.send(["code": 40, "handle": ticket, "value": json(values)])
    }
    if kind == "measure" {
      geometry(target, index: (p["index"] as? String).flatMap(Int.init), reply: reply)
      return
    }
    if kind == "text-hit" {
      guard let x = Double(p["client-x"] as? String ?? ""), x.isFinite,
        let y = Double(p["client-y"] as? String ?? ""), y.isFinite,
        let (id, index) = textAt(CGPoint(x: x, y: y), in: target)
      else {
        reply(["error": "no text"])
        return
      }
      reply(["target": id, "index": String(index)])
      return
    }
    if kind == "save", let node = nodes[target], node.kind == "annotation-view" {
      Task { @MainActor in
        do { reply(try await savePage(node, p)) } catch {
          reply(["error": error.localizedDescription])
        }
      }
      return
    }
    if target == "icons:all" {
      reply(Symbols.response(kind, p))
      return
    }
    if kind == "launch", target.hasPrefix("apps:"), let launch {
      let key = String(target.dropFirst(5))
      guard apps[key] != nil, key == name || Installed.has(key) else {
        reply(["error": "Unknown application"])
        return
      }
      reply(["app": key])
      launch(key)
      return
    }
    if kind == "file-dialog", let id = task["id"] as? String {
      pendingDialogs[id] = ticket
      // During startup a controller can move its dialog to a new
      // parent on receipt of the initial screen configuration.
      Task { @MainActor [weak self] in
        try? await Task.sleep(for: .milliseconds(250))
        guard let self, self.pendingDialogs[id] == ticket else { return }
        self.chooseDocument(p) { [weak self] urls, filter in
          self?.finishDialog(id, ticket: ticket, urls: urls, filter: filter)
        }
      }
      return
    }
    if kind == "selection", nodes[target]?.kind == "tty" {
      reply(terminalRequest(target, "selection"))
      return
    }
    if kind == "write", nodes[target]?.kind == "tty" {
      reply([:])
      return
    }
    if kind == "paste", target.hasPrefix("host:drop-") {
      reply(dropReply(target, types: p["type"] as? String))
      return
    }
    if kind == "paste", target == "host:clipboard" {
      let formats = (p["type"] as? String ?? "").split(separator: ",")
      if formats.contains("text/uri-list"), NativeClipboard.currentType == "text/uri-list",
        let input = try? FileClipboard.shared.contents(), input.local
      {
        let uris = input.files.map { $0.url.absoluteString }.joined(separator: "\r\n") + "\r\n"
        reply(["type": "text/uri-list", "text": uris])
      } else if formats.first == "text/rtf", let data = NativeClipboard.richText,
        data.count <= 32 * 1024 * 1024
      {
        reply(["type": "text/rtf", "data": data.base64EncodedString()])
      } else if formats.contains("image/png") || formats.contains("image/*") {
        if let data = NativeClipboard.png, data.count <= 32 * 1024 * 1024 {
          reply(["type": "image/png", "data": data.base64EncodedString()])
        } else {
          reply(["error": "no-such-type"])
        }
      } else {
        reply(["type": "text/plain;charset=utf-8", "text": pasteText() ?? ""])
      }
      return
    }
    if kind == "open", target == "apps:opener", let paths = p["paths"] as? String {
      reply(handleOpen(paths))
      return
    }
    if target == "apps:opener", let raw = p["url"] as? String, let url = URL(string: raw),
      let scheme = url.scheme?.lowercased(),
      ["https", "http", "mailto"].contains(scheme) || Installed.schemes.contains(scheme)
    {
      #if os(macOS)
        reply(NSWorkspace.shared.open(url) ? [:] : ["error": "Cannot open URL"])
      #else
        UIApplication.shared.open(url) { ok in reply(ok ? [:] : ["error": "Cannot open URL"]) }
      #endif
      return
    }
    if target == "host:files", let path = p["path"] as? String,
      let url = files.allowed.first(where: { $0.path == path })
    {
      do {
        switch kind {
        case "read":
          let data = try Data(contentsOf: url)
          let binary = p["encoding"] as? String == "base64"
          reply([
            binary ? "base64" : "text": binary
              ? data.base64EncodedString() : String(decoding: data, as: UTF8.self),
            "size": String(data.count), "name": url.lastPathComponent,
          ])
          return
        case "write":
          let data =
            (p["base64"] as? String).flatMap { Data(base64Encoded: $0) }
            ?? (p["text"] as? String)?.data(using: .utf8)
          guard let data else {
            reply(["error": "Invalid data"])
            return
          }
          try data.write(to: url, options: .atomic)
          reply([:])
          return
        case "release":
          files.allowed.remove(url)
          reply([:])
          return
        default: break
        }
      } catch {
        reply(["error": error.localizedDescription])
        return
      }
    }
    reply(["error": "Unsupported service"])
  }
  func share(_ n: Node) {
    var items: [Any] = n["paths"].split(separator: "\n").map { URL(fileURLWithPath: String($0)) }
    if n.has("text") { items.append(n["text"]) }
    if n.has("url"), let url = URL(string: n["url"]) { items.append(url) }
    guard !items.isEmpty else {
      control(n, 15)
      return
    }
    #if os(macOS)
      if let view = desktopWindow?.contentView {
        NSSharingServicePicker(items: items).show(relativeTo: .zero, of: view, preferredEdge: .minY)
      }
      control(n, 15)
    #else
      let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
      guard let presenter = presenter() else {
        control(n, 15)
        return
      }
      sheet.popoverPresentationController?.sourceView = presenter.view
      sheet.completionWithItemsHandler = { [weak self] _, _, _, _ in self?.control(n, 15) }
      presenter.present(sheet, animated: true)
    #endif
  }
}

@MainActor enum Symbols {
  static let available = (resources.object(forInfoDictionaryKey: "Symbols") as? [String] ?? [])
    .filter {
      Node(["kind": "icon", "id": "symbol", "props": ["name": "sf:" + $0]]).symbol != nil
    }
  static func response(_ kind: String, _ p: Object) -> Object {
    if kind == "icons" {
      let names = (p["set"] as? String) == "sf" ? available : []
      return [
        "themes": "Apple", "count": String(names.count),
        "text": names.map { $0 + "\t\t0" }.joined(separator: "\n"),
      ]
    }
    let name = p["name"] as? String ?? ""
    let symbol = Node(["kind": "icon", "id": "symbol", "props": ["name": name]]).symbol
    if kind == "icon" {
      return ["name": name, "theme": "Apple", "found": symbol == nil ? "false" : "true"]
    }
    guard kind == "picture", let symbol else { return ["error": "Unknown symbol"] }
    let size = min(2048, max(1, Int(p["size"] as? String ?? "") ?? 32))
    let color: Color = p["accent"] != nil ? .accentColor : .primary
    let renderer = ImageRenderer(
      content: Image(systemName: symbol).resizable().scaledToFit().foregroundStyle(color).frame(
        width: CGFloat(size), height: CGFloat(size)))
    #if os(macOS)
      let data = renderer.cgImage.flatMap {
        NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:])
      }
    #else
      let data = renderer.uiImage?.pngData()
    #endif
    guard let data else { return ["error": "Unable to render symbol"] }
    return [
      "type": "image/png", "data": data.base64EncodedString(), "width": String(size),
      "height": String(size),
    ]
  }
}
