import SwiftUI

extension Node {
  var documentName: String {
    title.isEmpty ? (self["path"] as NSString).lastPathComponent : title
  }

}

#if os(macOS)
  struct DesktopSizing: NSViewRepresentable {
    let host: Host
    let node: Node?
    let configured: CGSize?
    let document: Node?
    final class Anchor: NSView {
      weak var host: Host?
      var applied = ""
      var node: Node?
      var configured: CGSize?
      var document: Node?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        resize()
      }
      func resize() {
        guard let window else { return }
        host?.desktopWindow = window
        let path = document?["path"] ?? ""
        let url = path.hasPrefix("/") ? URL(fileURLWithPath: path) : nil
        if window.representedURL != url { window.representedURL = url }
        window.isDocumentEdited = document?.has("edited") ?? false
        window.subtitle = document?["note"] ?? ""
        if node?.has("fixed") == true { return }
        // Supply an initial content size while the controller is starting.
        // Otherwise an empty hosting view can collapse to zero before the
        // first window object arrives.
        let node = node ?? Node(["kind": "app-window", "id": ""])
        let chrome =
          window.styleMask.contains(.fullSizeContentView)
          ? max(0, window.frame.height - window.contentLayoutRect.height) : 0
        let signature = [
          node.id, node["width"], node["height"], node["min-width"], node["min-height"],
          node["max-width"], node["max-height"], String(Double(chrome)),
        ].joined(separator: "/")
        guard signature != applied else { return }
        let initial = applied.isEmpty
        applied = signature
        let screen = window.screen?.visibleFrame.size ?? NSSize(width: 1280, height: 800)
        let minimum = NSSize(
          width: min(screen.width, max(100, node.number("min-width", 200))),
          height: min(screen.height, chrome + max(80, node.number("min-height", 140))))
        let maximum = NSSize(
          width: node.number("max-width") > 0
            ? max(minimum.width, node.number("max-width")) : CGFloat.greatestFiniteMagnitude,
          height: node.number("max-height") > 0
            ? max(minimum.height, chrome + node.number("max-height"))
            : CGFloat.greatestFiniteMagnitude)
        if window.contentMaxSize != maximum { window.contentMaxSize = maximum }
        if window.contentMinSize != minimum { window.contentMinSize = minimum }
        // The user may already have resized this window before recovery.
        if host?.inheritedWindow === window { return }
        if !initial
          && (configured != nil || window.inLiveResize || window.styleMask.contains(.fullScreen))
        {
          return
        }
        let size = NSSize(
          width: max(minimum.width, min(maximum.width, screen.width, node.number("width", 850))),
          height: max(
            minimum.height, min(maximum.height, screen.height, chrome + node.number("height", 630)))
        )
        if window.contentView?.bounds.size != size { window.setContentSize(size) }
      }
    }
    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ anchor: Anchor, context: Context) {
      anchor.host = host
      anchor.node = node
      anchor.configured = configured
      anchor.document = document
      DispatchQueue.main.async { [weak anchor] in anchor?.resize() }
    }
  }
#endif

#if !SNAPSHOT
  struct ApplicationCommands: Commands {
    #if os(macOS)
      @ObservedObject var library: Library
    #endif
    @FocusedObject var host: Host?
    @FocusedValue(\.directoryFocus) var fileFocus
    @ViewBuilder func section(_ name: String) -> some View {
      if let browser = host?.browser {
        BrowserCommands(state: browser, section: name)
      } else if let host, let menu = host.menu {
        let sections = host.children(menu).filter { $0.menuSection == name }
        ForEach(sections) { title in
          MenuItems(n: title, sceneCommand: true).environmentObject(host).disabled(
            title.has("disabled"))
        }
      }
    }
    var body: some Commands {
      #if os(macOS)
        CommandGroup(replacing: .newItem) { section("file") }
      #else
        CommandGroup(after: .newItem) { section("file") }
      #endif
      if let files = fileFocus?.session {
        CommandGroup(replacing: .undoRedo) {
          FileEditMenu(session: files, history: files.operations, undoGroup: true)
        }
        CommandGroup(replacing: .pasteboard) {
          FileEditMenu(session: files, history: files.operations, undoGroup: false)
        }
      }
      CommandGroup(after: .pasteboard) { section("edit") }
      CommandGroup(after: .toolbar) { section("view") }
      CommandGroup(after: .windowArrangement) { section("window") }
      CommandGroup(before: .help) { section("help") }
      if let host, host.browser == nil, let menu = host.menu {
        AppMenuHeadings(host: host, menu: menu)
      }
    }
  }

  private struct AppMenuHeadings: Commands {
    @ObservedObject var host: Host
    let menu: Node

    @CommandsBuilder func heading(_ index: Int, in headings: MenuHeadings) -> some Commands {
      if headings.standalone.indices.contains(index) {
        let item = headings.standalone[index]
        CommandMenu(Text(verbatim: item.title)) {
          MenuItems(n: item, sceneCommand: true).environmentObject(host).disabled(
            item.has("disabled"))
        }
      }
    }

    var body: some Commands {
      let headings = MenuHeadings(host.children(menu))
      heading(0, in: headings)
      heading(1, in: headings)
      heading(2, in: headings)
      heading(3, in: headings)
      heading(4, in: headings)
      heading(5, in: headings)
      if !headings.actions.isEmpty {
        CommandMenu(MenuHeadings.overflow) {
          MenuItems(n: menu, subset: headings.actions, sceneCommand: true).environmentObject(host)
        }
      }
    }
  }

#endif
#if os(macOS) && !SNAPSHOT
  struct DesktopScene: View {
    @EnvironmentObject var library: Library
    @Environment(\.openWindow) var openWindow
    var body: some View {
      DesktopContent(host: library.current).id(ObjectIdentifier(library.current))
        .onAppear {
          library.showWindow = { [openWindow] in
            openWindow(id: "session", value: application ?? "")
          }
          if !library.launched, let application {
            library.launched = true
            if requestedCheck != nil { Task { await library.runCheck() } }
            // A document or an address that this was opened with comes right after.
            Task { @MainActor in
              let given = CommandLine.arguments.dropFirst().prefix { !$0.hasPrefix("-Apple") }
              if library.current.name.isEmpty, Library.opensApp {
                library.open(application, arguments: Array(given))
              }
            }
          }
          library.visibility(true)
        }
        .onOpenURL { library.receive($0) }
        .onDisappear { library.visibility(false) }
    }
  }

  private struct DesktopContent: View {
    @ObservedObject var host: Host
    var body: some View {
      let fixed = host.window?.has("fixed") == true
      Shell().environmentObject(host).focusedSceneObject(host)
        .frame(
          width: fixed ? host.window?.length("width") : nil,
          height: fixed ? host.window?.length("height") : nil
        )
        .background(
          DesktopSizing(
            host: host, node: host.window,
            configured: host.acknowledgedSizes[host.window?.id ?? ""],
            document: host.document)
        )
        .onReceive(
          NotificationCenter.default.publisher(for: NSWindow.didEnterFullScreenNotification)
        ) { note in
          if let window = note.object as? NSWindow, window === host.desktopWindow {
            host.fullScreen = true
          }
        }
        .onReceive(
          NotificationCenter.default.publisher(for: NSWindow.didExitFullScreenNotification)
        ) { note in
          if let window = note.object as? NSWindow, window === host.desktopWindow {
            host.fullScreen = false
          }
        }
    }
  }
#endif
