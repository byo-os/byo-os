import SwiftUI

struct SpokenName: ViewModifier {
  let name: String
  func body(content: Content) -> some View {
    if name.isEmpty { content } else { content.accessibilityLabel(Text(verbatim: name)) }
  }
}

struct Widget: View {
  @Environment(\.reading) var reading
  #if os(iOS)
    @ScaledMetric(relativeTo: .body) var textUnit: CGFloat = 1
  #else
    var textUnit: CGFloat { reading.scale }
  #endif
  @Environment(\.colorScheme) var scheme
  @EnvironmentObject var host: Host
  let n: Node
  var body: some View {
    if !n.hidden || host.isShown(n) {
      let measuring = host.measuring.contains(n.id)
      let placed = AnyView(control).modifier(SpokenName(name: n["aria-label"])).modifier(
        Place(n: n)
      ).modifier(MeasureWidth(node: n)).modifier(
        PopupAnchor(n: n)
      )
      .onGeometryChange(
        for: CGRect?.self,
        of: { proxy in
          measuring ? proxy.frame(in: .global) : nil
        },
        action: { frame in host.measured[n.id] = frame }
      )
      #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
        let measured = placed.modifier(FrameProbe(node: n))
      #else
        let measured = placed
      #endif
      if n["events"].contains("dragover") {
        measured.dropDestination(for: IncomingItem.self) { items, point in
          host.receiveDrop(items, at: point, on: n)
        }
      } else {
        measured
      }
    }
  }
  @ViewBuilder var control: some View {
    switch n.kind {
    case "document-title":
      VStack(spacing: 0) {
        Text(verbatim: n.documentName).font(reading.font(.headline)).lineLimit(1).truncationMode(
          .middle)
        if n.has("note") {
          Text(verbatim: n["note"]).font(reading.font(.caption)).foregroundStyle(.secondary)
        }
      }
    case "text":
      if host.needsProse(n) {
        Prose(node: n, unit: textUnit)
      } else {
        Text(verbatim: n.title).font(n.font(reading, unit: textUnit, files: host.faces))
          .multilineTextAlignment(
            n.classes.contains("text-center")
              ? .center : n.classes.contains("text-right") ? .trailing : .leading
          )
          .foregroundStyle(n.foreground(scheme, reading))
          .lineLimit(
            n.classes.contains("truncate") || n.classes.contains("whitespace-nowrap") ? 1 : nil
          )
          // What may be truncated gets an ellipsis instead of tiny letters.
          .minimumScaleFactor(n.classes.contains("truncate") ? 1 : 0.6)
      }
    case "icon":
      let side = max(1, n.number("size", 16))
      Group {
        switch n.iconChoice {
        case .symbol(let name):
          Image(systemName: name).resizable().scaledToFit()
            .foregroundStyle(n.has("accent") ? Color.accentColor : n.foreground(scheme, reading))
        case .emoji(let value):
          Text(verbatim: value).font(.system(size: side)).minimumScaleFactor(0.5)
        case nil:
          if n.children.isEmpty { Color.clear } else { Box(node: n) }
        }
      }.frame(width: side, height: side)
    case "button": ActionButton(n: n)
    case "text-field":
      if n.has("multiline") && !n.password { DocumentField(n: n) } else { Field(n: n) }
    case "switch", "checkbox":
      CheckControl(field: n) { Text(verbatim: n.title) }
    case "select", "segmented", "radio-group": Choices(n: n)
    case "stepper", "slider", "progress-bar": Numeric(n: n)
    case "share-bar": Shares(n: n)
    case "toolbar": InlineBar(n: n)
    case "toolbar-space": Spacer(minLength: n.has("flexible") ? 16 : 4)
    case "form-group":
      StandaloneGroup(group: n)
    case "form-row": FormRow(node: n)
    case "scroll-view": Scroller(n: n).modifier(PullRefresh(node: n))
    case "character-view": CharacterGrid(node: n)
    case "source-list", "list-view", "grid-view":
      CollectionView(n: n).modifier(PullRefresh(node: n))
    case "navigation-view": Split(n: n)
    case "tabs": PageTabs(n: n)
    case "tab-view": Tabs(n: n)
    case "menu", "menu-item": MenuItems(n: n)
    case "separator", "divider": Divider()
    case "file-browser", "file-view":
      if let session = host.directories[n.id] { FilesView(session: session).id(n.id) }
    case "annotation-view": Markup(n: n)
    case "image-picker": CropDialog(n: n)
    case "file-icon", "thumbnail", "file-preview", "image": Preview(n: n)
    case "media-view": Media(n: n)
    case "web-view":
      DocumentPage(n, host: host).id([
        n.id, n["url"], n["html"], String(n.has("untrusted")), String(n.has("remote-content")),
        String(n.has("private")),
      ])
    case "tty": Console(n: n)
    case "font-dialog", "font-view": FontChooser(n: n)
    case "font-well": FontWell(n: n)
    case "color-well": Swatch(n: n)
    case "color-dialog": ChooseColor(n: n)
    case "alert": EmptyView()  // Presented by the window.
    case "view", "layer":
      if let selected = host.bubbleSelection(n) {
        BubbleControl(node: n, selected: selected)
      } else if n.classes.contains("skin-row-sign") {
        Image(
          systemName: n.classes.contains("skin-row-sign-open") ? "chevron.down" : "chevron.forward"
        )
        .font(.caption.bold()).foregroundStyle(.secondary).accessibilityHidden(true)
      } else if !n.overflowAxis.isEmpty {
        Scroller(n: n).modifier(Interactions(n: n))
      } else if n.children.contains(where: { host.nodes[$0]?.kind == "tty" }) {
        Box(node: n)
      } else {
        Box(node: n).modifier(Interactions(n: n))
      }
    default: Box(node: n)
    }
  }
}

extension Host {
  // Some controllers compose a button out of a decorative back and a
  // custom label. Keep surfaces that track drags in the pointer adapter.
  func pressBubble(_ node: Node) {
    guard !node.has("disabled"), bubbleSelection(node) != nil else { return }
    event(node, "pointerdown", ["button": "0", "buttons": "1", "target": node.id])
  }
  func bubbleSelection(_ node: Node) -> Bool? {
    guard node.has("aria-label"), node.inputEvents == ["pointerdown"],
      let back = children(node).first(where: { $0.classes.contains("skin-bubble-back") }),
      back.classes.contains("pointer-events-none"), pointerSurface(node)
    else { return nil }
    return back.classes.contains("skin-bubble-selected")
  }
}

private struct BubbleControl: View {
  @EnvironmentObject var host: Host
  let node: Node
  let selected: Bool
  var body: some View {
    let button = Button {
      host.pressBubble(node)
    } label: {
      Box(node: node).frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
    }
    Group {
      if #available(iOS 26, macOS 26, *) {
        // Preserve the exact Taffy slot for custom content such as a
        // stroke-width preview, without adding a second set of insets.
        button.buttonStyle(.plain)
          .glassEffect(.regular.tint(selected ? Color.accentColor.opacity(0.4) : nil).interactive())
      } else if selected {
        button.buttonStyle(.borderedProminent)
      } else {
        button.buttonStyle(.bordered)
      }
    }
    .accessibilityLabel(Text(verbatim: node["aria-label"]))
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help(Text(verbatim: node["tooltip"]))
  }
}

struct ActionButton: View {
  #if os(macOS)
    /// Return presses the primary button of a sheet.
    private var sheetShortcut: KeyboardShortcut? {
      guard n["variant"] == "primary", let window = host.modalContent,
        window.kind == "app-window", window.has("sheet"), host.contains(window, n)
      else { return nil }
      return .defaultAction
    }
  #endif
  @Environment(\.reading) var reading
  @EnvironmentObject var host: Host
  let n: Node
  var buttonSymbol: String? {
    if let symbol = n.symbol { return symbol }
    guard inToolbar, let sf = n["icon"].split(separator: " ").first(where: { $0.hasPrefix("sf:") }),
      case .symbol(let symbol) = IconChoice.resolve(String(sf))
    else { return nil }
    return symbol
  }
  @ViewBuilder var label: some View {
    if let icon = buttonSymbol {
      Label(n.title, systemImage: icon).labelStyle(.iconOnly)
    } else if !n.children.isEmpty {
      Box(node: n)
    } else {
      Text(n.title).lineLimit(1).minimumScaleFactor(0.55)
    }
  }
  var inToolbar: Bool {
    guard let parent = host.nodes[n.parent ?? ""] else { return false }
    if parent.kind == "toolbar" { return true }
    return ["toolbar-item", "button-group"].contains(parent.kind)
      && host.nodes[parent.parent ?? ""]?.kind == "toolbar"
  }
  func styled(compact: Bool) -> some View {
    let menu = host.nodes[n["menu"]]
    let full = n.classes.contains("h-full")
    let button = Button(role: n["variant"] == "danger" ? .destructive : nil) {
      if n.has("toggles") { host.toggle(n["toggles"]) } else { host.control(n, 0) }
    } label: {
      label.font(
        reading.font(
          compact && n["size"] == "sm"
            ? .caption : n["size"] == "xl" ? .title : n["size"] == "lg" ? .title2 : .body
        )
      ).frame(
        maxWidth: n.classes.contains("w-full") || n["variant"] == "row" ? .infinity : nil,
        maxHeight: full || n["variant"] == "row" ? .infinity : nil
      ).contentShape(Rectangle())
        .padding(.horizontal, compact && n.classes.contains("p-0") ? -8 : 0)
    }
    return Group {
      if let menu {
        Menu {
          MenuItems(n: menu)
        } label: {
          label
        }
      } else if #available(macOS 26, iOS 26, *), n["variant"] == "bubble" {
        if n.has("primary") || n["variant"] == "primary" || n.tint != nil {
          button.buttonStyle(.glassProminent).tint(n.tint)
        } else {
          button.buttonStyle(.glass)
        }
      } else if inToolbar {
        #if os(iOS)
          if n.has("opens-menu") && n.children.isEmpty {
            MenuTrigger(host: host, node: n).fixedSize()
          } else {
            button.buttonStyle(.automatic)
          }
        #else
          button.buttonStyle(.automatic)
        #endif
      } else if n["variant"] == "row" {
        button.buttonStyle(.plain)
      } else if n["variant"] == "ghost" && !n.has("selected") && !n.has("pressed") {
        button.buttonStyle(.borderless).tint(n.tint)
      } else if n.has("primary") || n["variant"] == "primary" || n.tint != nil {
        button.buttonStyle(.borderedProminent).tint(n.tint)
      } else {
        button.buttonStyle(.bordered)
      }
    }
  }
  var body: some View {
    let full = n.classes.contains("h-full")
    let requested: ControlSize =
      n["size"] == "xl"
      ? .extraLarge : n["size"] == "lg" ? .large : n["size"] == "sm" ? .small : .regular
    Group {
      if full && n.classes.contains("w-full") {
        // Taffy already supplies both dimensions. Reduce the native insets
        // when the assigned cell is narrower than a standard touch target.
        GeometryReader { cell in
          let compact = cell.size.width < 44
          styled(compact: compact).controlSize(compact ? .mini : requested)
            .frame(width: cell.size.width, height: cell.size.height)
        }
      } else {
        styled(compact: false).controlSize(requested)
      }
    }
    #if os(macOS)
      .keyboardShortcut(sheetShortcut)
    #endif
    .accessibilityIdentifier(n.id)
    .help(n.spokenTitle).accessibilityLabel(Text(verbatim: n.spokenTitle))
    .accessibilityAddTraits(n.has("selected") ? .isSelected : [])

  }
}

extension Host {
  func choiceBinding(_ field: Node) -> Binding<String> {
    Binding {
      let value = field.property("value") as? String ?? field.live?.local ?? ""
      if field.kind == "segmented" || field.kind == "tabs",
        let choices = field.record["options"] as? [[String]],
        !choices.contains(where: { $0.first == value })
      {
        return choices.first?.first ?? ""
      }
      return value
    } set: { value in
      guard let current = self.nodes[field.id], current.kind == field.kind,
        !current.has("disabled"), let choices = current.record["options"] as? [[String]],
        choices.contains(where: { $0.first == value })
      else { return }
      if current.property("value") == nil { current.live?.local = value }
      self.control(current, 3, value)
    }
  }
}

struct Choices: View {
  @ViewBuilder private func optionLabel(_ title: String, icon: String) -> some View {
    switch icon.isEmpty ? nil : IconChoice.resolve(icon) {
    case .symbol(let system): Label(title, systemImage: system)
    case .emoji(let emoji):
      Label {
        Text(verbatim: title)
      } icon: {
        Text(verbatim: emoji)
      }
    case nil: Text(verbatim: title)
    }
  }
  @EnvironmentObject var host: Host
  @Environment(\.isInRow) private var isInRow
  let n: Node
  /// In rows, iOS shows the value in gray. Only menus on their own are tinted.
  /// A Form does that by itself for its own pickers, but not for our rows.
  private var tint: Color? {
    #if os(iOS)
      isInRow ? .secondary : nil
    #else
      nil
    #endif
  }
  var body: some View {
    let options = n.record["options"] as? [[String]] ?? []
    let names = n["icons"].components(separatedBy: "\n")
    let selection = host.choiceBinding(n)
    let value = selection.wrappedValue
    let hasValue = options.contains { $0[0] == value }
    let picker = Picker(n.title, selection: selection) {
      ForEach(options.indices, id: \.self) { index in
        let option = options[index]
        optionLabel(option[1], icon: names.indices.contains(index) ? names[index] : "").tag(
          option[0])
      }
    }.labelsHidden()
    let command = n.kind == "select" && !hasValue && n.has("placeholder")
    let fill = tint == nil && (n.classes.contains("w-full") || n["width"] == "100%")
    // Command menus may deliberately restore an empty value after every choice.
    let commands = ForEach(options.indices, id: \.self) { index in
      Button {
        selection.wrappedValue = options[index][0]
      } label: {
        optionLabel(options[index][1], icon: names.indices.contains(index) ? names[index] : "")
      }
    }
    if n.kind == "select" && fill {
      #if os(iOS)
        Menu {
          if command { commands } else { picker.pickerStyle(.inline) }
        } label: {
          HStack {
            if let index = options.firstIndex(where: { $0[0] == value }) {
              optionLabel(
                options[index][1], icon: names.indices.contains(index) ? names[index] : ""
              )
              .lineLimit(1).foregroundStyle(.primary)
            } else {
              Text(verbatim: n["placeholder"]).lineLimit(1).foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            Image(systemName: "chevron.up.chevron.down").font(.caption).accessibilityHidden(true)
          }.frame(maxWidth: .infinity).contentShape(Rectangle())
        }.menuIndicator(.hidden).buttonStyle(.bordered).disabled(options.isEmpty)
          .accessibilityIdentifier(n.id)
      #else
        FillChoice(node: n, options: options, icons: names, command: command, value: value) {
          selection.wrappedValue = $0
        }
      #endif
    } else if command {
      Menu {
        commands
      } label: {
        Text(verbatim: n["placeholder"]).lineLimit(1)
      }.disabled(options.isEmpty).tint(tint)
    } else if n.kind == "segmented" {
      ViewThatFits(in: .horizontal) {
        picker.pickerStyle(.segmented)
        picker.pickerStyle(.menu).lineLimit(1)
      }
    } else if n.kind == "radio-group" {
      #if os(macOS)
        picker.pickerStyle(.radioGroup)
      #else
        picker.pickerStyle(.inline)
      #endif
    } else {
      ViewThatFits(in: .horizontal) {
        picker.pickerStyle(.menu).fixedSize()
        picker.pickerStyle(.menu).lineLimit(1).minimumScaleFactor(0.85)
      }.tint(tint)
    }
  }
}

extension EnvironmentValues {
  @Entry var isInBar = false
  /// At the end of a row in a form, next to its label
  @Entry var isInRow = false
}

/// The bars of iOS already draw glass around what is in them.
private struct FieldBorder: ViewModifier {
  @Environment(\.isInBar) private var isInBar
  func body(content: Content) -> some View {
    if isInBar {
      content.textFieldStyle(.plain).padding(.horizontal, 8)
    } else {
      content.textFieldStyle(.roundedBorder)
    }
  }
}

struct Field: View {
  @EnvironmentObject var host: Host
  let n: Node
  @State private var draft: String
  init(n: Node) {
    self.n = n
    _draft = State(initialValue: n.initialText)
  }
  @FocusState var focus: Bool
  var body: some View {
    let value = Binding(
      get: { draft },
      set: {
        guard !n.readOnly else { return }
        draft = $0
        host.control(n, 2, $0)
      })
    Group {
      if n.password {
        SecureField(n["placeholder"], text: value)
      } else if #available(iOS 18, macOS 15, *) {
        SelectableField(n: n, text: value)
      } else {
        TextField(n["placeholder"], text: value)
      }
    }
    .modifier(FieldBorder())
    .submitLabel(n.submitKey)
    .autocorrectionDisabled(n.disablesSpelling)
    #if os(iOS)
      .keyboardType(n.inputKeyboard)
      .textInputAutocapitalization(n.noCapitals ? .never : nil)
    #endif
    .focused($focus)
    .onAppear {
      focus = n.has("autofocus") || host.focused == n.id
    }
    .onChange(of: n["value"]) { _, v in if v != draft { draft = v } }
    .onChange(of: host.focused) { _, id in if id == n.id { focus = true } }
    .onChange(of: focus) { _, on in
      if on {
        host.focused = n.id
      } else {
        if host.focused == n.id { host.focused = nil }
        if draft != n.initialText { host.control(n, 3, draft) }
        host.event(n, "blur")
      }
    }
    .onSubmit { host.control(n, 4, draft) }
  }
}

extension Node {
  var menuSection: String {
    if ["edit", "window", "help"].contains(self["standard"]) { return self["standard"] }
    // The system always has these two, and the protocol has no `standard` for
    // them, so there is only the title to go by.
    let name = title.lowercased()
    return ["file", "view"].contains(name) ? name : "actions"
  }
}

// CommandsBuilder has no dynamic ForEach. Keep excess headings and loose
// commands reachable together, in their original order.
struct MenuHeadings {
  var standalone: [Node] = []
  var actions: [Node] = []

  init(_ items: [Node]) {
    for item in items where item.menuSection == "actions" {
      if standalone.count < 6, !item.children.isEmpty, !item.title.isEmpty,
        item.title != "Actions",
        !standalone.contains(where: { $0.title == item.title })
      {
        standalone.append(item)
      } else {
        actions.append(item)
      }
    }
  }
}

struct MenuItems: View {
  @EnvironmentObject var host: Host
  let n: Node
  var subset: [Node]? = nil
  var sceneCommand = false

  func shortcut(_ item: Node) -> KeyboardShortcut? {
    #if os(iOS)
      // UIKit aborts when a scene command duplicates a responder shortcut
      // (e.g. copy:). Keep key equivalents on the window's action menu.
      guard !sceneCommand else { return nil }
    #else
      guard sceneCommand else { return nil }
    #endif
    if host.nodes[host.focused ?? ""]?.kind == "text-field",
      ["undo", "redo", "cut", "copy", "paste", "paste-plain", "delete", "select-all"].contains(
        item["standard"])
    {
      return nil
    }
    return item.shortcut
  }

  func activate(_ item: Node) {
    guard !item.has("disabled") else { return }
    host.showMenu = false
    if item["standard"] == "paste" { host.refreshClipboard() }
    host.control(item, 0)
  }

  @ViewBuilder func label(_ item: Node) -> some View {
    if let symbol = item.symbol {
      Label(item.title, systemImage: symbol)
    } else {
      Text(verbatim: item.title)
    }
  }

  var items: [Node] {
    let all = subset ?? host.children(n)
    #if os(iOS)
      // UIKit owns Close in the scene menu. Keep the document action
      // in the window's toolbar menu, including its shortcut.
      if sceneCommand {
        return all.filter { item in
          guard let key = item.shortcut else { return true }
          return key.key != "w" || key.modifiers != .command
        }
      }
    #endif
    return all
  }

  var body: some View {
    ForEach(items) { item in
      if item["type"] == "separator" {
        Divider()
      } else if !item.children.isEmpty {
        Menu {
          AnyView(MenuItems(n: item, sceneCommand: sceneCommand).environmentObject(host))
        } label: {
          label(item)
        }
        .disabled(item.has("disabled"))
      } else if item["type"] == "checkbox" || item["type"] == "radio" || item.has("checked") {
        Toggle(isOn: Binding(get: { item.has("checked") }, set: { _ in activate(item) })) {
          label(item)
        }.disabled(item.has("disabled")).keyboardShortcut(shortcut(item))
      } else {
        Button {
          activate(item)
        } label: {
          label(item)
        }
        .disabled(item.has("disabled")).keyboardShortcut(shortcut(item))
      }
    }
  }
}

#if os(macOS)
  // A menu picker in SwiftUI can keep its intrinsic width inside a wide
  // frame. Here the pop-up itself must fill Taffy's entire proposed cell.
  private struct FillChoice: NSViewRepresentable {
    let node: Node
    let options: [[String]]
    let icons: [String]
    let command: Bool
    let value: String
    let select: (String) -> Void
    @Environment(\.isEnabled) var enabled
    final class Coordinator: NSObject {
      var options: [[String]] = []
      var icons: [String] = []
      var placeholder: String?
      var select: ((String) -> Void)?
      @objc func choose(_ button: NSPopUpButton) {
        if let key = button.selectedItem?.representedObject as? String { select?(key) }
      }
    }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeNSView(context: Context) -> NSPopUpButton {
      let button = NSPopUpButton(frame: .zero, pullsDown: command)
      button.setContentHuggingPriority(.defaultLow, for: .horizontal)
      button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
      button.target = context.coordinator
      button.action = #selector(Coordinator.choose(_:))
      return button
    }
    func updateNSView(_ button: NSPopUpButton, context: Context) {
      let state = context.coordinator
      state.select = select
      button.identifier = NSUserInterfaceItemIdentifier(node.id)
      button.isEnabled = enabled && !options.isEmpty && !node.has("disabled")
      button.setAccessibilityLabel(node.spokenTitle.isEmpty ? nil : node.spokenTitle)
      let placeholder = command ? node["placeholder"] : nil
      if state.options != options || state.icons != icons || state.placeholder != placeholder {
        state.options = options
        state.icons = icons
        state.placeholder = placeholder
        button.pullsDown = command
        let menu = NSMenu()
        if let placeholder { menu.addItem(withTitle: placeholder, action: nil, keyEquivalent: "") }
        for (index, pair) in options.enumerated() {
          let item = menu.addItem(withTitle: pair[1], action: nil, keyEquivalent: "")
          item.representedObject = pair[0]
          if icons.indices.contains(index) {
            switch IconChoice.resolve(icons[index]) {
            case .symbol(let name):
              item.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
            case .emoji(let emoji): item.title = emoji + " " + pair[1]
            case nil: break
            }
          }
        }
        button.menu = menu
      }
      let index = command ? 0 : options.firstIndex(where: { $0[0] == value }) ?? -1
      if button.indexOfSelectedItem != index { button.selectItem(at: index) }
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSPopUpButton, context: Context)
      -> CGSize?
    {
      var size = nsView.intrinsicContentSize
      if let width = proposal.width, width.isFinite { size.width = width }
      return size
    }
  }
#endif
