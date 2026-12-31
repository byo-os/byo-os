import SwiftUI
import UniformTypeIdentifiers

// File identities prevent a delayed cut or undo from acting on a replacement.
struct FileReference: Equatable, Sendable {
  let url: URL
  private let device: dev_t
  private let inode: ino_t
  private let birth: Int
  init(_ url: URL) throws {
    var info = stat()
    guard url.isFileURL, url.path != "/", lstat(url.path, &info) == 0 else {
      throw CocoaError(.fileReadNoSuchFile)
    }
    self.url = url
    device = info.st_dev
    inode = info.st_ino
    birth = info.st_birthtimespec.tv_nsec
  }
  func sameVolume(as other: FileReference) -> Bool { device == other.device }
  func validate() throws {
    if try FileReference(url) != self { throw CocoaError(.fileReadUnknown) }
  }
}

@MainActor final class FileClipboard {
  #if os(macOS)
    typealias Board = NSPasteboard
  #else
    typealias Board = UIPasteboard
  #endif
  static let shared = FileClipboard(NativeClipboard.board)
  let board: Board
  private var written: (version: Int, files: [FileReference], cut: Bool)?
  init(_ board: Board) { self.board = board }
  func put(_ files: [FileReference], cut: Bool, record: Bool = true) {
    guard !files.isEmpty else { return }
    let urls = files.map(\.url)
    #if os(macOS)
      board.clearContents()
      guard board.writeObjects(urls as [NSURL]) else { return }
    #else
      board.urls = urls
    #endif
    written = (board.changeCount, files, cut)
    if self === FileClipboard.shared { NativeClipboard.announce("text/uri-list") }
    if record && self === FileClipboard.shared {
      let list = urls.map(\.absoluteString).joined(separator: "\r\n") + "\r\n"
      Provider.running["clipboard"]?.offer(
        list, app: "explorer", types: "text/uri-list", files: true)
    }
  }
  func contents() throws -> (files: [FileReference], cut: Bool, local: Bool) {
    if let written, written.version == board.changeCount {
      return (written.files, written.cut, true)
    }
    written = nil
    #if os(macOS)
      let urls =
        board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        as? [URL] ?? []
    #else
      let urls = board.urls ?? []
    #endif
    return (try urls.filter(\.isFileURL).map(FileReference.init), false, false)
  }
  func document() -> ClipboardDocument? {
    #if os(macOS)
      if let data = board.data(forType: .png) {
        return ClipboardDocument(name: "Image.png", data: data)
      }
      if let data = board.data(forType: .tiff), let image = NSBitmapImageRep(data: data),
        let png = image.representation(using: .png, properties: [:])
      {
        return ClipboardDocument(name: "Image.png", data: png)
      }
      let text = board.string(forType: .string)
    #else
      if let png = board.image?.pngData() { return ClipboardDocument(name: "Image.png", data: png) }
      let text = board.string
    #endif
    return text.map { ClipboardDocument(name: "Text.txt", data: Data($0.utf8)) }
  }
  func consume(_ moved: [FileReference]) {
    guard let written, written.version == board.changeCount else { return }
    let remaining = written.files.filter { !moved.contains($0) }
    if remaining.isEmpty {
      self.written = nil
      #if os(macOS)
        board.clearContents()
      #else
        board.items = []
      #endif
    } else {
      put(remaining, cut: written.cut)
    }
  }
}

struct ClipboardDocument: Sendable {
  let name: String
  let data: Data
  func write(to folder: URL, within root: String) throws -> FileChange {
    guard Directory.allowed(folder, within: root) else { throw CocoaError(.fileWriteNoPermission) }
    let target = FileChange.available(folder.appendingPathComponent(name), in: folder)
    try data.write(to: target, options: .withoutOverwriting)
    return FileChange(source: try FileReference(target), destination: nil)
  }
}

struct FileChange: Sendable {
  let source: FileReference
  // nil means send to Trash. Only a system-returned trash URL can be
  // restored from outside the view's root.
  let destination: URL?
  var restoring = false
  func reverse(within root: String, trash: URL?) throws -> FileChange {
    try source.validate()
    let fm = FileManager.default
    guard restoring || Directory.allowed(source.url, within: root) else {
      throw CocoaError(.fileWriteNoPermission)
    }
    if let destination {
      guard Directory.allowed(destination.deletingLastPathComponent(), within: root) else {
        throw CocoaError(.fileWriteNoPermission)
      }
      try fm.moveItem(at: source.url, to: destination)
      return FileChange(
        source: try FileReference(destination), destination: restoring ? nil : source.url)
    }
    let result: URL
    if let trash {
      result = trash.appendingPathComponent(
        UUID().uuidString, isDirectory: source.url.hasDirectoryPath)
      try fm.moveItem(at: source.url, to: result)
    } else {
      var url: NSURL?
      try fm.trashItem(at: source.url, resultingItemURL: &url)
      guard let url else { throw CocoaError(.fileWriteUnknown) }
      result = url as URL
    }
    return FileChange(source: try FileReference(result), destination: source.url, restoring: true)
  }

  static func available(_ source: URL, in folder: URL, duplicate: Bool = false) -> URL {
    let ext = source.hasDirectoryPath ? "" : source.pathExtension
    let stem =
      ext.isEmpty ? source.lastPathComponent : source.deletingPathExtension().lastPathComponent
    var index = 1
    var target: URL
    repeat {
      var name = stem + (duplicate ? " copy" : "")
      if index > 1 { name += " \(index)" }
      if !ext.isEmpty { name += "." + ext }
      target = folder.appendingPathComponent(name, isDirectory: source.hasDirectoryPath)
      index += 1
    } while (try? FileReference(target)) != nil
    return target
  }

  static func transfer(
    _ file: FileReference, to folder: URL, move: Bool, duplicate: Bool, within root: String
  ) throws -> FileChange? {
    try file.validate()
    let source = file.url
    let fm = FileManager.default
    guard Directory.allowed(source, within: root), Directory.allowed(folder, within: root),
      !Directory.allowed(folder, within: source.path)
    else { throw CocoaError(.fileWriteNoPermission) }
    if move
      && source.deletingLastPathComponent().resolvingSymlinksInPath().path
        == folder.resolvingSymlinksInPath().path
    {
      return nil
    }
    let target = available(source, in: folder, duplicate: duplicate)
    // Publish a complete copy with a non-replacing move. Clean up only the
    // unique staging directory this operation created.
    if move {
      try fm.moveItem(at: source, to: target)
    } else {
      let stage = folder.appendingPathComponent(".byo-" + UUID().uuidString, isDirectory: true)
      try fm.createDirectory(at: stage, withIntermediateDirectories: false)
      defer { try? fm.removeItem(at: stage) }
      let temp = stage.appendingPathComponent(
        source.lastPathComponent, isDirectory: source.hasDirectoryPath)
      try fm.copyItem(at: source, to: temp)
      try fm.moveItem(at: temp, to: target)
    }
    return FileChange(source: try FileReference(target), destination: move ? source : nil)
  }
}

@MainActor final class FileHistory: ObservableObject {
  @Published private(set) var undo: [[FileChange]] = []
  @Published private(set) var redo: [[FileChange]] = []
  @Published private(set) var busy = false
  var clipboard = FileClipboard.shared
  var testTrash: URL?

  func record(_ batch: [FileChange]) {
    guard !batch.isEmpty else { return }
    undo.append(batch)
    if undo.count > 100 { undo.removeFirst() }
    redo.removeAll()
  }

  func perform(_ action: String, in view: FileSession, drop: FileDrop? = nil) {
    guard !busy, view.node.has("editable") else { return }
    let folder = view.folder
    let root = view.within
    let trash = testTrash
    let clipboard = clipboard
    let reversing = action == "undo" || action == "redo"
    let steps = (action == "undo" ? undo : redo).last ?? []
    let sources: [FileReference]
    let move: Bool
    do {
      if let drop {
        sources = drop.files
        move = false
      } else if reversing {
        guard !steps.isEmpty else { return }
        sources = []
        move = false
      } else if action == "paste" || action == "move-here" {
        let input = try clipboard.contents()
        sources = input.files
        move = input.local && (input.cut || action == "move-here")
      } else {
        sources = try view.selected.sorted { $0.path < $1.path }.map(FileReference.init)
        move = false
        if action == "copy" || action == "cut" {
          guard sources.allSatisfy({ Directory.allowed($0.url, within: root) }) else { return }
          clipboard.put(sources, cut: action == "cut")
          return
        }
      }
    } catch {
      view.operationError = error.localizedDescription
      return
    }
    let document = action == "paste" && sources.isEmpty ? clipboard.document() : nil
    guard reversing || !sources.isEmpty || document != nil else { return }
    busy = true
    Task { [weak view] in
      defer { for url in drop?.scopes ?? [] { url.stopAccessingSecurityScopedResource() } }
      let (changes, moved, failure) = await Task.detached(priority: .userInitiated) {
        var changes: [FileChange] = []
        var moved: [FileReference] = []
        do {
          if let document {
            changes.append(try document.write(to: folder, within: root))
          } else if reversing {
            for step in steps.reversed() {
              changes.append(try step.reverse(within: root, trash: trash))
            }
          } else {
            for file in sources {
              if action == "trash" {
                changes.append(
                  try FileChange(source: file, destination: nil).reverse(within: root, trash: trash)
                )
              } else if let change = try FileChange.transfer(
                file,
                to: action == "duplicate"
                  ? file.url.deletingLastPathComponent() : (drop?.target ?? folder),
                move: move || drop?.moves.contains(file.url) == true,
                duplicate: action == "duplicate", within: root)
              {
                changes.append(change)
                if move { moved.append(file) }
              }
            }
          }
          return (changes, moved, "")
        } catch { return (changes, moved, error.localizedDescription) }
      }.value
      busy = false
      if !moved.isEmpty { clipboard.consume(moved) }
      if reversing && !changes.isEmpty {
        let remaining = Array(steps.dropLast(changes.count))
        if action == "undo" {
          undo.removeLast()
          if !remaining.isEmpty { undo.append(remaining) }
          redo.append(changes)
        } else {
          redo.removeLast()
          if !remaining.isEmpty { redo.append(remaining) }
          undo.append(changes)
        }
      } else {
        record(changes)
      }
      guard let view, view.within == root else { return }
      view.operationError = failure
      guard view.folder == folder, !changes.isEmpty else { return }
      view.selectAfterChange(
        Set(
          changes.filter {
            !$0.restoring && Directory.same($0.source.url.deletingLastPathComponent(), folder)
          }.map { $0.source.url }))
    }
  }
}

struct FileEditActions: View {
  @ObservedObject var session: FileSession
  @ObservedObject var history: FileHistory
  var item: URL?
  func run(_ action: String) {
    if let item, !session.selected.contains(item) { session.selected = [item] }
    session.command(action)
  }
  var body: some View {
    Group {
      if item == nil {
        Button("Undo", systemImage: "arrow.uturn.backward") { run("undo") }
          .disabled(history.undo.isEmpty)
        Button("Redo", systemImage: "arrow.uturn.forward") { run("redo") }
          .disabled(history.redo.isEmpty)
        Divider()
      }
      if item != nil || !session.selected.isEmpty {
        Button("Cut", systemImage: "scissors") { run("cut") }
        Button("Copy", systemImage: "doc.on.doc") { run("copy") }
        Button("Move to Trash", systemImage: "trash", role: .destructive) { run("trash") }
      }
      if item == nil {
        Button("Paste", systemImage: "doc.on.clipboard") { run("paste") }
      }
    }.disabled(history.busy)
  }
}

struct FileCommands: ViewModifier {
  @ObservedObject var session: FileSession
  @FocusState private var focused: Bool
  func body(content: Content) -> some View {
    content.focusable().focused($focused)
      .focusedValue(
        \.directoryFocus,
        session.node.has("editable") && !session.finding && !session.editing
          && session.operationError.isEmpty ? DirectoryFocus(session: session) : nil
      )
      .onAppear { if session.node.has("autofocus") { focused = true } }
      .onKeyPress(phases: .down) { key in
        guard !session.editing, !session.finding, session.operationError.isEmpty else {
          return .ignored
        }
        if key.modifiers.isEmpty {
          switch key.key {
          case .space: session.command("peek")
          case .return: session.command("open")
          default: return .ignored
          }
          return .handled
        }
        guard session.node.has("editable") else { return .ignored }
        if key.modifiers == [.command, .shift], key.characters.lowercased() == "z" {
          session.command("redo")
          return .handled
        }
        guard key.modifiers == .command else { return .ignored }
        switch key.characters.lowercased() {
        case "x": session.command("cut")
        case "c": session.command("copy")
        case "v": session.command("paste")
        case "z": session.command("undo")
        case "a" where session.node.has("multiple"):
          session.selected = Set(session.filtered.map(\.id))
        default: return .ignored
        }
        return .handled
      }
  }
}

struct DirectoryFocus: Equatable {
  let session: FileSession
  static func == (left: Self, right: Self) -> Bool { left.session === right.session }
}
private struct DirectoryFocusKey: FocusedValueKey { typealias Value = DirectoryFocus }
extension FocusedValues {
  var directoryFocus: DirectoryFocus? {
    get { self[DirectoryFocusKey.self] }
    set { self[DirectoryFocusKey.self] = newValue }
  }
}

struct FileEditMenu: View {
  @ObservedObject var session: FileSession
  @ObservedObject var history: FileHistory
  let undoGroup: Bool
  var body: some View {
    Group {
      if undoGroup {
        Button("Undo") { session.command("undo") }.keyboardShortcut("z").disabled(
          history.undo.isEmpty)
        Button("Redo") { session.command("redo") }.keyboardShortcut(
          "z", modifiers: [.command, .shift]
        ).disabled(history.redo.isEmpty)
      } else {
        Button("Cut") { session.command("cut") }.keyboardShortcut("x").disabled(
          session.selected.isEmpty)
        Button("Copy") { session.command("copy") }.keyboardShortcut("c").disabled(
          session.selected.isEmpty)
        Button("Paste") { session.command("paste") }.keyboardShortcut("v")
        if session.node.has("multiple") {
          Button("Select All") { session.selected = Set(session.filtered.map(\.id)) }
            .keyboardShortcut("a")
        }
      }
    }.disabled(history.busy)
  }
}
