// The keyboard on the screen, and input methods

import UIKit

/// The keyboard of iOS only comes for a view that takes text. This one is never seen, and gives what is typed to the engine. Its
/// text is only what an input method hasn't finished, as all else is in the text daemon.
@MainActor final class TypingView: UIView, UITextInput {
  private weak var stage: Stage?
  private var marked = ""
  /// Where the caret is in the field, if anybody knows
  var caret: CGRect?
  private var selection = NSRange(location: 0, length: 0)
  /// Keys of a real keyboard that the engine has got
  private var held: Set<UIPress> = []

  // What the keyboard is like. It would correct a text that it doesn't know.
  var autocorrectionType: UITextAutocorrectionType = .no
  var autocapitalizationType: UITextAutocapitalizationType = .none
  var spellCheckingType: UITextSpellCheckingType = .no
  var smartQuotesType: UITextSmartQuotesType = .no
  var smartDashesType: UITextSmartDashesType = .no
  var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
  var inlinePredictionType: UITextInlinePredictionType = .no
  var keyboardType: UIKeyboardType = .default
  var returnKeyType: UIReturnKeyType = .default
  var isSecureTextEntry: Bool = false

  weak var inputDelegate: UITextInputDelegate?
  lazy var tokenizer: UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)
  var markedTextStyle: [NSAttributedString.Key: Any]?

  init(stage: Stage) {
    self.stage = stage
    super.init(frame: .zero)
    isAccessibilityElement = false
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  func show(_ typing: Typing) {
    caret = typing.caret?.rect
    let purpose: String = typing.purpose ?? ""
    let isSecret: Bool = purpose == "password"
    let returns: UIReturnKeyType = purpose == "search" ? .search : .default
    let keyboard: UIKeyboardType
    switch purpose {
    case "email": keyboard = .emailAddress
    case "url", "uri": keyboard = .URL
    case "digits", "numeric", "pin": keyboard = .numberPad
    // The one with only numbers has no minus.
    case "number", "decimal": keyboard = .numbersAndPunctuation
    case "tel", "phone": keyboard = .phonePad
    case "terminal": keyboard = .asciiCapable
    default: keyboard = .default
    }
    let isSame: Bool =
      isSecret == isSecureTextEntry && returns == returnKeyType && keyboard == keyboardType
    isSecureTextEntry = isSecret
    returnKeyType = returns
    keyboardType = keyboard
    if !isFirstResponder { becomeFirstResponder() } else if !isSame { reloadInputViews() }
  }

  /// Something else has the focus.
  func reset() {
    guard !marked.isEmpty else { return }
    inputDelegate?.textWillChange(self)
    marked = ""
    inputDelegate?.textDidChange(self)
  }

  override var canBecomeFirstResponder: Bool { true }
  /// Nobody can touch it, only what is below it.
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { false }

  // What is typed

  /// Only the engine knows, so Backspace is always there.
  var hasText: Bool { true }

  func insertText(_ text: String) {
    let wasMarked: Bool = !marked.isEmpty
    marked = ""
    switch text {
    case "\n":
      if wasMarked { stage?.send(Input.compose("", selection: NSRange(location: 0, length: 0))) }
      press(Key(key: "Enter", code: "Enter", text: "\r"))
    case "\t": press(Key(key: "Tab", code: "Tab", text: "\t"))
    // This also takes away what wasn't finished.
    default: stage?.send(Input.text(text))
    }
  }

  func deleteBackward() {
    if marked.isEmpty {
      press(Key(key: "Backspace", code: "Backspace", text: "\u{8}"))
    } else {
      let rest = String(marked.dropLast())
      setMarkedText(rest, selectedRange: NSRange(location: (rest as NSString).length, length: 0))
    }
  }

  func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
    let text: String = markedText ?? ""
    if text.isEmpty && marked.isEmpty { return }
    marked = text
    selection = selectedRange
    stage?.send(Input.compose(text, selection: selectedRange))
  }

  /// It stays as it is.
  func unmarkText() {
    let text: String = marked
    marked = ""
    if !text.isEmpty { stage?.send(Input.text(text)) }
  }

  func replace(_ range: UITextRange, withText text: String) { insertText(text) }

  private func press(_ key: Key) {
    stage?.sendKey(key, isDown: true)
    stage?.sendKey(key, isDown: false)
  }

  // Where things are in it

  private final class Spot: UITextPosition {
    let at: Int

    init(_ at: Int) {
      self.at = at
      super.init()
    }
  }

  private final class Span: UITextRange {
    let from: Int
    let to: Int

    init(_ from: Int, _ to: Int) {
      self.from = from
      self.to = to
      super.init()
    }

    override var start: UITextPosition { Spot(from) }
    override var end: UITextPosition { Spot(to) }
    override var isEmpty: Bool { from == to }
  }

  private var length: Int { (marked as NSString).length }
  private func at(_ position: UITextPosition) -> Int { (position as? Spot)?.at ?? 0 }

  var beginningOfDocument: UITextPosition { Spot(0) }
  var endOfDocument: UITextPosition { Spot(length) }
  var markedTextRange: UITextRange? { marked.isEmpty ? nil : Span(0, length) }

  /// Only the text daemon can change what is selected.
  var selectedTextRange: UITextRange? {
    get {
      guard !marked.isEmpty, selection.location != NSNotFound else { return Span(length, length) }
      let from: Int = min(selection.location, length)
      return Span(from, min(from + selection.length, length))
    }
    set {}
  }

  func text(in range: UITextRange) -> String? {
    let from: Int = max(0, min(at(range.start), length))
    let to: Int = max(from, min(at(range.end), length))
    return (marked as NSString).substring(with: NSRange(location: from, length: to - from))
  }

  func textRange(from start: UITextPosition, to end: UITextPosition) -> UITextRange? {
    Span(min(at(start), at(end)), max(at(start), at(end)))
  }

  func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
    let new: Int = at(position) + offset
    return new >= 0 && new <= length ? Spot(new) : nil
  }

  func position(
    from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int
  ) -> UITextPosition? {
    let isBack: Bool = direction == .left || direction == .up
    return self.position(from: position, offset: isBack ? -offset : offset)
  }

  func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection)
    -> UITextPosition?
  {
    direction == .left || direction == .up ? range.start : range.end
  }

  func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
    let (a, b): (Int, Int) = (at(position), at(other))
    if a == b { return .orderedSame }
    return a < b ? .orderedAscending : .orderedDescending
  }

  func offset(from: UITextPosition, to toPosition: UITextPosition) -> Int {
    at(toPosition) - at(from)
  }

  func characterRange(
    byExtending position: UITextPosition, in direction: UITextLayoutDirection
  ) -> UITextRange? {
    let isBack: Bool = direction == .left || direction == .up
    return isBack ? Span(0, at(position)) : Span(at(position), length)
  }

  func baseWritingDirection(
    for position: UITextPosition, in direction: UITextStorageDirection
  ) -> NSWritingDirection {
    .natural
  }

  func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

  // We are where the field is, and only know where the caret is in it.

  func firstRect(for range: UITextRange) -> CGRect { caret ?? bounds }
  func caretRect(for position: UITextPosition) -> CGRect {
    caret ?? CGRect(x: 0, y: 0, width: 1, height: bounds.height)
  }
  func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }
  func closestPosition(to point: CGPoint) -> UITextPosition? { endOfDocument }
  func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
    range.end
  }
  func characterRange(at point: CGPoint) -> UITextRange? { nil }

  // Of a real keyboard, the engine gets keys such as arrows and those with ⌘. UIKit makes text of the others, and gets all
  // of them while an input method has something that isn't finished.

  private func isForEngine(_ press: UIPress) -> Bool {
    guard let key = press.key else { return false }
    if key.modifierFlags.contains(.command) || key.modifierFlags.contains(.control) { return true }
    return Keys.isSpecial(key) && marked.isEmpty
  }

  override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    let own: Set<UIPress> = presses.filter { isForEngine($0) }
    held.formUnion(own)
    if !own.isEmpty { stage?.tell(own, isDown: true) }
    let others: Set<UIPress> = presses.subtracting(own)
    if !others.isEmpty { super.pressesBegan(others, with: event) }
  }

  override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    let others: Set<UIPress> = letGo(presses)
    if !others.isEmpty { super.pressesEnded(others, with: event) }
  }

  override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    let others: Set<UIPress> = letGo(presses)
    if !others.isEmpty { super.pressesCancelled(others, with: event) }
  }

  /// Returns those that the engine has never got.
  private func letGo(_ presses: Set<UIPress>) -> Set<UIPress> {
    let own: Set<UIPress> = presses.intersection(held)
    held.subtract(own)
    if !own.isEmpty { stage?.tell(own, isDown: false) }
    return presses.subtracting(own)
  }
}
