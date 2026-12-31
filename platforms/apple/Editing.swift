import SwiftUI

#if os(macOS)
  import AppKit
  typealias PlatformText = NSTextView
  typealias PlatformFont = NSFont
#else
  import UIKit
  typealias PlatformText = UITextView
  typealias PlatformFont = UIFont
#endif

// Protocol offsets count Unicode scalars. TextKit ranges count UTF-16 units.
func textRecords(_ raw: String) -> [(Int, Int, [String])] {
  raw.split(separator: ",").compactMap { item in
    let fields = item.split(whereSeparator: { $0.isWhitespace })
    guard let first = fields.first else { return nil }
    let pair = first.split(separator: "-", omittingEmptySubsequences: false)
    guard pair.count <= 2, let a = pair.first.flatMap({ Int($0) }), a >= 0, a < Int.max,
      let b = pair.count == 2 ? Int(pair[1]) : a + 1, b > a
    else { return nil }
    return (a, b, fields.dropFirst().map(String.init))
  }
}

struct Offsets {
  let units: [Int]
  init(_ text: String) {
    var result = [0]
    result.reserveCapacity(text.utf8.count + 1)
    for scalar in text.unicodeScalars { result.append(result.last! + scalar.utf16.count) }
    units = result
  }
  func scalar(_ offset: Int) -> Int {
    var low = 0
    var high = units.count - 1
    while low < high {
      let mid = (low + high) / 2
      if units[mid] < offset { low = mid + 1 } else { high = mid }
    }
    return low
  }
  func range(_ from: Int, _ to: Int) -> NSRange? {
    guard from >= 0, from <= to, to < units.count else { return nil }
    return NSRange(location: units[from], length: units[to] - units[from])
  }
}

private let block = NSAttributedString.Key("org.byo.paragraph")
private let inline = NSAttributedString.Key("org.byo.styles")

// A controller may send initial content just once. Native navigation can
// reconstruct the view without removing the underlying protocol object.
struct RichDraft {
  let source: [String]
  let value, spans, paragraphs: String
  var selection: NSRange
}

extension Node {
  var richSource: [String] {
    [initialText, self["spans"], self["paragraphs"], has("rich") ? "rich" : "plain"]
  }
}

@MainActor final class TextSession: NSObject {
  weak var view: PlatformText?
  weak var host: Host?
  var node: Node
  var contentChanged: ((Bool) -> Void)?
  var applying = false
  var previous: String?
  lazy var detachedUndo = UndoManager()
  var installedValidator = false
  var marked: [NSRange] = []
  init(_ n: Node) { node = n }
  var storage: NSTextStorage? { view?.textStorage }
  var selection: NSRange {
    get {
      #if os(macOS)
        view?.selectedRange() ?? NSRange()
      #else
        view?.selectedRange ?? NSRange()
      #endif
    }
    set {
      #if os(macOS)
        view?.setSelectedRange(newValue)
      #else
        view?.selectedRange = newValue
      #endif
      if !applying && (node.has("rich") || node.growingField) {
        host?.richDrafts[node.id]?.selection = newValue
      }
      view?.scrollRangeToVisible(newValue)
      #if os(iOS)
        (view as? DocumentTextView)?.revealCaret()
      #endif
    }
  }
  typealias Attributes = [NSAttributedString.Key: Any]
  func decorate(_ old: Attributes, _ styles: Set<String>, _ paragraph: String) -> Attributes {
    var attrs = old
    attrs[inline] = styles.sorted().joined(separator: " ")
    attrs[block] = paragraph
    let heading = paragraph.hasPrefix("heading-")
    let mono =
      paragraph == "code" || styles.contains("code") || node["text-class"].contains("font-mono")
    let size = node["text-class"].split(separator: " ").first(where: {
      $0.hasPrefix("text-[") && $0.hasSuffix("px]")
    }).flatMap { Double($0.dropFirst(6).dropLast(3)) }
    let base = max(1, min(512, size ?? PlatformFont.systemFontSize))
    let points =
      base * (paragraph == "heading-1" ? 1.65 : paragraph == "heading-2" ? 1.4 : heading ? 1.18 : 1)
    let weight: PlatformFont.Weight = heading || styles.contains("bold") ? .bold : .regular
    let family = node["font-family"].trimmingCharacters(in: CharacterSet(charactersIn: " \"'"))
    var font =
      PlatformFont(name: family, size: points)
      ?? (mono
        ? .monospacedSystemFont(ofSize: points, weight: weight)
        : .systemFont(ofSize: points, weight: weight))
    #if os(macOS)
      if styles.contains("italic") {
        font = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask)
      }
      attrs[.foregroundColor] = NSColor.textColor
    #else
      if styles.contains("italic"),
        let descriptor = font.fontDescriptor.withSymbolicTraits(
          font.fontDescriptor.symbolicTraits.union(.traitItalic))
      {
        font = UIFont(descriptor: descriptor, size: points)
      }
      attrs[.foregroundColor] = UIColor.label
    #endif
    attrs[.font] = font
    attrs[.underlineStyle] = styles.contains("underline") ? 1 : nil
    attrs[.strikethroughStyle] = styles.contains("strike") ? 1 : nil
    attrs[.link] = styles.first(where: { $0.hasPrefix("link=") }).map {
      String($0.dropFirst(5)).replacingOccurrences(of: "%2C", with: ",")
    }
    let layout = NSMutableParagraphStyle()
    if ["bullet", "number", "quote"].contains(paragraph) {
      layout.headIndent = 22
      layout.firstLineHeadIndent = 12
      if paragraph != "quote" {
        layout.textLists = [
          NSTextList(markerFormat: paragraph == "bullet" ? .disc : .decimal, options: 0)
        ]
      }
    }
    attrs[.paragraphStyle] = layout
    return attrs
  }
  func styles(_ attributes: Attributes) -> Set<String> {
    if let value = attributes[inline] as? String {
      return Set(value.split(separator: " ").map(String.init))
    }
    // RTF imports carry native attributes without the controller's span metadata.
    var flags = Set<String>()
    if let traits = (attributes[.font] as? PlatformFont)?.fontDescriptor.symbolicTraits {
      #if os(macOS)
        if traits.contains(.bold) { flags.insert("bold") }
        if traits.contains(.italic) { flags.insert("italic") }
      #else
        if traits.contains(.traitBold) { flags.insert("bold") }
        if traits.contains(.traitItalic) { flags.insert("italic") }
      #endif
    }
    if (attributes[.underlineStyle] as? NSNumber)?.intValue ?? 0 != 0 { flags.insert("underline") }
    if (attributes[.strikethroughStyle] as? NSNumber)?.intValue ?? 0 != 0 { flags.insert("strike") }
    if let link = (attributes[.link] as? URL)?.absoluteString ?? attributes[.link] as? String,
      !link.isEmpty, !link.contains(where: { $0.isWhitespace })
    {
      flags.insert("link=" + link.replacingOccurrences(of: ",", with: "%2C"))
    }
    return flags
  }
  func update(_ host: Host, _ n: Node, _ text: PlatformText) {
    view = text
    self.host = host
    // SwiftUI can measure a detached copy while a split pane is visible.
    if node.id != n.id { host.textSurfaces[node.id]?.remove(self) }
    if host.textSurfaces[n.id] == nil { host.textSurfaces[n.id] = .weakObjects() }
    host.textSurfaces[n.id]?.add(self)
    let changed =
      previous == nil || n["value"] != node["value"] || n["spans"] != node["spans"]
      || n["paragraphs"] != node["paragraphs"]
    let fontChanged =
      node["font-family"] != n["font-family"] || node["text-class"] != n["text-class"]
    node = n
    let spoken = n["aria-label"].isEmpty ? nil : n["aria-label"]
    #if os(macOS)
      text.setAccessibilityLabel(spoken)
    #else
      text.accessibilityLabel = spoken
    #endif
    text.isEditable = !n.readOnly && !n.has("disabled")
    if changed || fontChanged {
      applying = true
      defer { applying = false }
      if let draft = host.richDrafts[n.id], draft.source != n.richSource {
        host.richDrafts[n.id] = nil
      }
      let draft = host.richDrafts[n.id]
      let old = previous == nil ? draft?.selection ?? selection : selection
      let value = draft?.value ?? (changed ? n.initialText : storage?.string ?? "")
      let plain = decorate([:], [], "plain")
      let document = NSMutableAttributedString(string: value, attributes: plain)
      if n.has("rich") {
        let offsets = Offsets(value)
        let lines = (value as NSString).components(separatedBy: "\n")
        var start = 0
        let paragraphs = lines.map { line in
          defer { start += line.utf16.count + 1 }
          return NSRange(
            location: start, length: min(line.utf16.count + 1, document.length - start))
        }
        for (a, b, fields) in textRecords(draft?.paragraphs ?? n["paragraphs"])
        where a < b && a < lines.count {
          for i in a..<min(b, lines.count) {
            document.setAttributes(
              decorate([:], [], fields.first ?? "plain"), range: paragraphs[i])
          }
        }
        for (a, b, fields) in textRecords(draft?.spans ?? n["spans"]) {
          guard let range = offsets.range(a, b), range.length > 0 else { continue }
          document.enumerateAttributes(in: range) { attrs, sub, _ in
            document.setAttributes(
              decorate(attrs, Set(fields), attrs[block] as? String ?? "plain"), range: sub)
          }
        }
      }
      if !marked.isEmpty { highlight([]) }
      if previous != nil && changed && storage?.string != value {
        (view?.undoManager ?? detachedUndo).removeAllActions(withTarget: self)
      }
      storage?.setAttributedString(document)
      #if os(iOS)
        (text as? DocumentTextView)?.refreshLineWidth()
      #endif
      text.typingAttributes = plain
      previous = value
      if NSMaxRange(old) <= document.length { selection = old }
    }
    if host.focused == n.id || n.has("autofocus") && host.focused == nil {
      DispatchQueue.main.async { [weak text] in
        #if os(macOS)
          if let text, text.window?.firstResponder !== text {
            text.window?.makeFirstResponder(text)
          }
        #else
          if let text, !text.isFirstResponder { text.becomeFirstResponder() }
        #endif
      }
    }
  }
  func changed() {
    guard !applying, let storage else { return }
    previous = storage.string
    #if os(iOS)
      (view as? DocumentTextView)?.refreshLineWidth()
    #endif
    if node.growingField {
      #if os(macOS)
        view?.enclosingScrollView?.invalidateIntrinsicContentSize()
      #else
        view?.invalidateIntrinsicContentSize()
      #endif
    }
    contentChanged?(storage.length == 0)
    guard node.has("rich") else {
      if node.growingField && !node.password {
        host?.richDrafts[node.id] = RichDraft(
          source: node.richSource, value: storage.string, spans: "", paragraphs: "",
          selection: selection)
      }
      host?.control(node, 2, storage.string)
      return
    }
    let offsets = Offsets(storage.string)
    var spans = [String]()
    var paragraphs = [String]()
    let all = NSRange(location: 0, length: storage.length)
    storage.enumerateAttributes(in: all) { attrs, range, _ in
      let value = attrs[inline] as? String ?? styles(attrs).sorted().joined(separator: " ")
      if !value.isEmpty {
        spans.append(
          "\(offsets.scalar(range.location))-\(offsets.scalar(NSMaxRange(range))) \(value)")
      }
    }
    var position = 0
    for (i, line) in storage.string.components(separatedBy: "\n").enumerated() {
      defer { position += line.utf16.count + 1 }
      if position < storage.length,
        let value = storage.attribute(block, at: position, effectiveRange: nil) as? String,
        value != "plain"
      {
        paragraphs.append("\(i) \(value)")
      }
    }
    let draft = RichDraft(
      source: node.richSource, value: previous ?? "",
      spans: spans.joined(separator: ", "), paragraphs: paragraphs.joined(separator: ", "),
      selection: selection)
    host?.richDrafts[node.id] = draft
    host?.event(
      node, "input",
      [
        "value": draft.value, "spans": draft.spans, "paragraphs": draft.paragraphs,
      ])
  }
  func selectionChanged() {
    guard !applying, let storage, let view else { return }
    let range = selection
    if node.has("rich") || node.growingField, view.window != nil {
      host?.richDrafts[node.id]?.selection = range
    }
    if node["events"].contains("selection") {
      let offsets = Offsets(storage.string)
      let end = String(offsets.scalar(NSMaxRange(range)))
      host?.event(
        node, "selection",
        ["from": String(offsets.scalar(range.location)), "to": end, "caret": end])
    }
    if node["events"].contains("format") {
      let attrs =
        range.length > 0 && range.location < storage.length
        ? storage.attributes(at: range.location, effectiveRange: nil) : view.typingAttributes
      var fields: Object = ["paragraph": attrs[block] as? String ?? "plain"]
      for name in styles(attrs) {
        if name.hasPrefix("link=") {
          fields["link"] = String(name.dropFirst(5))
        } else {
          fields[name] = true
        }
      }
      host?.event(node, "format", fields)
    }
  }
  func command(_ kind: String, _ props: Object) {
    guard let storage, let view else { return }
    let range = selection
    switch kind {
    case "mark":
      if let matches = ranges(props["ranges"] as? String ?? "") { highlight(matches) }
    case "format":
      guard view.isEditable, node.has("rich") else { return }
      let first =
        range.length > 0 && range.location < storage.length
        ? storage.attributes(at: range.location, effectiveRange: nil) : view.typingAttributes
      let style = props["style"] as? String
      let on = style.map { !styles(first).contains($0) } ?? false
      let paragraph = props["paragraph"] as? String
      let target =
        paragraph == nil ? range : (storage.string as NSString).paragraphRange(for: range)
      func apply(_ attrs: Attributes) -> Attributes {
        var flags = styles(attrs)
        if let style { if on { flags.insert(style) } else { flags.remove(style) } }
        if let value = props["link"] as? String {
          flags = flags.filter { !$0.hasPrefix("link=") }
          if !value.isEmpty {
            flags.insert("link=" + value.replacingOccurrences(of: ",", with: "%2C"))
          }
        }
        let current = attrs[block] as? String ?? "plain"
        return decorate(attrs, flags, paragraph == current ? "plain" : paragraph ?? current)
      }
      if target.length > 0 {
        let formatted = NSMutableAttributedString(
          attributedString: storage.attributedSubstring(from: target))
        formatted.enumerateAttributes(in: NSRange(location: 0, length: formatted.length)) {
          attrs, sub, _ in
          formatted.setAttributes(apply(attrs), range: sub)
        }
        applyEdits([Edit(range: target, value: formatted)], selecting: range, typing: apply(first))
      } else {
        view.typingAttributes = apply(first)
        selectionChanged()
      }
    case "select":
      if props["by"] as? String == "all" {
        selection = NSRange(location: 0, length: storage.length)
      } else if let a = Int(props["from"] as? String ?? ""),
        let b = Int(props["to"] as? String ?? ""),
        let r = Offsets(storage.string).range(min(a, b), max(a, b))
      {
        selection = r
        if !marked.isEmpty { highlight(marked) }
      }
    case "replace", "insert":
      guard let text = props["text"] as? String else { return }
      if let raw = props["ranges"] as? String {
        if let targets = ranges(raw) { replace(targets, with: text) }
      } else {
        replace([range], with: text)
      }
    case "newline", "open":
      replace([range], with: "\n")
      if kind == "open", view.isEditable {
        selection = NSRange(location: range.location, length: 0)
      }
    case "undo": if view.isEditable { (view.undoManager ?? detachedUndo).undo() }
    case "redo": if view.isEditable { (view.undoManager ?? detachedUndo).redo() }
    case "cut": if view.isEditable { view.cut(nil) }
    case "copy": view.copy(nil)
    case "paste":
      guard view.isEditable else { return }
      if props["plain"] as? Bool == true {
        #if os(macOS)
          view.pasteAsPlainText(nil)
        #else
          if let text = UIPasteboard.general.string { replace([range], with: text) }
        #endif
      } else {
        view.paste(nil)
      }
    default: break
    }
  }
}

#if os(macOS)
  final class DocumentTextView: NSTextView {
    override func insertNewline(_ sender: Any?) {
      if NSApp.currentEvent?.modifierFlags.contains(.shift) != true,
        (delegate as? TextSession)?.submit() == true
      {
        return
      }
      super.insertNewline(sender)
    }
    override func insertTab(_ sender: Any?) {
      if let session = delegate as? TextSession, !session.node.has("tabs"), window != nil {
        window?.selectNextKeyView(self)
      } else {
        super.insertTab(sender)
      }
    }
    override func copy(_ sender: Any?) {
      guard let session = delegate as? TextSession else {
        super.copy(sender)
        return
      }
      session.withCopy { super.copy(sender) }
    }
    override func cut(_ sender: Any?) {
      guard let session = delegate as? TextSession else {
        super.cut(sender)
        return
      }
      session.withCopy { super.cut(sender) }
    }
  }
  extension TextSession: NSTextViewDelegate {
    func textDidChange(_ notification: Notification) { changed() }
    func textViewDidChangeSelection(_ notification: Notification) { selectionChanged() }
    func textDidBeginEditing(_ notification: Notification) {
      host?.focused = node.id
    }
    func textDidEndEditing(_ notification: Notification) { finish() }
  }
  struct TextSurface: NSViewRepresentable {
    let host: Host
    let n: Node
    let revision: Int
    let contentChanged: (Bool) -> Void
    func makeCoordinator() -> TextSession { TextSession(n) }
    func makeNSView(context: Context) -> NSScrollView {
      let scroll = DocumentTextView.scrollableTextView()
      let editor = scroll.documentView as! NSTextView
      editor.allowsUndo = true
      editor.isRichText = n.has("rich")
      editor.delegate = context.coordinator
      editor.textContainerInset = NSSize(width: 4, height: 6)
      editor.isAutomaticQuoteSubstitutionEnabled = n.has("rich")
      editor.isAutomaticDashSubstitutionEnabled = n.has("rich")
      return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
      let editor = scroll.documentView as! NSTextView
      if n["variant"] == "plain" && !n.growingField {
        editor.textContainerInset = NSSize(
          width: 16 - (editor.textContainer?.lineFragmentPadding ?? 0), height: 12)
      } else {
        editor.textContainerInset = NSSize(width: 4, height: 6)
      }
      (editor as? DocumentTextView)?.setWrapping(n["wrap"] != "off")
      editor.isContinuousSpellCheckingEnabled = !n.disablesSpelling
      editor.isAutomaticSpellingCorrectionEnabled = !n.disablesSpelling
      editor.isAutomaticQuoteSubstitutionEnabled = !n.disablesSpelling && n.has("rich")
      editor.isAutomaticDashSubstitutionEnabled = !n.disablesSpelling && n.has("rich")
      context.coordinator.contentChanged = contentChanged
      context.coordinator.update(host, n, editor)
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context)
      -> CGSize?
    {
      context.coordinator.fieldSize(proposal)
    }
  }
#else
  extension TextSession: UITextViewDelegate {
    func textViewDidChange(_ textView: UITextView) { changed() }
    func textViewDidChangeSelection(_ textView: UITextView) { selectionChanged() }
    func textViewDidBeginEditing(_ textView: UITextView) {
      host?.focused = node.id
    }
    func textViewDidEndEditing(_ textView: UITextView) { finish() }
  }
  struct TextSurface: UIViewRepresentable {
    let host: Host
    let n: Node
    let revision: Int
    let contentChanged: (Bool) -> Void
    func makeCoordinator() -> TextSession { TextSession(n) }
    func makeUIView(context: Context) -> UITextView {
      let editor = DocumentTextView()
      editor.delegate = context.coordinator
      editor.allowsEditingTextAttributes = n.has("rich")
      editor.adjustsFontForContentSizeCategory = true
      return editor
    }
    func updateUIView(_ view: UITextView, context: Context) {
      let document = n["variant"] == "plain" && !n.growingField
      let horizontal = document ? 16 - view.textContainer.lineFragmentPadding : 0
      let vertical: CGFloat = document ? 12 : 8
      let inset = UIEdgeInsets(top: vertical, left: horizontal, bottom: vertical, right: horizontal)
      if view.textContainerInset != inset { view.textContainerInset = inset }
      (view as? DocumentTextView)?.setWrapping(n["wrap"] != "off")
      view.keyboardType = n.inputKeyboard
      view.returnKeyType = n.returnKey
      view.autocapitalizationType = n.noCapitals ? .none : .sentences
      view.autocorrectionType = n.disablesSpelling ? .no : .default
      view.spellCheckingType = n.disablesSpelling ? .no : .default
      view.smartDashesType = n.disablesSpelling ? .no : .default
      view.smartQuotesType = n.disablesSpelling ? .no : .default
      context.coordinator.contentChanged = contentChanged
      context.coordinator.update(host, n, view)
    }
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize?
    {
      context.coordinator.fieldSize(proposal)
    }
  }
#endif
extension TextSession {
  func finish() {
    if host?.focused == node.id { host?.focused = nil }
    if node["events"].contains("change"), let storage { host?.control(node, 3, storage.string) }
    host?.event(node, "blur")
  }
}
