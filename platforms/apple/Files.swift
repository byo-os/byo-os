import QuickLook
import SwiftUI
import UniformTypeIdentifiers

struct Directory {
  static func url(_ path: String) -> URL {
    URL(fileURLWithPath: ((path.isEmpty ? "~" : path) as NSString).expandingTildeInPath)
      .standardizedFileURL
  }
  static func same(_ a: URL, _ b: URL) -> Bool {
    a.path == b.path || a.resolvingSymlinksInPath().path == b.resolvingSymlinksInPath().path
  }
  static func allowed(_ path: URL, within root: String) -> Bool {
    guard !root.isEmpty else { return true }
    let permitted = url(root).resolvingSymlinksInPath().pathComponents
    return path.standardizedFileURL.resolvingSymlinksInPath().pathComponents.starts(with: permitted)
  }
  static func rename(_ old: URL?, in folder: URL, to name: String) throws -> URL {
    guard !["", ".", ".."].contains(name), !name.contains("/"), !name.contains("\0") else {
      throw CocoaError(.fileWriteInvalidFileName)
    }
    let target = folder.appendingPathComponent(name, isDirectory: old?.hasDirectoryPath ?? true)
    if old?.path == target.path { return target }
    if let old {
      guard
        old.deletingLastPathComponent().standardizedFileURL.path == folder.standardizedFileURL.path
      else { throw CocoaError(.fileWriteNoPermission) }
      try FileManager.default.moveItem(at: old, to: target)
    } else {
      try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
    }
    return target
  }
}

extension Directory {
  static var documents: URL {
    FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first ?? url("~")
  }
  static func location(_ path: String, within root: String) -> URL {
    let folder = url(path)
    #if os(iOS)
      if root.isEmpty && (folder.path == url("~").path || folder.path == "/") { return documents }
    #endif
    return allowed(folder, within: root) ? folder : url(root)
  }
  static func title(_ folder: URL) -> String {
    if folder.path == "/" { return "Computer" }
    if folder.path == url("~").path { return "Home" }
    return folder.lastPathComponent
  }
  struct Item: Identifiable, Hashable {
    let id: URL
    let size: Int?
    let modified: Date?
    let kind: String
    var name: String { id.lastPathComponent }
    var directory: Bool { id.hasDirectoryPath }
    var bytes: String {
      size.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? ""
    }
  }
  struct Options: Equatable {
    var mode = "list"
    var sort = "name"
    var hidden = false
    var reverse = false
    var iconSize = 64
    var info = false
    var columns = "size modified kind"
    var widths = ""
    var stacks = "none"
    var wire: Object {
      [
        "view": mode, "sort": sort, "descending": String(reverse), "icon-size": String(iconSize),
        "info": String(info), "columns": columns, "widths": widths, "stacks": stacks,
      ]
    }
    mutating func update(_ node: Node, previous: Node?) {
      func changed(_ key: String) -> Bool {
        previous == nil || node[key] != previous?[key] || node.has(key) != previous?.has(key)
      }
      if changed("view") { mode = node.has("view") ? node["view"] : "list" }
      if changed("sort") { sort = node.has("sort") ? node["sort"] : "name" }
      if changed("icon-size") { iconSize = min(256, max(16, Int(node["icon-size"]) ?? 64)) }
      if changed("show-hidden") { hidden = node.has("show-hidden") }
      if changed("descending") { reverse = node.has("descending") }
      if changed("info") { info = node.has("info") }
      if changed("columns") {
        columns = node.has("columns") ? node["columns"] : "size modified kind"
      }
      if changed("widths") { widths = node["widths"] }
      if changed("stacks") { stacks = node.has("stacks") ? node["stacks"] : "none" }
    }
  }
  static func scan(
    _ folder: URL, within root: String, options: Options, filter: String, onlyFolders: Bool
  ) throws -> [Item] {
    guard allowed(folder, within: root) else { throw CocoaError(.fileReadNoPermission) }
    let keys: Set<URLResourceKey> = [
      .isDirectoryKey, .fileSizeKey, .contentModificationDateKey, .contentTypeKey,
    ]
    let urls = try FileManager.default.contentsOfDirectory(
      at: folder, includingPropertiesForKeys: Array(keys),
      options: options.hidden ? [] : .skipsHiddenFiles)
    let patterns = filter.lowercased().split(separator: " ").map(String.init)
    var items: [Item] = []
    for url in urls {
      try Task.checkCancellation()
      guard allowed(url, within: root) else { continue }
      if !url.hasDirectoryPath {
        guard !onlyFolders,
          patterns.isEmpty
            || patterns.contains(where: { fnmatch($0, url.lastPathComponent.lowercased(), 0) == 0 })
        else { continue }
      }
      let values = try? url.resourceValues(forKeys: keys)
      items.append(
        Item(
          id: url, size: url.hasDirectoryPath ? nil : values?.fileSize,
          modified: values?.contentModificationDate,
          kind: values?.contentType?.localizedDescription ?? url.pathExtension))
    }
    return items.sorted { left, right in
      if left.directory != right.directory { return left.directory }
      let (a, b) = options.reverse ? (right, left) : (left, right)
      switch options.sort {
      case "size" where (a.size ?? 0) != (b.size ?? 0): return (a.size ?? 0) < (b.size ?? 0)
      case "modified" where (a.modified ?? .distantPast) != (b.modified ?? .distantPast):
        return (a.modified ?? .distantPast) < (b.modified ?? .distantPast)
      case "kind" where a.kind != b.kind:
        return a.kind.localizedStandardCompare(b.kind) == .orderedAscending
      default: return a.name.localizedStandardCompare(b.name) == .orderedAscending
      }
    }
  }
}

// Keep the directory state alive when SwiftUI unmounts a background tab.
@MainActor final class FileSession: ObservableObject {
  weak var host: Host?
  private(set) var node: Node
  @Published private(set) var folder: URL
  @Published private(set) var history: [URL] = []
  @Published private(set) var future: [URL] = []
  @Published private(set) var entries: [Directory.Item] = []
  @Published var selected: Set<URL> = [] {
    didSet {
      if selected != oldValue {
        host?.event(
          node, "select", ["paths": selected.map(\.path).sorted().joined(separator: "\n")])
      }
    }
  }
  @Published var error = ""
  @Published var operationError = ""
  @Published var operations = FileHistory()
  @Published var options = Directory.Options()
  @Published var editing = false
  private var editFolder: URL?
  @Published var original: URL?
  @Published var filename = ""
  @Published var search = ""
  @Published var finding = false
  @Published var selecting = false
  @Published var loading = false
  private var watcher: DispatchSourceFileSystemObject?
  private var scan: Task<[Directory.Item], Error>?
  private var refresh: Task<Void, Never>?
  private var generation = 0
  private var pendingSelection: Set<String>?
  func selectAfterChange(_ urls: Set<URL>) {
    // A native List drops selection for rows it has not received yet.
    // Resolve new names against the next successful scan, including when a
    // filesystem event supersedes the scan started by the action.
    if urls.allSatisfy({ Directory.same($0.deletingLastPathComponent(), folder) }) {
      pendingSelection = Set(urls.map(\.lastPathComponent))
    } else {
      selected = urls
    }
    reload()
  }
  var within: String { node["within"] }
  var filtered: [Directory.Item] {
    search.isEmpty ? entries : entries.filter { $0.name.localizedCaseInsensitiveContains(search) }
  }
  var columns: [URL] {
    var result = [folder]
    for previous in history.reversed() {
      guard previous.path == result[0].deletingLastPathComponent().path,
        previous.path != result[0].path
      else { break }
      result.insert(previous, at: 0)
    }
    return result
  }
  var parent: URL { folder.deletingLastPathComponent() }
  var canGoUp: Bool {
    #if os(iOS)
      if folder.standardizedFileURL.path == Directory.documents.standardizedFileURL.path
        || host?.files.scoped.contains(folder) == true
      {
        return false
      }
    #endif
    return folder.path != parent.path && Directory.allowed(parent, within: within)
  }
  init(_ node: Node, host: Host?, at location: URL? = nil) {
    self.node = node
    self.host = host
    folder = location ?? Directory.location(node["path"], within: node["within"])
    options.update(node, previous: nil)
  }
  func update(_ node: Node) {
    let old = self.node
    self.node = node
    var next = options
    next.update(node, previous: old)
    let changed = next != options
    if changed { options = next }
    if old["within"] != within { operations = FileHistory() }
    if old["within"] != within || old["path"] != node["path"] {
      history.removeAll()
      future.removeAll()
      switchFolder(Directory.location(node["path"], within: within), notify: false)
    } else if changed || old["filter"] != node["filter"]
      || old.has("only-folders") != node.has("only-folders")
    {
      reload()
    }
  }
  func activate() {
    if watcher == nil {
      watch()
      reload()
    }
  }
  func close() {
    generation += 1
    scan?.cancel()
    refresh?.cancel()
    watcher?.cancel()
    watcher = nil
  }
  deinit {
    watcher?.cancel()
    scan?.cancel()
    refresh?.cancel()
  }
  private func watch() {
    watcher?.cancel()
    watcher = nil
    guard Directory.allowed(folder, within: within) else { return }
    let descriptor = Darwin.open(folder.path, O_EVTONLY | O_CLOEXEC)
    guard descriptor >= 0 else { return }
    let source = DispatchSource.makeFileSystemObjectSource(
      fileDescriptor: descriptor, eventMask: [.write, .rename, .delete, .attrib, .extend, .revoke],
      queue: .main)
    source.setCancelHandler { Darwin.close(descriptor) }
    source.setEventHandler { [weak self] in
      guard let self else { return }
      self.refresh?.cancel()
      self.refresh = Task { [weak self] in
        do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
        self?.reload()
      }
    }
    watcher = source
    source.resume()
  }
  func reload() {
    generation += 1
    let request = generation
    scan?.cancel()
    loading = true
    let root = within
    let filter = node["filter"]
    let onlyFolders = node.has("only-folders")
    let job = Task.detached(priority: .userInitiated) { [folder, options] in
      try Directory.scan(
        folder, within: root, options: options, filter: filter, onlyFolders: onlyFolders)
    }
    scan = job
    Task { [weak self] in
      let result = await job.result
      guard let self, self.generation == request else { return }
      self.loading = false
      switch result {
      case .success(let items):
        self.entries = items
        // Foundation may return relative file URLs from a directory enumeration.
        let paths = Set(self.selected.map(\.path))
        var kept = Set(items.lazy.map(\.id).filter { paths.contains($0.path) })
        if let names = self.pendingSelection {
          self.pendingSelection = nil
          kept = Set(items.filter { names.contains($0.name) }.map(\.id))
        } else if self.options.mode == "tree" {
          kept.formUnion(
            self.selected.filter {
              $0.deletingLastPathComponent().path != self.folder.path
                && Directory.allowed($0, within: self.within)
                && FileManager.default.fileExists(atPath: $0.path)
            })
        }
        if kept != self.selected { self.selected = kept }
      case .failure(let failure):
        self.entries = []
        self.selected = []
        self.error = failure.localizedDescription
      }
    }
  }
  func set<T>(_ key: WritableKeyPath<Directory.Options, T>, _ value: T) {
    let previous = options
    options[keyPath: key] = value
    if options == previous { return }
    if previous.hidden != options.hidden || previous.sort != options.sort
      || previous.reverse != options.reverse
    {
      reload()
    }
    host?.event(node, "options", options.wire)
  }
  func navigate(_ url: URL, remember: Bool = true) {
    let target = Directory.location(url.path, within: within)
    guard Directory.allowed(url, within: within), target.path != folder.path else { return }
    var directory: ObjCBool = false
    guard FileManager.default.fileExists(atPath: target.path, isDirectory: &directory),
      directory.boolValue
    else {
      error = CocoaError(.fileReadNoSuchFile).localizedDescription
      return
    }
    if remember {
      history.append(folder)
      future.removeAll()
    }
    switchFolder(target, notify: true)
  }
  private func switchFolder(_ url: URL, notify: Bool) {
    pendingSelection = nil
    folder = url
    search = ""
    editing = false
    error = ""
    entries.removeAll()
    selected = []
    watch()
    reload()
    if notify { host?.event(node, "navigate", ["path": url.path, "name": Directory.title(url)]) }
  }
  func open(_ url: URL) {
    guard Directory.allowed(url, within: within) else { return }
    selected = [url]
    if url.hasDirectoryPath && !node.has("desktop") {
      navigate(url)
    } else {
      if node.kind == "file-browser" { host?.offer(url, within: within) }
      host?.event(node, "open", ["path": url.path])
    }
  }
  func edit(_ old: URL?, name: String? = nil) {
    guard node.has("editable"), Directory.allowed(folder, within: within) else { return }
    editFolder = folder
    original = old
    filename = name ?? old?.lastPathComponent ?? "New Folder"
    editing = true
  }
  func commit() {
    guard !operations.busy, editFolder == folder, node.has("editable"),
      Directory.allowed(folder, within: within)
    else { return }
    do {
      if let original, !Directory.allowed(original, within: within) {
        throw CocoaError(.fileWriteNoPermission)
      }
      let destination = original?.deletingLastPathComponent() ?? folder
      guard Directory.allowed(destination, within: within) else {
        throw CocoaError(.fileWriteNoPermission)
      }
      let url = try Directory.rename(original, in: destination, to: filename)
      if original?.path != url.path {
        operations.record([FileChange(source: try FileReference(url), destination: original)])
      }
      operationError = ""
      editing = false
      selectAfterChange([url])
    } catch { operationError = error.localizedDescription }
  }
  func command(_ action: String, _ props: Object = [:]) {
    let path = (props["path"] as? String).map(Directory.url)
    switch action {
    case "drop":
      if let id = props["drag"] as? String, let drop = host?.files.drops[id],
        drop.accepted, !drop.urls.isEmpty
      {
        host?.files.drops[id] = nil
        _ = accept([FileDrag(urls: drop.urls)], into: folder)
      }
    case "back":
      if let url = history.popLast() {
        let before = folder
        navigate(url, remember: false)
        if folder != before { future.append(before) }
      }
    case "forward":
      if let url = future.popLast() {
        let before = folder
        navigate(url, remember: false)
        if folder != before { history.append(before) }
      }
    case "up": if canGoUp { navigate(parent) }
    case "open": if let url = path ?? selected.first { open(url) }
    case "navigate": if let path { navigate(path) }
    case "reveal":
      if let path, Directory.allowed(path, within: within) {
        navigate(path.deletingLastPathComponent())
        if folder.path == path.deletingLastPathComponent().path { selected = [path] }
      }
    case "folder": edit(nil)
    case "new-folder": edit(nil, name: props["name"] as? String)
    case "duplicate", "copy", "cut", "paste", "move-here", "trash", "undo", "redo":
      operations.perform(action, in: self)
    case "rename": if selected.count == 1 { edit(selected.first) }
    case "peek":
      if let url = selected.first, Directory.allowed(url, within: within) { host?.preview = url }
    case "info": set(\.info, !options.info)
    case "icons", "grid": set(\.mode, "grid")
    case "list", "columns", "tree": set(\.mode, action)
    case "hidden": set(\.hidden, !options.hidden)
    case "larger": set(\.iconSize, min(256, options.iconSize + 16))
    case "smaller": set(\.iconSize, max(16, options.iconSize - 16))
    case "usual-size": set(\.iconSize, 64)
    case "by-name", "by-kind", "by-size", "by-modified": set(\.sort, String(action.dropFirst(3)))
    case "find": finding = true
    case "refresh": reload()
    case "tab":
      for url in selected where url.hasDirectoryPath && node.has("tabs") {
        host?.event(node, "new-tab", ["path": url.path, "name": Directory.title(url)])
      }
    case "copy-path":
      if !selected.isEmpty { host?.copyText(selected.map(\.path).sorted().joined(separator: "\n")) }
    default: break
    }
  }
}
