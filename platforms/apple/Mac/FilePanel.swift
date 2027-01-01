// A dialog for choosing files, as a panel of AppKit

import AppKit
import UniformTypeIdentifiers

@MainActor final class FilePanel: NSObject, NSOpenSavePanelDelegate, OpenDialog {
  /// Names of files that can be chosen, such as `*.png`
  private struct Filter {
    let name: String
    let patterns: [String]

    /// As in services/files/src/dialog.rs
    static func all(_ text: String) -> [Filter] {
      text.split(separator: ";").compactMap { (part: Substring) -> Filter? in
        guard let colon = part.firstIndex(of: ":") else { return nil }
        let name: String = part[..<colon].trimmingCharacters(in: .whitespaces)
        let patterns: [Substring] = part[part.index(after: colon)...].split {
          $0 == " " || $0 == ","
        }
        return Filter(name: name, patterns: patterns.map { String($0) })
      }
    }

    /// What is after the dot, for patterns that are only about that
    var endings: [String] {
      patterns.compactMap { (pattern: String) -> String? in
        guard pattern.hasPrefix("*.") else { return nil }
        let ending = String(pattern.dropFirst(2))
        let isPlain: Bool = !ending.isEmpty && !ending.contains("*") && !ending.contains("?")
        return isPlain ? ending : nil
      }
    }

    func allows(_ name: String) -> Bool {
      if patterns.isEmpty { return true }
      return patterns.contains { fnmatch($0.lowercased(), name.lowercased(), 0) == 0 }
    }

    /// With the first ending if it has none of them
    func named(_ name: String) -> String {
      guard !allows(name), let ending = endings.first else { return name }
      return name + "." + ending
    }

    /// What AppKit calls these, or nothing if some are about more than the ending
    var types: [UTType] {
      guard endings.count == patterns.count else { return [] }
      let all: [UTType?] = endings.map { (ending: String) -> UTType? in
        // AppKit only looks at the last part of `tar.gz`.
        UTType(filenameExtension: ending.components(separatedBy: ".").last ?? ending)
      }
      let known: [UTType] = all.compactMap { $0 }
      return known.count == all.count ? known : []
    }
  }

  private(set) weak var parent: NSWindow?
  private var state: DialogState
  private let tell: DialogTeller
  private let chooser: NSSavePanel
  private let filters: [Filter]
  private var chosen = 0
  private var popUp: NSPopUpButton?
  private var isOver = false

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    filters = Filter.all(state.text("filters"))
    let mode: String = state.text("mode")
    if mode == "save" {
      chooser = NSSavePanel()
    } else {
      let panel = NSOpenPanel()
      panel.canChooseDirectories = mode == "folder"
      panel.canChooseFiles = mode != "folder"
      panel.allowsMultipleSelection = state.has("multiple")
      chooser = panel
    }
    super.init()
    chooser.canCreateDirectories = mode != "open"
    chooser.isExtensionHidden = false
    chooser.delegate = self
    if filters.count > 1 && mode != "folder" {
      chooser.accessoryView = filterRow()
      // It would only be there after a button was pressed.
      (chooser as? NSOpenPanel)?.isAccessoryViewDisclosed = true
    }
    choose(state.text("filter"))
    showWords()
    showFolder()
    chooser.nameFieldStringValue = state.text("name")
  }

  private var isSave: Bool { state.text("mode") == "save" }
  private var filter: Filter? { filters.indices.contains(chosen) ? filters[chosen] : nil }

  private func showWords() {
    let title: String = state.text("title")
    chooser.title = title
    // Nobody sees the title of a sheet. It doesn't have to say what the button says, too.
    let isPlain: Bool = title == state.text("accept") || title == "Open" || title == "Save"
    chooser.message = isPlain ? "" : title
    if state.has("accept") { chooser.prompt = state.text("accept") }
  }

  private func showFolder() {
    let folder: String = state.text("folder")
    if !folder.isEmpty { chooser.directoryURL = URL(fileURLWithPath: folder, isDirectory: true) }
  }

  // Filters

  private func filterRow() -> NSView {
    let label = NSTextField(labelWithString: isSave ? "Format:" : "Show:")
    let button = NSPopUpButton(frame: .zero, pullsDown: false)
    // Two can have the same name, which `addItem(withTitle:)` doesn't allow.
    for filter in filters {
      button.menu?.addItem(NSMenuItem(title: filter.name, action: nil, keyEquivalent: ""))
    }
    button.target = self
    button.action = #selector(chooseFilter(_:))
    button.setAccessibilityLabel(isSave ? "Format" : "Show")
    label.sizeToFit()
    button.sizeToFit()
    let (around, gap): (CGFloat, CGFloat) = (12, 6)
    let height: CGFloat = button.frame.height + around * 2
    label.setFrameOrigin(NSPoint(x: around, y: (height - label.frame.height) / 2))
    button.setFrameOrigin(NSPoint(x: label.frame.maxX + gap, y: around))
    let row = NSView(
      frame: NSRect(x: 0, y: 0, width: button.frame.maxX + around, height: height))
    row.addSubview(label)
    row.addSubview(button)
    popUp = button
    return row
  }

  @objc private func chooseFilter(_ button: NSPopUpButton) {
    let old: Filter? = filter
    let name: String = chooser.nameFieldStringValue
    chosen = max(button.indexOfSelectedItem, 0)
    useFilter()
    guard isSave, !name.isEmpty, let new = filter, !new.allows(name) else { return }
    // A file with the ending of the filter before gets that of the new one.
    let last: String? = old?.endings.first { name.lowercased().hasSuffix("." + $0.lowercased()) }
    let plain: String = last.map { String(name.dropLast($0.count + 1)) } ?? name
    chooser.nameFieldStringValue = new.named(plain)
  }

  private func choose(_ name: String) {
    chosen = filters.firstIndex { $0.name == name } ?? 0
    popUp?.selectItem(at: chosen)
    useFilter()
  }

  private func useFilter() {
    chooser.allowedContentTypes = state.text("mode") == "folder" ? [] : filter?.types ?? []
    // Have it ask again which files can be chosen.
    if chooser.isVisible { chooser.validateVisibleColumns() }
  }

  /// Types of AppKit also allow others: Markdown is plain text, too.
  func panel(_ sender: Any, shouldEnable url: URL) -> Bool {
    guard state.text("mode") != "folder", let filter = filter else { return true }
    let keys: Set<URLResourceKey> = [.isDirectoryKey, .isPackageKey]
    let values: URLResourceValues? = try? url.resolvingSymlinksInPath().resourceValues(forKeys: keys)
    if values?.isDirectory == true && values?.isPackage != true { return true }
    return filter.allows(url.lastPathComponent)
  }

  /// The name gets its ending before AppKit asks whether to replace a file.
  func panel(_ sender: Any, userEnteredFilename filename: String, confirmed okFlag: Bool) -> String? {
    okFlag ? filter?.named(filename) ?? filename : filename
  }

  // Opening, and answers

  func open(over window: NSWindow?) {
    parent = window
    let done: (NSApplication.ModalResponse) -> Void = { (response: NSApplication.ModalResponse) in
      MainActor.assumeIsolated { self.finish(isChosen: response == .OK) }
    }
    if let window = window {
      chooser.beginSheetModal(for: window, completionHandler: done)
    } else {
      chooser.begin(completionHandler: done)
      NSApp.activate(ignoringOtherApps: true)
    }
  }

  func change(to new: DialogState) -> Bool {
    let fixed: [String] = ["mode", "filters"]
    let flags: [String] = ["multiple", "modeless"]
    guard !isOver, new.kind == state.kind, fixed.allSatisfy({ new.text($0) == state.text($0) }),
      flags.allSatisfy({ new.has($0) == state.has($0) })
    else { return false }
    let old: DialogState = state
    state = new
    showWords()
    if new.text("folder") != old.text("folder") { showFolder() }
    if new.text("name") != old.text("name") { chooser.nameFieldStringValue = new.text("name") }
    if new.text("filter") != old.text("filter") { choose(new.text("filter")) }
    return true
  }

  func close() {
    guard !isOver else { return }
    isOver = true
    chooser.cancel(nil)
  }

  private func finish(isChosen: Bool) {
    guard !isOver else { return }
    var urls: [URL] = []
    if isChosen { urls = (chooser as? NSOpenPanel)?.urls ?? [chooser.url].compactMap { $0 } }
    if isSave, let url = urls.first, let filter = filter {
      // AppKit may not have asked us for the name.
      let name: String = filter.named(url.lastPathComponent)
      if name != url.lastPathComponent {
        let other: URL = url.deletingLastPathComponent().appendingPathComponent(name)
        if FileManager.default.fileExists(atPath: other.path) {
          askAgain(name)
          return
        }
        urls = [other]
      }
    }
    isOver = true
    if urls.isEmpty {
      tell(state.id, "close", [])
      return
    }
    var props: [[String]] = [["paths", urls.map { $0.path }.joined(separator: "\n")]]
    if let filter = filter { props.append(["filter", filter.name]) }
    tell(state.id, "select", props)
  }

  /// There is a file with the whole name, and only AppKit asks whether to replace it.
  private func askAgain(_ name: String) {
    RunLoop.main.perform(inModes: [.common]) {
      MainActor.assumeIsolated {
        guard !self.isOver else { return }
        self.chooser.nameFieldStringValue = name
        self.open(over: self.parent)
      }
    }
  }
}
