// The picker of UIKit for files, also those of other apps

import UIKit
import UniformTypeIdentifiers

@MainActor final class FilePicker: NSObject, OpenDialog, UIDocumentPickerDelegate {
  private(set) var state: DialogState
  private let picker: UIDocumentPickerViewController
  private let tell: DialogTeller
  private let filter: FileFilter?

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    let filters: [FileFilter] = FileFilter.all(state.text("filters"))
    filter = filters.first { $0.name == state.text("filter") } ?? filters.first
    switch state.text("mode") {
    case "save":
      picker = UIDocumentPickerViewController(
        forExporting: [FilePicker.empty(state.text("name"), filter)], asCopy: false)
    case "folder":
      picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder])
    default:
      let types: [UTType] = filter?.types ?? []
      // Not copies, so what someone changes is in the file itself.
      picker = UIDocumentPickerViewController(
        forOpeningContentTypes: types.isEmpty ? [.item] : types, asCopy: false)
      picker.allowsMultipleSelection = state.has("multiple")
    }
    super.init()
    picker.delegate = self
    picker.shouldShowFileExtensions = true
    picker.title = state.text("title")
    let folder: String = state.text("folder")
    if !folder.isEmpty { picker.directoryURL = URL(fileURLWithPath: folder, isDirectory: true) }
  }

  var controller: UIViewController { picker }
  var typed: String? { nil }

  /// UIKit can only move a file that is there already. The program writes into it then.
  private static func empty(_ name: String, _ filter: FileFilter?) -> URL {
    let files = FileManager.default
    let folder: URL = files.temporaryDirectory.appendingPathComponent(
      UUID().uuidString, isDirectory: true)
    let whole: String = name.isEmpty ? Words.document : name
    let file: URL = folder.appendingPathComponent(filter?.named(whole) ?? whole)
    do {
      try files.createDirectory(at: folder, withIntermediateDirectories: true)
      try Data().write(to: file)
    } catch {
      NSLog("byo: can't make %@: %@", file.path, error.localizedDescription)
    }
    return file
  }

  func change(to new: DialogState) -> Bool {
    let fixed: [String] = ["mode", "filters", "filter", "name"]
    guard new.kind == state.kind, fixed.allSatisfy({ new.text($0) == state.text($0) }),
      new.has("multiple") == state.has("multiple")
    else { return false }
    state = new
    picker.title = new.text("title")
    return true
  }

  func documentPicker(
    _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
  ) {
    let (id, tell, filter): (NodeID, DialogTeller, FileFilter?) = (state.id, tell, filter)
    PickedFiles.keep(urls) { (paths: [String]) in
      if paths.isEmpty {
        tell(id, "close", [])
        return
      }
      var props: [[String]] = [["paths", paths.joined(separator: "\n")]]
      if let filter = filter { props.append(["filter", filter.name]) }
      tell(id, "select", props)
    }
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    tell(state.id, "close", [])
  }
}

/// Files outside of the app that people have chosen for it. It may use them until they go away, also after it was started again.
@MainActor enum PickedFiles {
  private static let key = "byo-picked-files"
  /// How many of them
  private static let most = 100

  /// Programs remember paths, so these have to work before one starts.
  static func begin() {
    let all: [Data] = UserDefaults.standard.array(forKey: key) as? [Data] ?? []
    let kept: [Data] = all.filter { (data: Data) -> Bool in
      var isOld = false
      guard let url = try? URL(resolvingBookmarkData: data, bookmarkDataIsStale: &isOld) else {
        return false
      }
      return url.startAccessingSecurityScopedResource()
    }
    if kept.count != all.count { UserDefaults.standard.set(kept, forKey: key) }
  }

  /// `done` gets the paths once all of them are on this device.
  static func keep(_ urls: [URL], done: @escaping @MainActor ([String]) -> Void) {
    var new: [Data] = []
    for url in urls where url.startAccessingSecurityScopedResource() {
      if let data = try? url.bookmarkData() { new.append(data) }
    }
    let old: [Data] = UserDefaults.standard.array(forKey: key) as? [Data] ?? []
    let all: [Data] = old.filter { !new.contains($0) } + new
    UserDefaults.standard.set(Array(all.suffix(most)), forKey: key)
    DispatchQueue.global(qos: .userInitiated).async {
      var paths: [String] = []
      for url in urls {
        var problem: NSError?
        // Whoever has it gets it from elsewhere before that.
        NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &problem) {
          paths.append($0.path)
        }
        if let problem = problem {
          NSLog("byo: can't get %@: %@", url.path, problem.localizedDescription)
        }
      }
      let found: [String] = paths
      DispatchQueue.main.async { MainActor.assumeIsolated { done(found) } }
    }
  }
}
