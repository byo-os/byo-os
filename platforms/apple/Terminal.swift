import SwiftUI

private func ink(_ rgb: Int) -> Color {
  Color(
    .sRGB, red: Double(rgb >> 16 & 255) / 255, green: Double(rgb >> 8 & 255) / 255,
    blue: Double(rgb & 255) / 255)
}

struct TerminalFrame {
  struct Run {
    let x, y, count, fg, bg, flags: Int
    let text: String
    init?(_ values: [Any]) {
      guard values.count == 7, let numbers = Array(values.prefix(6)) as? [Int],
        let string = values[6] as? String
      else { return nil }
      (x, y, count, fg, bg, flags, text) = (
        numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5], string
      )
    }
  }
  let runs: [Run]
  let cursor: [Int]
  let background: Int
  init(_ result: Object) {
    runs = (result["runs"] as? [[Any]] ?? []).compactMap(Run.init)
    cursor = result["cursor"] as? [Int] ?? []
    background = result["background"] as? Int ?? 0
  }
  var plain: String {
    var result = ""
    var row = 0
    var column = 0
    for run in runs {
      if run.y > row {
        result += String(repeating: "\n", count: run.y - row)
        row = run.y
        column = 0
      }
      result += String(repeating: " ", count: max(0, run.x - column)) + run.text
      column = run.x + run.count
    }
    return result
  }
}

extension Host {
  func terminalRequest(_ id: String, _ op: String, _ props: Object = [:]) -> Object {
    var request = props
    request["tty"] = id
    request["op"] = op
    guard let data = channel?.exchange(Data(json(request).utf8), feed: false),
      let fields = try? JSONSerialization.jsonObject(with: data) as? Object
    else { return [:] }
    return fields
  }

  func updateTerminal(_ n: Node, _ operation: String, _ props: Object) {
    let answer = terminalRequest(n.id, operation, props)
    if n.has("interactive") {
      for item in answer["events"] as? [[Any]] ?? [] {
        if item.count == 2, let name = item[0] as? String, let fields = item[1] as? Object {
          event(n, name, fields)
        }
      }
    }
    // Process every write in order but coalesce bursts into one display pass.
    guard terminalPending.insert(n.id).inserted else { return }
    Task { @MainActor [weak self] in
      try? await Task.sleep(for: .milliseconds(12))
      guard let self else { return }
      self.terminalPending.remove(n.id)
      guard self.nodes[n.id]?.kind == "tty" else { return }
      self.terminal[n.id] = TerminalFrame(self.terminalRequest(n.id, "frame"))
    }
  }

  func ttyInput(_ n: Node, _ kind: String, _ fields: Object = [:]) {
    guard let parent = nodes[n.parent ?? ""] else { return }
    event(parent, kind, fields)
  }
}

#if os(macOS)
  private typealias ConsoleFont = NSFont
#else
  private typealias ConsoleFont = UIFont
#endif

struct Console: View {
  @EnvironmentObject var host: Host
  let n: Node
  private var font: ConsoleFont {
    let size = min(48, max(6, n.number("font-size", 14)))
    let family = n["font-family"].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
    if !family.isEmpty, let font = ConsoleFont(name: family, size: size) { return font }
    return .monospacedSystemFont(ofSize: size, weight: .regular)
  }
  var body: some View {
    let face = font
    let measure = ("M" as NSString).size(withAttributes: [.font: face])
    let w = max(1, measure.width)
    let h = max(1, ceil(measure.height))
    let frame = host.terminal[n.id] ?? TerminalFrame([:])
    GeometryReader { geo in
      let cols = min(512, max(2, Int(geo.size.width / w)))
      let rows = min(256, max(1, Int(geo.size.height / h)))
      let history = n["scrollback"].isEmpty ? "10000" : n["scrollback"]
      ZStack(alignment: .topLeading) {
        Canvas { context, size in
          context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(ink(frame.background)))
          for run in frame.runs {
            let box = CGRect(
              x: CGFloat(run.x) * w, y: CGFloat(run.y) * h, width: CGFloat(run.count) * w, height: h
            )
            if run.bg != frame.background || run.flags & 32 != 0 {
              context.fill(
                Path(box), with: .color(run.flags & 32 != 0 ? .accentColor : ink(run.bg)))
            }
            let label = Text(verbatim: run.text).font(Font(face)).bold(run.flags & 1 != 0)
              .italic(run.flags & 2 != 0).underline(run.flags & 4 != 0).strikethrough(
                run.flags & 8 != 0
              )
              .foregroundColor(ink(run.fg).opacity(run.flags & 16 != 0 ? 0.65 : 1))
            context.draw(label, at: CGPoint(x: box.minX, y: box.midY), anchor: .leading)
          }
          if frame.cursor.count == 3 && frame.cursor[2] != 0 && n["caret"] != "none" {
            let shape = n["caret"] == "outline" ? 4 : frame.cursor[2]
            var rect = CGRect(
              x: CGFloat(frame.cursor[0]) * w, y: CGFloat(frame.cursor[1]) * h, width: w, height: h)
            if shape == 2 { rect.size.width = 2 }
            if shape == 3 {
              rect.origin.y = rect.maxY - 2
              rect.size.height = 2
            }
            if shape == 4 {
              context.stroke(
                Path(rect.insetBy(dx: 0.5, dy: 0.5)), with: .color(.white), lineWidth: 1)
            } else {
              context.blendMode = .difference
              context.fill(Path(rect), with: .color(.white))
            }
          }
        }.accessibilityLabel(Text(verbatim: frame.plain))
        ConsoleInput(host: host, n: n, cell: CGSize(width: w, height: h))
      }
      .clipped()
      .onChange(
        of: [String(cols), String(rows), String(Double(w)), String(Double(h)), history],
        initial: true
      ) { _, _ in
        host.updateTerminal(
          n, "grid",
          [
            "cols": String(cols), "rows": String(rows), "history": history,
            "width": String(Int(w.rounded())), "height": String(Int(h)),
          ])
        host.event(
          n, "grid",
          [
            "cols": String(cols), "rows": String(rows), "cell-width": String(Double(w)),
            "cell-height": String(Double(h)),
          ])
      }
    }
  }
}

@MainActor private struct Endpoint {
  weak var host: Host?
  let n: Node
  let cell: CGSize
  // The backing text view contains only a temporary composition. Position
  // system candidate windows at the VT cursor instead of its empty origin.
  func caret(in bounds: CGRect) -> CGRect? {
    guard let cursor = host?.terminal[n.id]?.cursor, cursor.count == 3,
      bounds.width >= cell.width, bounds.height >= cell.height
    else { return nil }
    return CGRect(
      x: max(0, min(bounds.width - cell.width, CGFloat(cursor[0]) * cell.width)),
      y: max(0, min(bounds.height - cell.height, CGFloat(cursor[1]) * cell.height)),
      width: cell.width, height: cell.height)
  }
  func send(_ event: String, _ fields: Object = [:]) { host?.ttyInput(n, event, fields) }
  func composition(_ text: String) {
    send("composition", ["text": text])
  }
  func text(_ string: String) {
    if !string.isEmpty { send("textinput", ["text": string]) }
  }
  func key(
    _ value: String, shift: Bool = false, ctrl: Bool = false, alt: Bool = false, meta: Bool = false
  ) {
    if meta && value.lowercased() == "v" { host?.refreshClipboard() }
    var fields: Object = ["key": value]
    for (name, down) in [("shift", shift), ("ctrl", ctrl), ("alt", alt), ("meta", meta)] where down
    {
      fields["mod-" + name] = true
    }
    send("keydown", fields)
  }
  func pointer(
    _ kind: String, _ point: CGPoint, button: Int = 0, delta: CGFloat = 0, shift: Bool = false
  ) {
    let padding = n.parent.flatMap { host?.nodes[$0]?.units("p") } ?? 0
    var fields: Object = [
      "button": String(button), "x": String(Double(point.x + padding)),
      "y": String(Double(point.y + padding)), "delta-y": String(Double(delta)),
    ]
    if shift { fields["mod-shift"] = true }
    send(kind, fields)
  }
}

#if os(macOS)
  private struct ConsoleInput: NSViewRepresentable {
    let host: Host
    let n: Node
    let cell: CGSize
    final class Input: NSTextView {
      var targetTTY: Endpoint?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        DispatchQueue.main.async { [weak self] in
          guard let self, !self.isHiddenOrHasHiddenAncestor else { return }
          self.window?.makeFirstResponder(self)
        }
      }
      override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { targetTTY?.send("focus") }
        return ok
      }
      override func resignFirstResponder() -> Bool {
        targetTTY?.send("blur")
        return super.resignFirstResponder()
      }
      // NSTextView owns the input method session. The controller draws its
      // preedit overlay, and only the final text goes into the terminal.
      private var updatingMark = false
      override func draw(_ dirtyRect: NSRect) {}
      override func firstRect(
        forCharacterRange range: NSRange, actualRange: NSRangePointer?
      ) -> NSRect {
        guard let window, let rect = targetTTY?.caret(in: bounds) else {
          return super.firstRect(forCharacterRange: range, actualRange: actualRange)
        }
        actualRange?.pointee = NSIntersectionRange(
          range, NSRange(location: 0, length: string.utf16.count))
        return window.convertToScreen(convert(rect, to: nil))
      }
      override func setMarkedText(
        _ value: Any, selectedRange: NSRange, replacementRange: NSRange
      ) {
        updatingMark = true
        super.setMarkedText(value, selectedRange: selectedRange, replacementRange: replacementRange)
        updatingMark = false
        targetTTY?.composition(string)
      }
      // AppKit may call insertText or unmarkText again while clearing its
      // backing store. Only the outer input method action can commit bytes.
      private var clearingMark = false
      private func clearMark() {
        clearingMark = true
        defer { clearingMark = false }
        if hasMarkedText() { super.unmarkText() }
        if !string.isEmpty { string = "" }
      }
      override func unmarkText() {
        if clearingMark { return }
        guard !updatingMark, hasMarkedText() else {
          super.unmarkText()
          return
        }
        let value = string
        clearMark()
        if value.isEmpty { targetTTY?.composition("") } else { targetTTY?.text(value) }
      }
      override func insertText(_ value: Any, replacementRange: NSRange) {
        if clearingMark { return }
        if updatingMark {
          super.insertText(value, replacementRange: replacementRange)
          return
        }
        let text = (value as? NSAttributedString)?.string ?? value as? String ?? ""
        clearMark()
        if text.isEmpty { targetTTY?.composition("") } else { targetTTY?.text(text) }
      }
      override func keyDown(with event: NSEvent) {
        if hasMarkedText() {
          super.keyDown(with: event)
          return
        }
        let special: [UInt16: String] = [
          36: "Enter", 76: "Enter", 48: "Tab", 51: "Backspace", 53: "Escape", 117: "Delete",
          123: "ArrowLeft", 124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp", 115: "Home",
          119: "End", 116: "PageUp", 121: "PageDown", 122: "F1", 120: "F2", 99: "F3", 118: "F4",
          96: "F5", 97: "F6", 98: "F7", 100: "F8", 101: "F9", 109: "F10", 103: "F11", 111: "F12",
        ]
        let flags = event.modifierFlags
        if special[event.keyCode] != nil || flags.contains(.control) || flags.contains(.command) {
          targetTTY?.key(
            special[event.keyCode] ?? event.charactersIgnoringModifiers ?? "",
            shift: flags.contains(.shift), ctrl: flags.contains(.control),
            alt: flags.contains(.option), meta: flags.contains(.command))
        } else {
          interpretKeyEvents([event])
        }
      }
      override func copy(_ sender: Any?) { targetTTY?.key("c", meta: true) }
      override func paste(_ sender: Any?) { targetTTY?.key("v", meta: true) }
      override func selectAll(_ sender: Any?) { targetTTY?.key("a", meta: true) }
      func pointer(_ kind: String, _ event: NSEvent) {
        targetTTY?.pointer(
          kind, convert(event.locationInWindow, from: nil),
          button: event.buttonNumber == 1 ? 2 : event.buttonNumber == 2 ? 1 : 0,
          delta: event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : 20),
          shift: event.modifierFlags.contains(.shift))
      }
      override func scrollWheel(with event: NSEvent) { pointer("scroll", event) }
      override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        pointer("pointerdown", event)
      }
      override func mouseDragged(with event: NSEvent) { pointer("pointermove", event) }
      override func mouseUp(with event: NSEvent) { pointer("pointerup", event) }
      override func rightMouseDown(with event: NSEvent) { pointer("pointerdown", event) }
      override func rightMouseUp(with event: NSEvent) { pointer("pointerup", event) }
    }
    func makeNSView(context: Context) -> Input {
      let input = Input(frame: .zero)
      // Marking a short string must not shrink the hit target to one line.
      // SwiftUI owns the size of the entire terminal input surface.
      input.isVerticallyResizable = false
      input.isHorizontallyResizable = false
      input.drawsBackground = false
      input.isRichText = false
      input.insertionPointColor = .clear
      input.isAutomaticQuoteSubstitutionEnabled = false
      input.isAutomaticDashSubstitutionEnabled = false
      input.isAutomaticSpellingCorrectionEnabled = false
      input.isContinuousSpellCheckingEnabled = false
      input.allowsUndo = false
      input.targetTTY = Endpoint(host: host, n: n, cell: cell)
      return input
    }
    func updateNSView(_ view: Input, context: Context) {
      view.targetTTY = Endpoint(host: host, n: n, cell: cell)
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: Input, context: Context) -> CGSize? {
      proposal.replacingUnspecifiedDimensions()
    }
  }
#else
  private struct ConsoleInput: UIViewRepresentable {
    let host: Host
    let n: Node
    let cell: CGSize
    final class Input: UITextView {
      var targetTTY: Endpoint?
      override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { targetTTY?.send("focus") }
        return ok
      }
      override func resignFirstResponder() -> Bool {
        targetTTY?.send("blur")
        return super.resignFirstResponder()
      }
      private var updatingMark = false
      override func caretRect(for position: UITextPosition) -> CGRect {
        targetTTY?.caret(in: bounds) ?? super.caretRect(for: position)
      }
      override func firstRect(for range: UITextRange) -> CGRect {
        targetTTY?.caret(in: bounds) ?? super.firstRect(for: range)
      }
      override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        updatingMark = true
        super.setMarkedText(markedText, selectedRange: selectedRange)
        updatingMark = false
        targetTTY?.composition(markedText ?? "")
      }
      override func unmarkText() {
        let commit = !updatingMark && markedTextRange != nil
        super.unmarkText()
        if commit {
          let value = text ?? ""
          text = ""
          if value.isEmpty { targetTTY?.composition("") } else { targetTTY?.text(value) }
        }
      }
      override func insertText(_ text: String) {
        if updatingMark {
          super.insertText(text)
          return
        }
        if markedTextRange != nil { super.unmarkText() }
        if !self.text.isEmpty { self.text = "" }
        if text.isEmpty {
          targetTTY?.composition("")
        } else if text == "\n" {
          targetTTY?.composition("")
          targetTTY?.key("Enter")
        } else {
          targetTTY?.text(text)
        }
      }
      override func deleteBackward() {
        if markedTextRange != nil {
          super.deleteBackward()
          targetTTY?.composition(text ?? "")
        } else {
          targetTTY?.key("Backspace")
        }
      }
      override var hasText: Bool { true }
      override func paste(_ sender: Any?) { targetTTY?.key("v", meta: true) }
      override func copy(_ sender: Any?) { targetTTY?.key("c", meta: true) }
      override func selectAll(_ sender: Any?) { targetTTY?.key("a", meta: true) }
      override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        guard markedTextRange == nil else {
          super.pressesBegan(presses, with: event)
          return
        }
        let remaining = presses.filter { press in
          guard let key = press.key else { return true }
          return !handleKey(key.keyCode, key.charactersIgnoringModifiers, key.modifierFlags)
        }
        if !remaining.isEmpty { super.pressesBegan(remaining, with: event) }
      }
      func handleKey(_ code: UIKeyboardHIDUsage, _ characters: String, _ flags: UIKeyModifierFlags)
        -> Bool
      {
        let names: [UIKeyboardHIDUsage: String] = [
          .keyboardEscape: "Escape", .keyboardLeftArrow: "ArrowLeft",
          .keyboardRightArrow: "ArrowRight", .keyboardUpArrow: "ArrowUp",
          .keyboardDownArrow: "ArrowDown", .keyboardTab: "Tab", .keyboardHome: "Home",
          .keyboardEnd: "End", .keyboardPageUp: "PageUp", .keyboardPageDown: "PageDown",
          .keyboardDeleteForward: "Delete", .keyboardInsert: "Insert",
          .keyboardReturnOrEnter: "Enter", .keypadEnter: "Enter",
          .keyboardDeleteOrBackspace: "Backspace",
        ]
        let function =
          (UIKeyboardHIDUsage.keyboardF1.rawValue...UIKeyboardHIDUsage.keyboardF12.rawValue)
        let fn =
          function.contains(code.rawValue)
          ? "F" + String(code.rawValue - function.lowerBound + 1) : nil
        if let name = names[code] ?? fn
          ?? (flags.contains(.control) && !characters.isEmpty ? characters : nil)
        {
          targetTTY?.key(
            name, shift: flags.contains(.shift), ctrl: flags.contains(.control),
            alt: flags.contains(.alternate), meta: flags.contains(.command))
          return true
        }
        return false
      }
      @objc func pan(_ sender: UIPanGestureRecognizer) {
        let delta = sender.translation(in: self).y
        targetTTY?.pointer("scroll", sender.location(in: self), delta: delta)
        sender.setTranslation(.zero, in: self)
      }
      @objc func tap(_ sender: UITapGestureRecognizer) {
        _ = becomeFirstResponder()
        let at = sender.location(in: self)
        targetTTY?.pointer("pointerdown", at)
        targetTTY?.pointer("pointerup", at)
      }
    }
    func makeUIView(context: Context) -> Input {
      let view = Input()
      view.targetTTY = Endpoint(host: host, n: n, cell: cell)
      view.backgroundColor = .clear
      view.tintColor = .clear
      view.textColor = .clear
      view.isScrollEnabled = false
      view.autocorrectionType = .no
      view.spellCheckingType = .no
      view.smartDashesType = .no
      view.smartQuotesType = .no
      view.autocapitalizationType = .none
      view.addGestureRecognizer(
        UIPanGestureRecognizer(target: view, action: #selector(Input.pan(_:))))
      view.addGestureRecognizer(
        UITapGestureRecognizer(target: view, action: #selector(Input.tap(_:))))
      return view
    }
    func updateUIView(_ view: Input, context: Context) {
      view.targetTTY = Endpoint(host: host, n: n, cell: cell)
    }
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Input, context: Context) -> CGSize? {
      proposal.replacingUnspecifiedDimensions()
    }
  }
#endif

#if os(macOS) || targetEnvironment(simulator)
  #if os(macOS)
    typealias InputRoot = NSView
    typealias InputText = NSTextView
  #else
    typealias InputRoot = UIView
    typealias InputText = UITextView
  #endif
  @MainActor func terminalInput(in view: InputRoot?, for id: String) -> InputText? {
    guard let view else { return nil }
    if let input = view as? ConsoleInput.Input, input.targetTTY?.n.id == id { return input }
    for child in view.subviews {
      if let input = terminalInput(in: child, for: id) { return input }
    }
    return nil
  }
#endif

#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  @MainActor extension Library {
    func checkTerminalKeys() async -> String? {
      let fm = FileManager.default
      let folder = fm.temporaryDirectory.appendingPathComponent(
        UUID().uuidString, isDirectory: true)
      let urls = ["Ada's #1.txt", "$price & space.txt"].map { folder.appendingPathComponent($0) }
      func transfer<T: Transferable>(_ value: T) async throws -> IncomingItem {
        let provider = NSItemProvider()
        provider.register(value)
        return try await withCheckedThrowingContinuation { continuation in
          _ = provider.loadTransferable(type: IncomingItem.self) { result in
            continuation.resume(with: result)
          }
        }
      }
      let selection: IncomingItem
      let plain: IncomingItem
      defer { try? fm.removeItem(at: folder) }
      do {
        try fm.createDirectory(at: folder, withIntermediateDirectories: false)
        for url in urls { try Data().write(to: url) }
        selection = try await transfer(FileDrag(urls: urls))
        guard case .selection(let dragged) = selection, dragged.urls == urls,
          dragged.local?.count == 2
        else { return "lost native multi-file selection" }
        plain = try await transfer("plain 42")
        guard case .text("plain 42") = plain else { return "lost native drag text" }
        let external = try await transfer(urls[0])
        guard case .selection(let single) = external, single.urls == [urls[0]],
          single.local == nil
        else { return "native external file URL" }
      } catch { return "terminal drag setup \(error)" }
      let expected =
        urls.map { "'" + $0.path.replacingOccurrences(of: "'", with: "'\\''") + "'" }.joined(
          separator: " ") + " "
      let script = #"""
        printf '\033[1;32mBYO terminal\033[0m\n\033[36mUnicode\033[0m  café 界\n\n'
        IFS= read -r keys
        # Specify UTF-8 bytes explicitly. Process arguments can arrive in decomposed form.
        if [ "$keys" = "$(printf '\347\225\214\303\251\033[15~\033[1;5D\033[Z')" ]; then
          printf '\nKeys accepted\n'
        else
          printf '\nKeys differ\n'
          printf '%s' "$keys" | od -An -tx1
        fi
        IFS= read -r files
        IFS= read -r text
        if [ "$files" = "$1" ] && [ "$text" = 'plain 42' ]; then
          printf '\nDrops accepted\n'
        else
          printf '\nDrops differ\n'
        fi
        printf 'Input  '; read -r line; printf '\033[33mReceived\033[0m  %s\n' "$line"; read -r done
        """#
      open("terminal", arguments: ["-e", "/bin/sh", "-c", script, "sh", expected])
      let session = current
      func wait(_ test: () -> Bool) async -> Bool {
        for _ in 0..<150 {
          if test() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      func root() -> InputRoot? {
        #if os(macOS)
          session.desktopWindow?.contentView
        #else
          session.presenter()?.view.window
        #endif
      }
      guard await wait({ session.terminal.values.contains { $0.plain.contains("BYO terminal") } }),
        let tty = session.nodes.values.first(where: { $0.kind == "tty" }),
        await wait({ terminalInput(in: root(), for: tty.id) != nil }),
        let input = terminalInput(in: root(), for: tty.id) as? ConsoleInput.Input
      else { return "terminal startup " + session.issue }
      let suffix = tty.id.dropFirst(3)
      func draft() -> String { session.nodes["pretext" + suffix]?["content"] ?? "" }
      func screen() -> String { session.terminal[tty.id]?.plain ?? "" }
      let none = NSRange(location: NSNotFound, length: 0)
      func mark(_ value: String) {
        let range = NSRange(location: value.utf16.count, length: 0)
        #if os(macOS)
          input.setMarkedText(value, selectedRange: range, replacementRange: none)
        #else
          input.setMarkedText(value, selectedRange: range)
        #endif
      }
      #if os(macOS)
        guard input.window?.makeFirstResponder(input) == true else { return "Mac terminal focus" }
      #else
        guard input.becomeFirstResponder() else { return "terminal focus" }
      #endif
      mark("cancel")
      guard await wait({ draft() == "cancel" }) else { return "terminal first mark " + draft() }
      mark("")
      guard await wait({ draft().isEmpty }) else { return "terminal cancellation" }
      mark("ka")
      mark("kai")
      guard await wait({ draft() == "kai" }), !screen().contains("kai") else {
        return "terminal replacement " + draft()
      }
      #if os(macOS)
        guard let window = input.window else { return "missing terminal window" }
        let rect = input.firstRect(forCharacterRange: input.markedRange(), actualRange: nil)
        let anchor = input.convert(window.convertFromScreen(rect), from: nil)
      #else
        guard let range = input.markedTextRange else { return "missing UIKit mark" }
        let anchor = input.firstRect(for: range)
      #endif
      guard anchor.minY >= anchor.height, anchor.height > 0, input.bounds.intersects(anchor) else {
        return "terminal candidate position " + String(describing: anchor)
          + " bounds=\(input.bounds) cell=\(String(describing: input.targetTTY?.cell))"
          + " cursor=\(session.terminal[tty.id]?.cursor ?? [])"
      }
      #if os(macOS)
        input.insertText("界", replacementRange: none)
      #else
        input.insertText("界")
      #endif
      mark("é")
      guard await wait({ draft() == "é" }) else { return "terminal second mark " + draft() }
      input.unmarkText()
      guard await wait({ draft().isEmpty }) else { return "terminal commit " + draft() }
      #if os(macOS)
        let keys: [(UInt16, NSEvent.ModifierFlags)] = [
          (96, []), (123, .control), (48, .shift), (36, []),
        ]
        for (code, flags) in keys {
          guard
            let event = NSEvent.keyEvent(
              with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
              windowNumber: input.window?.windowNumber ?? 0, context: nil, characters: "",
              charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)
          else { return "terminal key fixture" }
          input.keyDown(with: event)
        }
      #else
        guard input.handleKey(.keyboardF5, "", []),
          input.handleKey(.keyboardLeftArrow, "", .control),
          input.handleKey(.keyboardTab, "", .shift), input.handleKey(.keyboardReturnOrEnter, "", [])
        else { return "terminal HID mapping" }
      #endif
      guard await wait({ screen().contains("Keys accepted") || screen().contains("Keys differ") }),
        screen().contains("Keys accepted")
      else { return "terminal bytes " + screen() }
      guard let term = session.nodes[tty.parent ?? ""],
        session.receiveDrop([selection], at: .zero, on: term),
        let id = session.files.drops.keys.first,
        session.dropReply(id, types: "text/uri-list")["error"] != nil,
        await wait({ session.files.drops.isEmpty })
      else { return "terminal file negotiation" }
      session.ttyInput(tty, "keydown", ["key": "Enter"])
      guard session.receiveDrop([plain], at: .zero, on: term),
        await wait({ session.files.drops.isEmpty })
      else { return "terminal text negotiation" }
      session.ttyInput(tty, "keydown", ["key": "Enter"])
      guard
        await wait({ screen().contains("Drops accepted") || screen().contains("Drops differ") }),
        screen().contains("Drops accepted"),
        session.dropReply(id, types: "text/uri-list")["error"] != nil
      else { return "terminal drag data " + screen() }
      return nil
    }
  }
#endif
