import SwiftUI
import UniformTypeIdentifiers

struct DocumentFormat {
  let label: String
  let extensions: [String]
  var types: [UTType] {
    var result: [UTType] = []
    for ext in extensions {
      guard let type = UTType(filenameExtension: ext) else { continue }
      if !result.contains(type) { result.append(type) }
    }
    return result.isEmpty ? [.item] : result
  }
  func matches(_ name: String) -> Bool {
    extensions.isEmpty || extensions.contains { name.lowercased().hasSuffix("." + $0) }
  }
  func suggested(_ name: String) -> String {
    guard let ext = extensions.first, !matches(name) else { return name }
    let base = (name as NSString).deletingPathExtension
    return base + "." + ext
  }
}

struct DocumentFormats {
  let choices: [DocumentFormat]
  let initial: Int
  init(_ props: Object) {
    let spec = props["filters"] as? String ?? ""
    let name = props["name"] as? String ?? ""
    let formats: [DocumentFormat] = spec.split(separator: ";").compactMap { row in
      let fields = row.split(separator: ":", maxSplits: 1)
      guard fields.count == 2 else { return nil }
      let patterns = fields[1].split(whereSeparator: { $0.isWhitespace })
      let suffixes = patterns.compactMap { value -> String? in
        guard value.hasPrefix("*."), value.count > 2 else { return nil }
        let ext = value.dropFirst(2).lowercased()
        guard !ext.contains(where: { "*?/\\\n\r".contains($0) }) else { return nil }
        return ext
      }
      return DocumentFormat(
        label: String(fields[0]), extensions: suffixes.count == patterns.count ? suffixes : [])
    }
    choices = formats
    initial =
      formats.firstIndex { $0.label == props["filter"] as? String }
      ?? formats.firstIndex { !$0.extensions.isEmpty && $0.matches(name) } ?? 0
  }
  static func validName(_ name: String) -> Bool {
    !["", ".", ".."].contains(name.trimmingCharacters(in: .whitespacesAndNewlines))
      && !name.contains(where: { "/\n\r\0".contains($0) })
  }
}

#if os(macOS)
  @MainActor final class PanelFormats: NSObject {
    let formats: DocumentFormats
    let menu = NSPopUpButton(frame: .zero, pullsDown: false)
    weak var panel: NSSavePanel?
    var selected: DocumentFormat? {
      guard formats.choices.indices.contains(menu.indexOfSelectedItem) else { return nil }
      return formats.choices[menu.indexOfSelectedItem]
    }
    init(_ formats: DocumentFormats, panel: NSSavePanel) {
      self.formats = formats
      self.panel = panel
      super.init()
      guard !formats.choices.isEmpty else { return }
      menu.addItems(withTitles: formats.choices.map(\.label))
      menu.selectItem(at: formats.initial)
      menu.target = self
      menu.action = #selector(changed)
      if formats.choices.count > 1 {
        menu.sizeToFit()
        panel.accessoryView = menu
        (panel as? NSOpenPanel)?.isAccessoryViewDisclosed = true
      }
      changed()
    }
    @objc private func changed() {
      guard let panel, let selected else { return }
      let previous = panel.nameFieldStringValue
      panel.allowedContentTypes = selected.types
      if !(panel is NSOpenPanel), !previous.isEmpty {
        panel.nameFieldStringValue = selected.suggested(previous)
      }
    }
  }
#endif

#if os(iOS)
  // The controller needs a writable path before it can encode the document.
  // Pick the destination directory and limit the grant we return to one name.
  @MainActor final class MobileDocumentRequest {
    weak var host: Host?
    let props: Object
    let formats: DocumentFormats
    let name: String
    let completion: ([URL], String?) -> Void
    var save: Bool { props["mode"] as? String == "save" }
    var folder: Bool { ["folder", "directory"].contains(props["mode"] as? String ?? "") }
    init(
      host: Host, props: Object, formats: DocumentFormats, name: String,
      completion: @escaping ([URL], String?) -> Void
    ) {
      self.host = host
      self.props = props
      self.formats = formats
      self.name = name
      self.completion = completion
    }
    func present(_ controller: UIViewController) {
      guard let parent = host?.presenter() else {
        completion([], nil)
        return
      }
      if let transition = parent.transitionCoordinator,
        parent.isBeingDismissed || parent.presentedViewController?.isBeingDismissed == true
      {
        if transition.animate(
          alongsideTransition: nil, completion: { _ in self.present(controller) })
        {
          return
        }
      }
      parent.present(controller, animated: true)
    }
    func begin() {
      if folder {
        pick(nil, filename: nil)
        return
      }
      if !save && formats.choices.count <= 1 {
        pick(formats.choices.first, filename: nil)
        return
      }
      let alert = UIAlertController(
        title: props["title"] as? String ?? (save ? "Save As" : "File Type"), message: nil,
        preferredStyle: .alert)
      if save {
        alert.addTextField { field in
          field.text = self.name
          field.autocorrectionType = .no
          field.autocapitalizationType = .none
          field.clearButtonMode = .whileEditing
        }
      }
      let choices: [DocumentFormat?] = formats.choices.isEmpty ? [nil] : formats.choices.map { $0 }
      for (index, format) in choices.enumerated() {
        let title = choices.count > 1 ? format?.label : props["accept"] as? String ?? "Save"
        let action = UIAlertAction(title: title, style: .default) { [weak alert] _ in
          let typed = alert?.textFields?.first?.text ?? self.name
          if self.save && !DocumentFormats.validName(typed) {
            self.begin()
            return
          }
          self.pick(format, filename: self.save ? format?.suggested(typed) ?? typed : nil)
        }
        alert.addAction(action)
        if index == formats.initial { alert.preferredAction = action }
      }
      alert.addAction(
        UIAlertAction(title: "Cancel", style: .cancel) { _ in self.completion([], nil) })
      present(alert)
    }
    func pick(_ format: DocumentFormat?, filename: String?) {
      guard let host else {
        completion([], nil)
        return
      }
      let picker = UIDocumentPickerViewController(
        forOpeningContentTypes: folder || save ? [.folder] : format?.types ?? [.item])
      picker.allowsMultipleSelection = !save && props["multiple"] != nil
      if let path = props["folder"] as? String { picker.directoryURL = Directory.url(path) }
      host.files.finish = { urls in
        guard let name = filename, let directory = urls.first else {
          self.completion(urls, format?.label)
          return
        }
        guard DocumentFormats.validName(name) else {
          self.completion([], nil)
          return
        }
        let target = directory.appendingPathComponent(name)
        guard Directory.allowed(target, within: directory.path) else {
          self.completion([], nil)
          return
        }
        if FileManager.default.fileExists(atPath: target.path) {
          let alert = UIAlertController(
            title: name, message: "Replace this file?", preferredStyle: .alert)
          alert.addAction(
            UIAlertAction(title: "Cancel", style: .cancel) { _ in self.completion([], nil) })
          alert.addAction(
            UIAlertAction(title: "Replace", style: .destructive) { _ in
              self.completion([target], format?.label)
            })
          self.present(alert)
        } else {
          self.completion([target], format?.label)
        }
      }
      picker.delegate = host.files
      present(picker)
    }
  }
#endif
