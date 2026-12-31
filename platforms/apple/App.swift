import SwiftUI

#if !SNAPSHOT
  @main
  struct BYO: App {
    #if os(macOS)
      @StateObject var library = Library()
      @Environment(\.openWindow) var openWindow
      init() {
        if ProcessInfo.processInfo.environment["BYO_WINDOWS_TEST"] == "1"
          || ProcessInfo.processInfo.environment["BYO_DOCUMENT_TEST"] == "1"
        {
          Task { @MainActor in
            let activity = ProcessInfo.processInfo.beginActivity(
              options: .userInitiatedAllowingIdleSystemSleep,
              reason: "Native window integration tests")
            defer { ProcessInfo.processInfo.endActivity(activity) }
            // The document suite opens and exercises several controllers sequentially.
            let attempts =
              ProcessInfo.processInfo.environment["BYO_DOCUMENT_TEST"] == "1" ? 450 : 100
            for _ in 0..<attempts {
              try? await Task.sleep(for: .milliseconds(200))
              for window in NSApp.windows where window.isVisible { window.displayIfNeeded() }
            }
            print(
              "Window test timed out",
              NSApp.windows.map { ($0.title, $0.isVisible, $0.isKeyWindow) })
            exit(1)
          }
        }
      }
    #else
      init() {
        if let assets = resources.resourceURL?.appendingPathComponent("Assets") {
          setenv("BYO_ASSETS", assets.path, 1)
          setenv(
            "XDG_DATA_DIRS",
            assets.deletingLastPathComponent().appendingPathComponent("Share").path, 1)
        }
      }
    #endif
    var body: some Scene {
      #if os(macOS)
        desktop
      #else
        mobile
      #endif
    }
    #if os(macOS)
      var desktop: some Scene {
        WindowGroup(id: "session", for: String.self) { $key in
          DesktopScene(key: $key).environmentObject(library).modifier(SceneAppearance())
        } defaultValue: {
          ""
        }
        .defaultSize(width: 850, height: 630)
        .windowResizability(.contentSize)
        .commands { ApplicationCommands(library: library) }
        // SwiftUI can suppress the default scene when positional arguments
        // are present. Route those requests before any window has appeared.
        .onChange(of: CommandLine.arguments, initial: true) { _, args in
          guard let app = args.dropFirst().first, !app.hasPrefix("-") else { return }
          Task { @MainActor in openWindow(id: "session", value: apps[app] == nil ? "" : app) }
        }
      }
    #else
      var mobile: some Scene {
        WindowGroup(id: "mobile", for: MobileRequest.self) { $request in
          MobileScene(request: request).modifier(SceneAppearance())
        }.commands { ApplicationCommands() }
      }
    #endif
  }

#endif
@MainActor final class Library: ObservableObject {
  @Published var current = Host()
  var launched = false
  #if os(iOS)
    weak var sceneWindow: UIWindow?
    var createWindow: ((String) -> Void)?
    var closeWindow: (() -> Void)?
    let captureEditor = ScreenshotEditor()
    @Published var screenshot: UIImage?
    private var pendingCapture: Task<Void, Never>?
    func capture(_ source: String, from caller: Host, delay: Int) {
      guard source != caller.name, apps[source] != nil, owner(of: source) == nil else { return }
      pendingCapture?.cancel()
      captureEditor.reset()
      screenshot = nil
      open(source)
      let expected = current
      pendingCapture = Task { @MainActor [weak self] in
        do { try await Task.sleep(for: .seconds(delay)) } catch { return }
        // Never capture another app if the user switched away during the countdown.
        guard let self, self.current === expected, let window = self.sceneWindow,
          window.isKeyWindow, window.windowScene?.activationState == .foregroundActive
        else { return }
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
          window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        self.screenshot = image
        self.current = caller
        self.publishWindows()
      }
    }
    func cancelCapture() {
      pendingCapture?.cancel()
      pendingCapture = nil
    }
  #endif
  #if os(macOS)
    var showWindow: ((String) -> Void)?
    private(set) var visible: Set<String> = []
    func attach(_ key: String) -> Host {
      if let session = running[key] { return session }
      let parts = key.split(separator: ":", maxSplits: 1).map(String.init)
      open(parts.first ?? "", arguments: Array(parts.dropFirst()), present: false)
      return current
    }
    func visibility(_ key: String, shown: Bool) {
      if shown { visible.insert(key) } else { visible.remove(key) }
      publishWindows()
    }
    func focus(_ session: Host) {
      guard current !== session else { return }
      current = session
      publishWindows()
    }
    @Published private var running: [String: Host] = [:]
    #if !SNAPSHOT
      private var restarts: [String: [TimeInterval]] = [:]
      private func replace(_ old: Host, draft: Data) -> Bool {
        guard let key = running.first(where: { $0.value === old })?.key else { return false }
        let now = ProcessInfo.processInfo.systemUptime
        let recent = (restarts[key] ?? []).filter { now - $0 < 60 }
        guard recent.count < 3 else { return false }
        restarts[key] = recent + [now]
        let next = Host()
        next.files = old.files
        next.inheritedWindow = old.desktopWindow
        next.fullScreen = old.fullScreen
        bind(next)
        running[key] = next
        if current === old { current = next }
        // Keep the installed site's identity, never repeat a document import.
        let identity = old.name == "web-app" ? [String(key.dropFirst("web-app:".count))] : []
        next.start(old.name, arguments: identity, recovery: draft)
        publishWindows()
        return true
      }
    #endif
  #else
    private var running: [String: Host] { MobileSessions.shared.running }
  #endif
  func controller(named key: String) -> Host? { running[key] }
  private func publishWindows() {
    #if os(macOS)
      let windows = showWindow == nil ? running : running.filter { visible.contains($0.key) }
    #else
      let windows = running
    #endif
    for controller in running.values {
      controller.publishApplications(windows, active: current.name)
    }
  }
  private func bind(_ session: Host) {
    #if os(iOS)
      session.owner = self
    #endif
    #if os(macOS) && !SNAPSHOT
      session.recover = { [weak self, weak session] draft in
        guard let self, let session else { return false }
        return self.replace(session, draft: draft)
      }
    #endif
    session.launch = { [weak self] name in self?.open(name) }
    session.openFile = { [weak self] url, name in self?.openDocument(url, with: name) ?? false }
  }
  func open(_ app: String, document: URL? = nil, arguments: [String] = [], present: Bool = true) {
    #if os(iOS)
      cancelCapture()
    #endif
    guard app.isEmpty || apps[app] != nil else { return }
    let key = app == "web-app" && !arguments.isEmpty ? app + ":" + arguments[0] : app
    #if os(iOS)
      if let owner = owner(of: key), owner !== self {
        if let document { owner.open(app, document: document, arguments: arguments) }
        activate(owner)
        return
      }
    #endif
    defer {
      #if os(macOS)
        if present { showWindow?(key) }
      #endif
      publishWindows()
    }
    if app.isEmpty {
      current = Host()
      return
    }
    if let existing = running[key] {
      bind(existing)
      current = existing
      if let document {
        if let browser = existing.browser {
          browser.openFile(document)
          return
        }
        existing.files.allowed.insert(document)
        existing.send(["event": "open", "id": "main", "props": ["paths": document.path]])
      }
      return
    }
    let session = Host()
    bind(session)
    #if os(iOS)
      MobileSessions.shared.running[key] = session
    #else
      running[key] = session
    #endif
    current = session
    if let document { session.files.allowed.insert(document) }
    session.start(app, arguments: document.map { [$0.path] } ?? arguments)
  }
}
private struct ChildWindow: View {
  @EnvironmentObject private var host: Host
  let node: Node
  var body: some View {
    let window = host.nodes[node.id] ?? node
    let chrome = SheetChrome(window, host: host)
    #if os(iOS)
      NavigationStack {
        Widget(n: window).modifier(Keyboard())
          .environment(\.sheetChrome, chrome)
          .navigationTitle(chrome?.heading.title ?? window.title).navigationBarTitleDisplayMode(
            .inline
          )
          .toolbar {
            ToolbarItem(placement: .cancellationAction) {
              if let chrome {
                Button(chrome.cancel.title, systemImage: "xmark", role: .cancel) {
                  chrome.press(chrome.cancel, host: host)
                }
                .accessibilityIdentifier(chrome.cancel.id)
                .disabled(chrome.cancel.has("disabled")).keyboardShortcut(.cancelAction)
              } else {
                Button("Close", systemImage: "xmark") { host.event(window, "close") }
                  .keyboardShortcut(.cancelAction)
              }
            }
            if let chrome {
              ToolbarItem(placement: .confirmationAction) {
                Button(chrome.accept.title) { chrome.press(chrome.accept, host: host) }
                  .accessibilityIdentifier(chrome.accept.id)
                  .disabled(chrome.accept.has("disabled")).keyboardShortcut(.defaultAction)
              }
            }
          }
      }
      .interactiveDismissDisabled(chrome?.cancel.has("disabled") == true)
    #else
      VStack(spacing: 0) {
        if chrome == nil {
          HStack {
            Text(window.title).font(.headline).lineLimit(1)
            Spacer()
            Button("Close") { host.event(window, "close") }.keyboardShortcut(.cancelAction)
          }.padding(8)
        }
        Widget(n: window).modifier(Keyboard()).environment(\.sheetChrome, chrome)
      }
      .frame(
        minWidth: node.number("min-width", 300), idealWidth: node.number("width", 480),
        minHeight: node.number("min-height", 200), idealHeight: node.number("height", 320)
      )
      .interactiveDismissDisabled()
    #endif
  }
}

struct Shell: View {
  @EnvironmentObject var library: Library
  @EnvironmentObject var host: Host
  @Environment(\.horizontalSizeClass) var sizeClass
  @Environment(\.scenePhase) var phase
  @Environment(\.colorScheme) var scheme
  @Environment(\.displayScale) var scale
  @Environment(\.supportsMultipleWindows) var multiple
  @State var query = ""
  @State private var importing = false
  var base: some View {
    VStack(spacing: 0) {
      if let error = host.documentError ?? (host.issue.isEmpty ? nil : host.issue) {
        HStack {
          Text(error).foregroundStyle(.red)
          Button("Dismiss") {
            if host.documentError != nil { host.documentError = nil } else { host.issue = "" }
          }
        }.padding(8)
      }
      if host.name.isEmpty {
        launcher
      } else {
        WindowChrome { workspace }.safeAreaInset(edge: .bottom, spacing: 0) { SpeechBar() }
          .background {
            if let sampler = host.pixelSampler {
              PixelPresentation(host: host, sampler: sampler)
            }
          }
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    #if os(macOS)
      .background {
        if let dialog = host.roots.reversed().compactMap({ host.nodes[$0] }).first(where: {
          $0.floatingFont && !$0.hidden
        }) {
          FloatingFont(n: dialog).id(dialog.id)
        }
      }
    #endif
    .onChange(of: phase, initial: true) { _, value in
      #if os(iOS)
        if value != .active { library.cancelCapture() }
      #endif
      if value != .active { host.pixelSampler?.stop() }
      if host.name == "camera" { cameraVisibility(value == .active) }
    }
    .onDisappear {
      host.pixelSampler?.stop()
      if host.name == "camera" { cameraVisibility(false) }
    }
    .onChange(of: scheme, initial: true) { _, value in
      // A root layer is over the system window background. Tell observers
      // which label contrast that surface needs, including after a theme change.
      if let channel = host.channel {
        channel.sceneScheme = value
        NativeAppearance.shared.publish(channel)
      }
      let names = value == .dark ? "light" : "dark"
      host.channel?.write(
        Data(
          "\u{1b}_B+desktop-picture host:background names=\(names) @appearance host:look color-scheme=\(value == .dark ? "dark":"light")\n\u{1b}\\"
            .utf8))
    }
  }
  var alerts: some View {
    base.sheet(isPresented: $host.showNotices) { NoticeHistory(host: host) }.modifier(PopupLayer())
      .modifier(PanelLayer())
      .modifier(ColorPresentation())
      .task(id: host.activeAlert?.alertKey) { await host.showAlert() }
      .onDisappear { host.closeAlert() }
      .sheet(
        item: Binding(
          get: { host.modalContent },
          set: { item in
            if item == nil, let child = host.modalContent, child.kind == "app-window" {
              host.event(child, "close")
            }
          })
      ) { item in
        if let live = host.nodes[item.id], live.kind == "app-window" {
          ChildWindow(node: live)
        } else if let live = host.nodes[item.id], live.kind == "image-picker" {
          CropDialog(n: live).id(live.id).interactiveDismissDisabled()
        } else if let live = host.nodes[item.id] {
          VStack {
            if live.kind != "color-dialog"
              && !(live.kind == "font-dialog" && live.has("modal"))
            {
              HStack {
                Text(live.title).font(.headline)
                Spacer()
                Button("Close") { host.event(live, "close") }.keyboardShortcut(.cancelAction)
              }.padding(8)
            }
            Widget(n: live)
          }.frame(minWidth: 300, minHeight: 200).interactiveDismissDisabled()
        }
      }
  }
  var body: some View {
    let customize = Binding<Bool>(
      get: { host.customize != nil }, set: { visible in if !visible { host.customize = nil } })
    return alerts.sheet(item: $host.signaturePad) { pad in SignatureSheet(pad: pad).id(pad.id) }
      .sheet(
        isPresented: customize
      ) {
        if let bar = host.nodes[host.customize ?? ""] {
          VStack {
            Text("Customize Toolbar").font(.headline)
            List(bar.children, id: \.self) { id in
              if let node = host.nodes[id], !node.title.isEmpty {
                Toggle(
                  node.title,
                  isOn: Binding(get: { host.isShown(node) }, set: { host.setShown(node, $0) }))
              }
            }
            Button("Done") { host.customize = nil }
          }.padding().frame(minWidth: 300, minHeight: 350)
        }
      }
  }
  var launcher: some View {
    NavigationStack {
      List(
        applicationsByTitle.filter {
          query.isEmpty || $0.localizedCaseInsensitiveContains(query)
            || applicationTitle($0).localizedCaseInsensitiveContains(query)
        }, id: \.self
      ) { name in
        Button {
          library.open(name)
        } label: {
          Label(
            applicationTitle(name),
            systemImage: catalog[name]?["Symbol"] ?? "app"
          ).frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }.buttonStyle(.plain).padding(5)
          #if os(iOS)
            .contextMenu {
              if multiple {
                Button("Open in New Window", systemImage: "plus.rectangle.on.rectangle") {
                  library.separate(name)
                }
              }
            }
          #endif
      }.navigationTitle("BYO/OS").searchable(text: $query)
        .toolbar {
          Button("Open Document", systemImage: "folder") { importing = true }
            .keyboardShortcut("o")
        }
        .fileImporter(
          isPresented: $importing, allowedContentTypes: Handlers.contentTypes,
          allowsMultipleSelection: true
        ) { result in
          do { for url in try result.get() { library.receiveDocument(url) } } catch {
            host.issue = error.localizedDescription
          }
        }
    }
  }
  @ViewBuilder var workspace: some View {
    if let sites = host.sites {
      SiteChooser(catalog: sites)
    } else if let browser = host.browser {
      WebPage(state: browser)
    } else if host.captureMode != nil {
      Capture()
    } else if let window = host.window {
      GeometryReader { proxy in
        let size = proxy.size
        Widget(n: window).frame(width: size.width, height: size.height)
          .overlay(alignment: .topTrailing) {
            #if os(iOS)
              if sizeClass == .compact || host.toolbarSplit == nil { NoticeBanner(host: host) }
            #else
              NoticeBanner(host: host)
            #endif
          }
          .onChange(
            of: [
              size.width, size.height, scale, sizeClass == .compact ? 1 : 0,
              host.fullScreen ? 1 : 0,
            ],
            initial: true
          ) { _, _ in
            if size.width > 0 && size.height > 0 {
              #if os(iOS)
                // Fixed windows use the protocol's full-screen touch layout when
                // UIKit owns the scene size. Resizable windows follow the size class.
                host.phone = sizeClass == .compact || window.has("fixed")
              #endif
              host.shellSize = nil
              host.refreshDisplays()
              #if os(macOS)
                // A fixed window reports its requested dimensions. Reporting
                // intermediate toolbar layouts makes the controller echo each
                // smaller height as a new resize request.
                let configured =
                  window.has("fixed")
                  ? CGSize(
                    width: window.number("width", size.width),
                    height: window.number("height", size.height))
                  : size
                host.reportSize(configured, for: window.id)
                let mode = "floating"
                let device = "desktop"
              #else
                let configured = size
                let mode = "maximized"
                let device = host.phone ? "phone" : "tablet"
              #endif
              host.event(
                window, "configure",
                [
                  "width": String(Int(configured.width)), "height": String(Int(configured.height)),
                  "mode": host.fullScreen ? "fullscreen" : mode, "device": device,
                ])
            }
          }
          .modifier(Keyboard())
      }.id(window.id)
    } else {
      let roots = host.roots.compactMap { host.nodes[$0] }.filter {
        ["view", "layer", "window"].contains($0.kind) && !$0.hidden
      }
      if roots.isEmpty {
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        GeometryReader { geo in
          ZStack(alignment: .topLeading) {
            ForEach(roots) { node in
              Widget(n: node).frame(
                width: geo.size.width, height: geo.size.height, alignment: .topLeading
              ).zIndex(node.number("order"))
            }
          }.onChange(of: [geo.size.width, geo.size.height, scale], initial: true) { _, _ in
            host.shellSize = geo.size
            host.refreshDisplays()
          }
          .modifier(Keyboard())
        }
      }
    }
  }
}

extension Host {
  func isShown(_ n: Node) -> Bool {
    sessionDefaults?.object(forKey: "toolbar.\(name).\(n.id)") as? Bool ?? !n.hidden
  }
  func setShown(_ n: Node, _ value: Bool) {
    sessionDefaults?.set(value, forKey: "toolbar.\(name).\(n.id)")
    objectWillChange.send()
  }
}
