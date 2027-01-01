// The pickers of UIKit for colors and fonts, which come from below

import UIKit

@MainActor final class ColorSheet: NSObject, OpenDialog, UIColorPickerViewControllerDelegate {
  private(set) var state: DialogState
  private let picker = UIColorPickerViewController()
  private let tell: DialogTeller
  /// What was chosen, if something was
  private var chosen: String?

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    super.init()
    picker.supportsAlpha = state.has("alpha")
    picker.delegate = self
    // The app is still to be seen above it.
    picker.sheetPresentationController?.detents = [.medium(), .large()]
    fill()
  }

  var controller: UIViewController { picker }
  var typed: String? { nil }

  private func fill() {
    picker.title = state.text("title")
    if let color = PickedColor.read(state.text("value")) { picker.selectedColor = color }
  }

  func change(to new: DialogState) -> Bool {
    guard new.kind == state.kind, new.has("alpha") == state.has("alpha") else { return false }
    let old: DialogState = state
    state = new
    let value: String = new.text("value")
    let isNew: Bool = value != old.text("value") && value != chosen
    if isNew { fill() } else { picker.title = new.text("title") }
    return true
  }

  func colorPickerViewController(
    _ viewController: UIColorPickerViewController, didSelect color: UIColor, continuously: Bool
  ) {
    guard let text = PickedColor.text(color) else { return }
    chosen = text
    // It has no button to take it. Whoever waits for that hears it at the end.
    if state.has("modeless") { tell(state.id, continuously ? "input" : "change", [["value", text]]) }
  }

  func colorPickerViewControllerDidFinish(_ viewController: UIColorPickerViewController) {
    if let chosen = chosen, !state.has("modeless") {
      tell(state.id, "select", [["value", chosen]])
    } else {
      tell(state.id, "close", [])
    }
  }
}

@MainActor final class FontSheet: NSObject, OpenDialog, UIFontPickerViewControllerDelegate {
  private(set) var state: DialogState
  private let picker: UIFontPickerViewController
  private let tell: DialogTeller

  init(_ state: DialogState, tell: @escaping DialogTeller) {
    self.state = state
    self.tell = tell
    let wanted = UIFontPickerViewController.Configuration()
    // Only families, as it has no sizes either.
    wanted.includeFaces = false
    if state.has("only-monospaced") { wanted.filteredTraits = .traitMonoSpace }
    picker = UIFontPickerViewController(configuration: wanted)
    super.init()
    picker.delegate = self
    picker.title = state.text("title")
    let family: String = state.text("family")
    if !family.isEmpty && family != PickedFont.monospace {
      picker.selectedFontDescriptor = UIFontDescriptor(fontAttributes: [.family: family])
    }
  }

  var controller: UIViewController { picker }
  var typed: String? { nil }

  func change(to new: DialogState) -> Bool {
    guard new.props == state.props else { return false }
    state = new
    return true
  }

  func fontPickerViewControllerDidPickFont(_ viewController: UIFontPickerViewController) {
    guard let chosen = viewController.selectedFontDescriptor else { return }
    let said = chosen.object(forKey: .family) as? String
    let family: String = said ?? UIFont(descriptor: chosen, size: 14).familyName
    tell(state.id, "select", [["family", PickedFont.family(family)]])
  }

  func fontPickerViewControllerDidCancel(_ viewController: UIFontPickerViewController) {
    tell(state.id, "close", [])
  }
}
