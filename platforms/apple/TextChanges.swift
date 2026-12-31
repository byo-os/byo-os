import SwiftUI

extension TextSession {
  #if os(macOS)
    func installHighlights(_ layout: NSTextLayoutManager) {
      let prior = layout.renderingAttributesValidator
      layout.renderingAttributesValidator = { [weak self] manager, fragment in
        prior?(manager, fragment)
        guard let self, !self.marked.isEmpty, let content = manager.textContentManager else {
          return
        }
        let start = content.documentRange.location
        let lo = content.offset(from: start, to: fragment.rangeInElement.location)
        let hi = content.offset(from: start, to: fragment.rangeInElement.endLocation)
        let color = NSColor.findHighlightColor
        for match in self.marked {
          if match.location >= hi { break }
          let a = max(lo, match.location)
          let b = min(hi, NSMaxRange(match))
          guard a < b, let lower = content.location(start, offsetBy: a),
            let upper = content.location(lower, offsetBy: b - a),
            let range = NSTextRange(location: lower, end: upper)
          else { continue }
          manager.addRenderingAttribute(.backgroundColor, value: color, for: range)
        }
      }
    }

  #endif
  // TextKit attributes for find results are display-only. They must never
  // end up on the pasteboard or in a saved rich text document.
  func highlight(_ ranges: [NSRange]) {
    guard let view else { return }
    #if os(macOS)
      let clearing = !marked.isEmpty
    #endif
    marked = ranges
    #if os(iOS)
      (view as? DocumentTextView)?.matches = ranges
    #else
      if let layout = view.textLayoutManager, let content = layout.textContentManager {
        if !installedValidator {
          installHighlights(layout)
          installedValidator = true
        }
        if clearing {
          layout.removeRenderingAttribute(.backgroundColor, for: content.documentRange)
        }
        layout.invalidateRenderingAttributes(for: content.documentRange)
      } else {
        let color = NSColor.findHighlightColor
        let layout = view.layoutManager
        guard let storage else { return }
        if clearing {
          layout?.removeTemporaryAttribute(
            .backgroundColor, forCharacterRange: NSRange(location: 0, length: storage.length))
        }
        for match in ranges {
          layout?.addTemporaryAttribute(.backgroundColor, value: color, forCharacterRange: match)
        }
      }
    #endif
  }

  func ranges(_ raw: String) -> [NSRange]? {
    guard let storage else { return nil }
    if raw.isEmpty { return [] }
    let offsets = Offsets(storage.string)
    var result = [NSRange]()
    for part in raw.split(separator: ",", omittingEmptySubsequences: false) {
      let ends = part.trimmingCharacters(in: .whitespacesAndNewlines).split(
        separator: "-", omittingEmptySubsequences: false)
      guard ends.count == 2, let a = Int(ends[0]), let b = Int(ends[1]), let r = offsets.range(a, b)
      else { return nil }
      result.append(r)
    }
    result.sort { $0.location < $1.location }
    for (left, right) in zip(result, result.dropFirst())
    where NSMaxRange(left) > right.location || left.location == right.location { return nil }
    return result
  }

  struct Edit {
    let range: NSRange
    let value: NSAttributedString
  }

  // Each transaction retains only the replaced fragments. The reverse
  // transaction uses offsets in the resulting UTF-16 string.
  func applyEdits(_ edits: [Edit], selecting next: NSRange, typing: Attributes) {
    guard let view, view.isEditable, let storage, !edits.isEmpty else { return }
    let prior = selection
    let priorTyping = view.typingAttributes
    var delta = 0
    var reverse = [Edit]()
    for edit in edits {
      guard NSMaxRange(edit.range) <= storage.length else { return }
      let range = NSRange(location: edit.range.location + delta, length: edit.value.length)
      reverse.append(Edit(range: range, value: storage.attributedSubstring(from: edit.range)))
      delta += edit.value.length - edit.range.length
    }
    let manager = view.undoManager ?? detachedUndo
    manager.registerUndo(withTarget: self) { [reverse] session in
      session.applyEdits(reverse, selecting: prior, typing: priorTyping)
    }
    applying = true
    if !marked.isEmpty { highlight([]) }
    storage.beginEditing()
    for edit in edits.reversed() { storage.replaceCharacters(in: edit.range, with: edit.value) }
    storage.endEditing()
    selection = next
    view.typingAttributes = typing
    applying = false
    changed()
    selectionChanged()
  }

  func replace(_ targets: [NSRange], with text: String) {
    guard let view, let storage, let first = targets.first else { return }
    let edits = targets.map { range in
      let attrs =
        range.length > 0
        ? storage.attributes(at: range.location, effectiveRange: nil) : view.typingAttributes
      return Edit(range: range, value: NSAttributedString(string: text, attributes: attrs))
    }
    let caret = NSRange(location: first.location + text.utf16.count, length: 0)
    applyEdits(edits, selecting: caret, typing: view.typingAttributes)
  }
}

#if os(iOS)
  // BYO owns the search UI, so UIKit has no active UIFindSession. Use
  // UITextInput's visual selection fragments, including bidi and wrapped
  // text. Keep highlights outside the attributed document and hit testing.
  final class DocumentTextView: UITextView {
    override func insertText(_ text: String) {
      if text == "\n", (delegate as? TextSession)?.submit() == true { return }
      super.insertText(text)
    }
    override var keyCommands: [UIKeyCommand]? {
      guard let session = delegate as? TextSession, session.node.has("submit") else {
        return super.keyCommands
      }
      let line = UIKeyCommand(input: "\r", modifierFlags: .shift, action: #selector(breakLine))
      line.wantsPriorityOverSystemBehavior = true
      return [line] + (super.keyCommands ?? [])
    }
    @objc private func breakLine() { super.insertText("\n") }
    override func copy(_ sender: Any?) {
      guard !isSecureTextEntry, let session = delegate as? TextSession else {
        super.copy(sender)
        return
      }
      session.withCopy { super.copy(sender) }
    }
    override func cut(_ sender: Any?) {
      guard !isSecureTextEntry, let session = delegate as? TextSession else {
        super.cut(sender)
        return
      }
      session.withCopy { super.cut(sender) }
    }
    var revealAfterLayout = false
    var unwrappedWidth: CGFloat?
    var needsWidth = false
    override var contentSize: CGSize {
      get { super.contentSize }
      set {
        var size = newValue
        if let width = unwrappedWidth { size.width = max(bounds.width, width) }
        super.contentSize = size
      }
    }
    var matches: [NSRange] = [] { didSet { invalidateMatches() } }
    private var previousBounds: CGRect?
    private var previousSelection: NSRange?
    private let found = CAShapeLayer()
    private let current = CAShapeLayer()
    func invalidateMatches() {
      previousBounds = nil
      setNeedsLayout()
    }
    override func didMoveToWindow() {
      super.didMoveToWindow()
      invalidateMatches()
    }
    override func layoutSubviews() {
      super.layoutSubviews()
      updateHorizontalExtent()
      guard !matches.isEmpty || found.superlayer != nil else { return }
      guard previousBounds != bounds || previousSelection != selectedRange else { return }
      previousBounds = bounds
      previousSelection = selectedRange
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      defer { CATransaction.commit() }
      guard !matches.isEmpty else {
        found.removeFromSuperlayer()
        current.removeFromSuperlayer()
        return
      }
      let results = UIBezierPath()
      let active = UIBezierPath()
      for match in matches {
        guard NSMaxRange(match) <= textStorage.length,
          let start = position(from: beginningOfDocument, offset: match.location),
          let end = position(from: start, offset: match.length),
          let range = textRange(from: start, to: end)
        else { continue }
        let path = match == selectedRange ? active : results
        for segment in selectionRects(for: range)
        where segment.rect.intersects(bounds) && !segment.rect.isEmpty {
          path.append(UIBezierPath(roundedRect: segment.rect, cornerRadius: 3))
        }
      }
      for (shape, path, opacity) in [(found, results, 0.28), (current, active, 0.6)] {
        shape.fillColor = UIColor.systemYellow.withAlphaComponent(opacity).cgColor
        shape.path = path.cgPath
        if shape.superlayer == nil { layer.addSublayer(shape) }
      }
    }
  }
#endif
