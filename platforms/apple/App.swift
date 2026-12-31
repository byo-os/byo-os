import SwiftUI

#if !SNAPSHOT
  /// The executable of each bundle only calls this.
  @_cdecl("byo_main") public func byoMain() {
    MainActor.assumeIsolated { HostedApp.main() }
  }

  struct HostedApp: App {
    @StateObject private var library = Library()
    init() {
      signal(SIGPIPE, SIG_IGN)
      if let folder = resources.resourceURL {
        Faces.register(folder.appendingPathComponent("Assets/fonts"))
        setenv("BYO_ASSETS", folder.appendingPathComponent("Assets").path, 1)
        #if os(iOS)
          setenv("XDG_DATA_DIRS", folder.appendingPathComponent("Share").path, 1)
        #endif
      }
      #if os(iOS)
        shareFolders()
      #endif
    }
    #if os(iOS)
      /// Apps that the same people sign can have a folder in common, so that
      /// Calendar and Reminders have the same calendars, as on a Mac.
      private func shareFolders() {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "BYOGroup") as? String,
          let folder = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: group)
        else { return }
        for (key, path) in [
          ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state"),
        ] {
          setenv(key, folder.appendingPathComponent(path).path, 0)
        }
      }
    #endif
    var body: some Scene {
      #if os(macOS)
        WindowGroup(id: "session", for: String.self) { _ in
          DesktopScene().environmentObject(library).modifier(SceneAppearance())
        } defaultValue: {
          application ?? ""
        }
        .defaultSize(width: 850, height: 630)
        .windowResizability(.contentSize)
        .commands { ApplicationCommands(library: library) }
      #else
        WindowGroup {
          MobileScene(library: library).modifier(SceneAppearance())
        }.commands { ApplicationCommands() }
      #endif
    }
  }

  private enum Faces {
    static func register(_ folder: URL) {
      let files = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: nil)
      let fonts = (files?.compactMap { $0 as? URL } ?? []).filter {
        ["ttf", "otf", "ttc"].contains($0.pathExtension.lowercased())
      }
      CTFontManagerRegisterFontURLs(fonts as CFArray, .process, true) { errors, _ in
        for error in errors as? [CFError] ?? [] { print("Could not register a font:", error) }
        return true
      }
    }
  }
#endif

/// The one app of this bundle: its controller, and the window that shows it
@MainActor final class Library: ObservableObject {
  @Published var current = Host()
  var launched = false
  #if os(iOS)
    weak var sceneWindow: UIWindow?
    let captureEditor = ScreenshotEditor()
    @Published var screenshot: UIImage?
  #endif
  #if os(macOS)
    var showWindow: (() -> Void)?
    private(set) var visible = false
    func visibility(_ shown: Bool) {
      visible = shown
      publishWindows()
    }
    #if !SNAPSHOT
      private var restarts: [TimeInterval] = []
      private var identity: [String] = []
      private func replace(_ old: Host, draft: Data) -> Bool {
        guard current === old else { return false }
        let now = ProcessInfo.processInfo.systemUptime
        restarts = restarts.filter { now - $0 < 60 }
        guard restarts.count < 3 else { return false }
        restarts.append(now)
        let next = Host()
        next.files = old.files
        next.inheritedWindow = old.desktopWindow
        next.fullScreen = old.fullScreen
        bind(next)
        current = next
        // Keep the installed site's identity, never repeat a document import.
        next.start(old.name, arguments: old.name == "web-app" ? identity : [], recovery: draft)
        publishWindows()
        return true
      }
    #endif
  #endif
  private func publishWindows() {
    guard !current.name.isEmpty else { return }
    #if os(macOS)
      let shown = showWindow == nil || visible
    #else
      let shown = true
    #endif
    current.publishApplications(shown ? [current.name: current] : [:], active: current.name)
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
  /// Start the app of this bundle, or show it if it runs. Others are apps of
  /// their own, so the system opens them.
  func open(_ app: String, document: URL? = nil, arguments: [String] = [], link: URL? = nil) {
    guard apps[app] != nil else { return }
    if let application, app != application {
      Installed.open(app, documents: document.map { [$0] } ?? [], arguments: arguments) {
        [weak self] issue in self?.current.issue = issue
      }
      return
    }
    defer {
      #if os(macOS)
        showWindow?()
      #endif
      publishWindows()
    }
    // A website that was chosen in the list of them takes its place.
    if current.name == app, current.sites == nil || arguments.isEmpty {
      if let document {
        if let browser = current.browser {
          browser.openFile(document)
          return
        }
        current.files.allowed.insert(document)
        current.send(["event": "open", "id": "main", "props": ["paths": document.path]])
      }
      if let link {
        current.send(["event": "open", "id": "main", "props": ["url": link.absoluteString]])
      }
      return
    }
    let session = Host()
    bind(session)
    current = session
    #if os(macOS) && !SNAPSHOT
      identity = arguments
    #endif
    if let document { session.files.allowed.insert(document) }
    session.start(
      app, arguments: document.map { [$0.path] } ?? link.map { [$0.absoluteString] } ?? arguments)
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
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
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
      if value != .active { host.pixelSampler?.stop() }
      cameraVisibility(value == .active)
    }
    .onDisappear {
      host.pixelSampler?.stop()
      cameraVisibility(false)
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
