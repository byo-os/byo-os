import SwiftUI

// Never poll the general pasteboard. Only content explicitly copied by a
// controller is eligible for history. The keeper owns retention policy.
@MainActor enum NativeClipboard {
  #if os(macOS)
    static let board: NSPasteboard =
      environment["BYO_CLIP_TEST"] == "1" || environment["BYO_PIXEL_TEST"] == "1"
        || environment["BYO_SHOT_TEST"] == "1" || environment["BYO_CHARACTER_TEST"] == "1"
      ? .withUniqueName() : .general
  #else
    static let board: UIPasteboard =
      environment["BYO_CLIP_TEST"] == "1" || environment["BYO_PIXEL_TEST"] == "1"
        || environment["BYO_SHOT_TEST"] == "1" || environment["BYO_CHARACTER_TEST"] == "1"
      ? .withUniqueName() : .general
  #endif

  static let clients = NSHashTable<Channel>.weakObjects()
  private static var local: (version: Int, type: String)?
  static var currentType: String {
    if let local, local.version == version { return local.type }
    return "text/plain"
  }
  static func announce(_ type: String, except owner: Channel? = nil) {
    local = (version, type)
    let frame = Data("\u{1b}_B+clipboard host:clipboard types=\"\(type)\"\n\u{1b}\\".utf8)
    for client in clients.allObjects where client !== owner { client.write(frame) }
  }
  static var containsPNG: Bool {
    #if os(macOS)
      board.availableType(from: [.png, .tiff]) != nil
    #else
      board.hasImages
    #endif
  }
  static var png: Data? {
    #if os(macOS)
      if let data = board.data(forType: .png) { return data }
      guard let tiff = board.data(forType: .tiff) else { return nil }
      return NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:])
    #else
      return board.data(forPasteboardType: "public.png") ?? board.image?.pngData()
    #endif
  }
  static func writePNG(_ data: Data, except owner: Channel? = nil) {
    guard data.starts(with: [137, 80, 78, 71, 13, 10, 26, 10]) else { return }
    #if os(macOS)
      board.clearContents()
      guard board.setData(data, forType: .png) else { return }
    #else
      board.setData(data, forPasteboardType: "public.png")
    #endif
    announce("image/png", except: owner)
  }
  static var version: Int { board.changeCount }
  static var text: String? {
    #if os(macOS)
      board.string(forType: .string)
    #else
      board.string
    #endif
  }
  static var richText: Data? {
    #if os(macOS)
      board.data(forType: .rtf)
    #else
      board.data(forPasteboardType: "public.rtf")
    #endif
  }
  static func write(_ text: String, secret: Bool = false, rtf: Data? = nil) {
    #if os(macOS)
      board.clearContents()
      let item = NSPasteboardItem()
      item.setString(text, forType: .string)
      if let rtf { item.setData(rtf, forType: .rtf) }
      if secret {
        item.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
      }
      guard board.writeObjects([item]) else { return }
    #else
      var item: [String: Any] = ["public.utf8-plain-text": text]
      if let rtf { item["public.rtf"] = rtf }
      board.setItems([item], options: [.localOnly: secret])
    #endif
    announce(rtf == nil ? "text/plain" : "text/plain,text/rtf")
  }
}

extension Provider {
  static func startHistory() {
    if running["clipboard"] == nil { running["clipboard"] = Provider("clipboard") }
  }
  func offer(
    _ text: String, app: String, types: String, files: Bool = false, png: Bool = false,
    rtf: Data? = nil
  ) {
    guard historyReady, historyValues["set-history"] == "true",
      historyValues["set-paused"] == "false", !text.isEmpty, text.utf8.count <= 16_000_000,
      !app.isEmpty
    else { return }
    if png && historyValues["set-pictures"] != "true" { return }
    var format = png ? "image/png" : files ? "text/uri-list" : "text/plain"
    var forms = [format: text]
    if format == "text/plain", let rtf, !rtf.isEmpty,
      text.utf8.count + 4 * ((rtf.count + 2) / 3) <= 16_000_000
    {
      format = "text/rtf"
      forms[format] = rtf.base64EncodedString()
    }
    copyNumber += 1
    let identifier = catalog[app]?["StartupWMClass"] ?? app
    let offer: Object = [
      "app": app, "identifier": identifier, "title": applicationTitle(app),
      "types": types, "token": copyNumber, "format": format,
    ]
    route(.max, Data(json(offer).utf8), offered: forms)
  }

  func handleClipboard(_ transfer: Object, offered: [String: String]?) {
    if let key = transfer["offer"] as? String, let offered {
      // Keep each representation only until the daemon asks for it.
      let size = offered.values.reduce(0) { $0 + $1.utf8.count }
      while offers.count >= 16 || offerBytes + size > 16_000_000 {
        guard let oldest = offers.min(by: { $0.value.token < $1.value.token }) else { break }
        expire(oldest.key)
      }
      offers[key] = (copyNumber, offered)
      offerBytes += size
      DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in
        self?.expire(key)
      }
    } else if let key = transfer["ask"] as? String, let seq = transfer["sequence"] {
      let format = transfer["format"] as? String ?? "text/plain"
      var response: Object = ["answer": seq, "format": format]
      if let text = offers[key]?.forms.removeValue(forKey: format) {
        offerBytes -= text.utf8.count
        response["text"] = text
        if offers[key]?.forms.isEmpty == true { offers[key] = nil }
      }
      route(.max, Data(json(response).utf8))
    } else if transfer["restoring"] as? Bool == true {
      restoreVersion = NativeClipboard.version
    } else if let encoded = transfer["restorePNG"] as? String {
      defer { restoreVersion = nil }
      if restoreVersion == NativeClipboard.version, let data = Data(base64Encoded: encoded) {
        NativeClipboard.writePNG(data)
      }
    } else if let paths = transfer["restoreFiles"] as? String {
      defer { restoreVersion = nil }
      guard restoreVersion == NativeClipboard.version else { return }
      let lines = paths.split(whereSeparator: \.isNewline)
      let files = lines.compactMap { line -> FileReference? in
        guard let url = URL(string: String(line)), url.isFileURL,
          url.host == nil || url.host == "" || url.host == "localhost"
        else { return nil }
        return try? FileReference(url)
      }
      // A historical cut never grants permission to move or delete files.
      if files.count == lines.count {
        FileClipboard.shared.put(files, cut: false, record: false)
      }
    } else if let text = transfer["restoreText"] as? String {
      defer { restoreVersion = nil }
      if restoreVersion == NativeClipboard.version {
        let rtf = (transfer["rtf"] as? String).flatMap {
          $0.isEmpty ? nil : Data(base64Encoded: $0)
        }
        NativeClipboard.write(text, rtf: rtf)
      }
    }
  }

  private func expire(_ key: String) {
    guard let entry = offers.removeValue(forKey: key) else { return }
    for value in entry.forms.values { offerBytes -= value.utf8.count }
  }
}

extension TextSession {
  // Capture the explicit selection before a cut mutates TextKit. Never
  // obtain the contents by reading an unrelated system pasteboard item.
  func withCopy(_ perform: () -> Void) {
    let range = selection
    guard let host, !node.has("secret"), !node.has("password"), node["purpose"] != "password",
      let storage, range.location != NSNotFound, range.length > 0,
      NSMaxRange(range) <= storage.length
    else {
      perform()
      return
    }
    let text = (storage.string as NSString).substring(with: range)
    let selection = node.has("rich") ? storage.attributedSubstring(from: range) : nil
    let version = NativeClipboard.version
    perform()
    if NativeClipboard.version != version {
      let rtf = selection.flatMap {
        try? $0.data(
          from: NSRange(location: 0, length: $0.length),
          documentAttributes: [.documentType: NSAttributedString.DocumentType.rtf])
      }
      NativeClipboard.announce(rtf == nil ? "text/plain" : "text/plain,text/rtf")
      Provider.running["clipboard"]?.offer(text, app: host.name, types: "text/plain", rtf: rtf)
    }
  }
}
