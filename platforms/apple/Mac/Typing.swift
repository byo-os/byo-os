// Input methods, which make text of several keys, such as Pinyin or an accent and its letter

import AppKit
import Carbon.HIToolbox

/// What AppKit thinks is the text. It only has what isn't finished yet, as all else is in the text daemon.
@MainActor final class Composer: NSObject, NSTextInputClient {
  /// What has become of a key
  enum Answer {
    /// The input method has used it.
    case taken
    /// It writes this.
    case wrote(String)
    /// It is only a key.
    case nothing
  }

  private weak var stage: Stage?
  private var marked = ""
  private var selection = NSRange(location: 0, length: 0)
  /// What has happened during a key
  private var isKey = false
  private var written = ""
  private var hasCommand = false
  private var hasSent = false
  private(set) lazy var context: NSTextInputContext = NSTextInputContext(client: self)

  init(stage: Stage) {
    self.stage = stage
    super.init()
  }

  /// Only keyboards with Latin letters are for passwords, as everywhere on a Mac.
  func setSecret(_ isSecret: Bool) {
    context.allowedInputSourceLocales = isSecret ? [NSAllRomanInputSourcesLocaleIdentifier] : nil
  }

  /// Something else has the focus.
  func reset() {
    marked = ""
    context.discardMarkedText()
  }

  func handle(_ event: NSEvent) -> Answer {
    let wasMarked: Bool = !marked.isEmpty
    isKey = true
    written = ""
    hasCommand = false
    hasSent = false
    _ = context.handleEvent(event)
    isKey = false
    if !written.isEmpty { return .wrote(written) }
    // Such as an arrow, which can also have finished an accent
    if hasCommand { return .nothing }
    return wasMarked || hasSent ? .taken : .nothing
  }

  private func send(_ input: Input) {
    hasSent = true
    stage?.send(input)
  }

  private static func plain(_ string: Any) -> String {
    if let text = string as? NSAttributedString { return text.string }
    return string as? String ?? ""
  }

  // What input methods call

  func insertText(_ string: Any, replacementRange: NSRange) {
    let text: String = Composer.plain(string)
    let wasMarked: Bool = !marked.isEmpty
    marked = ""
    if isKey && !wasMarked && !hasSent {
      written += text
    } else {
      // This also takes away what wasn't finished.
      send(Input.text(text))
    }
  }

  func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
    let text: String = Composer.plain(string)
    if text.isEmpty && marked.isEmpty { return }
    marked = text
    selection = selectedRange
    send(Input.compose(text, selection: selectedRange))
  }

  /// It stays as it is.
  func unmarkText() {
    let text: String = marked
    marked = ""
    if !text.isEmpty { send(Input.text(text)) }
  }

  /// The engine gets the key itself, and the text daemon knows what it does.
  func doCommand(by selector: Selector) { hasCommand = true }

  func hasMarkedText() -> Bool { !marked.isEmpty }

  func markedRange() -> NSRange {
    let length: Int = (marked as NSString).length
    return NSRange(location: length == 0 ? NSNotFound : 0, length: length)
  }

  func selectedRange() -> NSRange {
    marked.isEmpty ? NSRange(location: 0, length: 0) : selection
  }

  func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?)
    -> NSAttributedString?
  {
    let whole = marked as NSString
    guard range.location != NSNotFound, range.length > 0,
      range.location + range.length <= whole.length
    else { return nil }
    actualRange?.pointee = range
    return NSAttributedString(string: whole.substring(with: range))
  }

  func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

  func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
    actualRange?.pointee = range
    return stage?.caretPlace ?? .zero
  }

  func characterIndex(for point: NSPoint) -> Int { NSNotFound }
}

/// macOS counts how often this is turned on, so it has to be turned off as often.
@MainActor enum SecretKeys {
  private static var isOn = false

  static func set(_ new: Bool) {
    guard new != isOn else { return }
    isOn = new
    if new { _ = EnableSecureEventInput() } else { _ = DisableSecureEventInput() }
  }
}
