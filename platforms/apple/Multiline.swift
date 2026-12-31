import SwiftUI

extension Node {
  var disablesSpelling: Bool {
    password || self["spelling"] == "off" || !["", "text"].contains(self["purpose"])
  }
  var growingField: Bool { kind == "text-field" && has("multiline") && has("grow") }
  #if os(iOS)
    var inputKeyboard: UIKeyboardType {
      switch self["purpose"] {
      case "email": return .emailAddress
      case "url": return .URL
      case "digits", "numeric": return .numberPad
      case "decimal", "number": return .numbersAndPunctuation
      case "phone", "tel": return .phonePad
      default: return .default
      }
    }
    var noCapitals: Bool {
      self["capitals"] == "none" || password
        || ["url", "email", "terminal"].contains(self["purpose"])
    }
    var returnKey: UIReturnKeyType {
      switch self["enter"] {
      case "go": return .go
      case "send": return .send
      case "next": return .next
      case "search": return .search
      case "done": return .done
      case "return": return .default
      default: return has("submit") ? .done : .default
      }
    }
  #endif
}

extension TextSession {
  // Only submit fields hand an unmodified Return to the controller. Its
  // nearest key listener gets the field as target, just as for a physical key.
  var submitReceiver: Node? {
    var current: Node? = node
    var visited = Set<String>()
    while let item = current, visited.insert(item.id).inserted {
      if item.inputEvents.contains("keydown") { return item }
      current = item.parent.flatMap { host?.nodes[$0] }
    }
    return nil
  }

  func submit() -> Bool {
    guard node.has("submit"), let host, let view, view.isEditable, let storage else { return false }
    #if os(macOS)
      guard !view.hasMarkedText() else { return false }
    #else
      guard view.markedTextRange == nil else { return false }
    #endif
    if node.inputEvents.contains("change") {
      host.control(node, 4, storage.string)
    } else if let receiver = submitReceiver {
      let key = AppleKey(.return, characters: "", modifiers: [])
      host.event(receiver, "keydown", key.properties(target: node.id, up: false, repeated: false))
    } else {
      return false
    }
    return true
  }

  // Report intrinsic height to SwiftUI and Taffy. Once a maximum is reached
  // the underlying scroll view continues to follow the insertion point.
  func fieldSize(_ proposal: ProposedViewSize) -> CGSize? {
    guard let width = proposal.width, width.isFinite, width > 0,
      let view, let storage
    else { return nil }
    if let height = proposal.height, height.isFinite {
      return CGSize(width: width, height: height)
    }
    let font =
      view.typingAttributes[.font] as? PlatformFont
      ?? PlatformFont.systemFont(ofSize: PlatformFont.systemFontSize)
    #if os(macOS)
      let horizontal =
        2 * (view.textContainerInset.width + (view.textContainer?.lineFragmentPadding ?? 0))
      let vertical = 2 * view.textContainerInset.height
      let line = NSLayoutManager().defaultLineHeight(for: font)
    #else
      let horizontal =
        view.textContainerInset.left + view.textContainerInset.right + 2
        * view.textContainer.lineFragmentPadding
      let vertical = view.textContainerInset.top + view.textContainerInset.bottom
      let line = font.lineHeight
    #endif
    var height = line * max(1, min(1000, node.number("rows", 4))) + vertical
    let limit = node.units("max-h") ?? CGFloat.greatestFiniteMagnitude
    if node.growingField && storage.length > 0 {
      let content = NSMutableAttributedString(attributedString: storage)
      if storage.string.hasSuffix("\n") {
        content.append(NSAttributedString(string: "\u{200b}", attributes: [.font: font]))
      }
      let bounds = content.boundingRect(
        with: CGSize(width: max(1, width - horizontal), height: limit),
        options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
      height = max(height, bounds.height + vertical)
    }
    return CGSize(width: width, height: min(limit, ceil(height)))
  }
}

struct DocumentField: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var revision = 0
  @State private var empty: Bool?
  /// Where the text begins, see TextSurface
  private var placeholderInset: CGSize {
    let document = n["variant"] == "plain" && !n.growingField
    #if os(iOS)
      return document ? CGSize(width: 16, height: 12) : CGSize(width: 5, height: 8)
    #else
      return document ? CGSize(width: 16, height: 12) : CGSize(width: 9, height: 6)
    #endif
  }
  var body: some View {
    TextSurface(host: host, n: n, revision: revision) { isEmpty in
      if n.growingField { revision &+= 1 }
      if !n["placeholder"].isEmpty { empty = isEmpty }
    }
    .overlay(alignment: .topLeading) {
      if !n["placeholder"].isEmpty
        && (empty ?? (host.richDrafts[n.id]?.value ?? n.initialText).isEmpty)
      {
        Text(verbatim: n["placeholder"]).foregroundStyle(.tertiary)
          .padding(.horizontal, placeholderInset.width)
          .padding(.vertical, placeholderInset.height).allowsHitTesting(false)
          .accessibilityHidden(true)
      }
    }
    .onChange(of: n.initialText) { _, _ in empty = nil }
  }
}
