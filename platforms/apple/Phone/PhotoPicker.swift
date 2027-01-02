// The picker of UIKit for the photos on the phone. The app needs no permission for it, as it only gets what someone chooses.

import PhotosUI
import UIKit
import UniformTypeIdentifiers

@MainActor final class PhotoPicker: NSObject, OpenDialog, PHPickerViewControllerDelegate {
  private(set) var state: DialogState
  private let picker: PHPickerViewController
  private let tell: DialogTeller

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    var wanted = PHPickerConfiguration()
    // 0 is as many as someone wants.
    wanted.selectionLimit = state.has("multiple") ? 0 : 1
    let types: [UTType] = FileFilter.all(state.text("filters")).first?.types ?? []
    let isOnlyImages: Bool = !types.isEmpty && types.allSatisfy { $0.conforms(to: .image) }
    wanted.filter = isOnlyImages ? .images : .any(of: [.images, .videos])
    // Programs may not know the formats of Apple.
    wanted.preferredAssetRepresentationMode = .compatible
    picker = PHPickerViewController(configuration: wanted)
    super.init()
    picker.delegate = self
  }

  var controller: UIViewController { picker }
  var typed: String? { nil }

  func change(to new: DialogState) -> Bool {
    guard new.kind == state.kind, new.has("photos"), new.has("multiple") == state.has("multiple")
    else { return false }
    state = new
    return true
  }

  func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
    let (id, tell): (NodeID, DialogTeller) = (state.id, tell)
    let copies = PhotoCopies(results.count)
    let all = DispatchGroup()
    for (index, result) in results.enumerated() {
      let provider: NSItemProvider = result.itemProvider
      let isVideo: Bool = provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier)
      let type: UTType = isVideo ? .movie : .image
      all.enter()
      // It may have to come from elsewhere before.
      _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) {
        (file: URL?, problem: (any Error)?) in
        if let file = file {
          copies.take(file, index)
        } else {
          NSLog("byo: can't get a photo: %@", problem?.localizedDescription ?? "")
        }
        all.leave()
      }
    }
    all.notify(queue: .main) {
      MainActor.assumeIsolated {
        let paths: [String] = copies.paths
        if paths.isEmpty {
          tell(id, "close", [])
        } else {
          tell(id, "select", [["paths", paths.joined(separator: "\n")]])
        }
      }
    }
  }
}

/// The files are only there for a moment, so each is moved to a folder of its own, until the system cleans up.
private final class PhotoCopies: @unchecked Sendable {
  private let lock = NSLock()
  private var all: [String?]

  init(_ count: Int) { all = Array(repeating: nil, count: count) }

  /// In the order in which they were chosen
  var paths: [String] { lock.withLock { all.compactMap { $0 } } }

  func take(_ file: URL, _ index: Int) {
    let files = FileManager.default
    let folder: URL = files.temporaryDirectory.appendingPathComponent(
      UUID().uuidString, isDirectory: true)
    let copy: URL = folder.appendingPathComponent(file.lastPathComponent)
    do {
      try files.createDirectory(at: folder, withIntermediateDirectories: true)
      try files.copyItem(at: file, to: copy)
      lock.withLock { all[index] = copy.path }
    } catch {
      NSLog("byo: can't copy %@: %@", file.path, error.localizedDescription)
    }
  }
}
