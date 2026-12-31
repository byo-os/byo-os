import AVKit
import QuickLook
import SwiftUI
import WebKit

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

#if os(macOS)
  struct WebCanvas: NSViewRepresentable {
    let web: WKWebView
    func makeNSView(context: Context) -> WKWebView { web }
    func updateNSView(_ view: WKWebView, context: Context) {}
  }
#else
  struct WebCanvas: UIViewRepresentable {
    let web: WKWebView
    func makeUIView(context: Context) -> WKWebView { web }
    func updateUIView(_ view: WKWebView, context: Context) {}
  }
#endif

@MainActor final class Browsing: NSObject, ObservableObject, WKNavigationDelegate, WKUIDelegate {
  private let storage = Channel()
  let downloads = Downloads()
  let privateDownloads = Downloads()
  var transfers: Downloads { isPrivate ? privateDownloads : downloads }
  @Published var tabs: [BrowserTab] = []
  @Published var before: [SavedPage] = []
  @Published var closed: [SavedPage] = []
  @Published var active = 0
  @Published var text = ""
  @Published var previous = false
  @Published var next = false
  @Published var progress = 0.0
  @Published var loading = false
  @Published var marks: [[String]] = []
  @Published var recent: [[String]] = []
  @Published var issue: String?
  var launchSite: String?
  @Published var install: BrowserInstall?
  @Published var showPlaces = false
  @Published var showTabs = false
  var focusAfterOverview = false
  @Published var addressRequest: UUID?
  var web: BrowserTab { tabs[active] }
  var isPrivate: Bool { !web.configuration.websiteDataStore.isPersistent }
  var marked: Bool { marks.contains { $0.first == web.url?.absoluteString } }
  let preferences: BrowserPreferences
  init(arguments: [String], preferences: BrowserPreferences? = nil) {
    self.preferences = preferences ?? .shared
    super.init()
    places("list")
    if let records = exchange(["browser": "before"])?["tabs"] as? [Object] {
      before = records.compactMap { item in
        SavedPage(
          URL(string: item["url"] as? String ?? ""), title: item["title"] as? String,
          pinned: item["pinned"] as? Bool == true)
      }
    }
    add(privateTab: arguments.contains("--private"))
    if arguments.isEmpty { self.preferences.begin(self) }
    for value in arguments where !value.hasPrefix("-") {
      if value.hasPrefix("/") {
        openFile(URL(fileURLWithPath: value))
        continue
      }
      if web.url != nil || web.saved != nil || web.isLoading { add(privateTab: isPrivate) }
      text = value
      load()
    }
  }
  @discardableResult func places(_ action: String, url: String = "", title: String = "") -> String?
  {
    let request: Object = [
      "browser": action, "engine": preferences.engine, "url": url, "title": title,
      "time": Int(Date().timeIntervalSince1970),
    ]
    guard let result = exchange(request) else { return nil }
    if let list = result["marks"] as? [[String]] { marks = list }
    if let list = result["recent"] as? [[String]] { recent = list }
    return result["url"] as? String
  }
  func exchange(_ input: Object) -> Object? {
    var request = input
    #if SNAPSHOT
      request["temporary"] = true
    #elseif targetEnvironment(simulator)
      request["temporary"] =
        ["local-page", "html"].contains(environment["BYO_CHECK"] ?? "")
    #endif
    guard let data = storage.exchange(Data(json(request).utf8), feed: false),
      let result = try? JSONSerialization.jsonObject(with: data) as? Object
    else { return nil }
    return result
  }
  func makeTab(privateTab: Bool) -> BrowserTab {
    let config = WKWebViewConfiguration()
    if privateTab { config.websiteDataStore = .nonPersistent() }
    let page = BrowserTab(frame: .zero, configuration: config)
    #if os(iOS)
      page.isFindInteractionEnabled = true
    #endif
    page.allowsBackForwardNavigationGestures = true
    page.navigationDelegate = self
    page.uiDelegate = self
    if !privateTab {
      page.observedTitle = page.observe(\.title, options: [.new]) { [weak self, weak page] _, _ in
        Task { @MainActor in
          guard let self, let page, self.tabs.contains(page), let url = page.visited,
            page.url == url, let title = page.title, !title.isEmpty
          else { return }
          self.places("rename", url: url.absoluteString, title: title)
          self.remember()
        }
      }
    }
    return page
  }
  func add(privateTab: Bool = false) {
    tabs.append(makeTab(privateTab: privateTab))
    select(tabs.count - 1)
  }
  func select(_ i: Int) {
    guard tabs.indices.contains(i) else { return }
    if tabs.indices.contains(active), active != i { web.findOnPage(.close) }
    active = i
    issue = web.failure
    text = (web.url ?? web.saved?.url)?.absoluteString ?? ""
    if web.deferredLoad, let saved = web.saved {
      web.deferredLoad = false
      web.load(URLRequest(url: saved.url))
    }
  }
  func close() { closeTab(web) }
  func openFile(_ url: URL) {
    guard url.isFileURL else { return }
    if web.url != nil || web.saved != nil || web.isLoading { add(privateTab: isPrivate) }
    issue = nil
    web.loadFileURL(url, allowingReadAccessTo: url)
  }
  func load() {
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !value.isEmpty else { return }
    guard !value.hasPrefix("/"), !value.lowercased().hasPrefix("file:"),
      let target = places("address", url: value), let url = URL(string: target),
      ["http", "https"].contains(url.scheme?.lowercased() ?? "")
    else {
      issue = URLError(.unsupportedURL).localizedDescription
      return
    }
    issue = nil
    web.failure = nil
    web.load(URLRequest(url: url))
  }
  func webView(_ page: WKWebView, didCommit navigation: WKNavigation!) {
    guard let tab = page as? BrowserTab, tabs.contains(tab) else { return }
    tab.findOnPage(.close)
    tab.visited = nil
    tab.saved = nil
    tab.failure = nil
    if page === web { issue = nil }
    if tab.snapshot != nil { remember() }
  }
  func webView(_ page: WKWebView, didFinish navigation: WKNavigation!) {
    guard let tab = page as? BrowserTab, tabs.contains(tab), let snapshot = tab.snapshot,
      let url = page.url, snapshot.url == url
    else { return }
    remember()
    tab.visited = url
    places("visit", url: url.absoluteString, title: page.title ?? "")
  }
  func webView(
    _ page: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError error: Error
  ) {
    let failure = error as NSError
    if failure.domain == "WebKitErrorDomain" && failure.code == 102 { return }
    if failure.code != NSURLErrorCancelled {
      (page as? BrowserTab)?.failure = error.localizedDescription
      if page === web { issue = error.localizedDescription }
    }
  }
  func webView(
    _ page: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
    for action: WKNavigationAction, windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    guard action.targetFrame == nil, action.navigationType == .linkActivated,
      ["http", "https"].contains(action.request.url?.scheme?.lowercased() ?? "")
    else { return nil }
    add(privateTab: !page.configuration.websiteDataStore.isPersistent)
    web.load(action.request)
    return nil
  }
}

struct WebPage: View {
  @EnvironmentObject private var library: Library
  @ObservedObject var state: Browsing
  #if os(iOS)
    @State private var editing = false
  #else
    @FocusState private var editing: Bool
  #endif
  @State private var confirmClear = false
  @ViewBuilder func entries(_ items: [[String]], icon: String) -> some View {
    ForEach(items, id: \.self) { item in
      Button {
        state.showPlaces = false
        state.text = item[0]
        state.load()
      } label: {
        Label {
          VStack(alignment: .leading, spacing: 3) {
            Text(item[1].isEmpty ? item[0] : item[1]).foregroundStyle(.primary).lineLimit(1)
            if !item[1].isEmpty {
              Text(item[0]).foregroundStyle(.secondary).font(.caption).lineLimit(1)
            }
          }
        } icon: {
          Image(systemName: icon)
        }
      }
    }
  }
  var places: some View {
    List {
      if !state.isPrivate && !state.before.isEmpty {
        Button("Reopen Tabs from Last Time", systemImage: "clock.arrow.circlepath") {
          state.showPlaces = false
          state.restorePrevious()
        }
      }
      if !state.marks.isEmpty { Section("Bookmarks") { entries(state.marks, icon: "bookmark") } }
      if !state.isPrivate && !state.recent.isEmpty {
        Section("Recently Visited") { entries(state.recent, icon: "clock") }
        Button("Clear History", role: .destructive) { confirmClear = true }
          .confirmationDialog("Clear History?", isPresented: $confirmClear) {
            Button("Clear History", role: .destructive) { state.places("clear") }
          }
      }
    }.overlay {
      if state.marks.isEmpty && (state.isPrivate || (state.recent.isEmpty && state.before.isEmpty))
      {
        ContentUnavailableView(
          state.isPrivate ? "Private Browsing" : "New Tab",
          systemImage: state.isPrivate ? "hand.raised" : "globe",
          description: Text(
            state.isPrivate
              ? "Pages you visit won’t appear in history."
              : "Search or enter a website address above."))
      }
    }
  }
  var body: some View {
    let web = state.web
    BrowserCanvas(web: web).id(ObjectIdentifier(web))
      .onReceive(web.publisher(for: \.url)) {
        if !editing { state.text = ($0 ?? web.saved?.url)?.absoluteString ?? "" }
      }
      .onReceive(web.publisher(for: \.canGoBack)) { state.previous = $0 }
      .onReceive(web.publisher(for: \.canGoForward)) { state.next = $0 }
      .onReceive(web.publisher(for: \.estimatedProgress)) { state.progress = $0 }
      .onReceive(web.publisher(for: \.isLoading)) { state.loading = $0 }
      .overlay(alignment: .top) {
        if state.loading { ProgressView(value: state.progress) }
      }
      .overlay {
        if let issue = state.issue {
          ContentUnavailableView(
            "Unable to Open Page", systemImage: "exclamationmark.triangle", description: Text(issue)
          )
        } else if web.url == nil && !state.loading {
          places
        }
      }
      .safeAreaInset(edge: .bottom) {
        DownloadBar(queue: state.transfers).id(ObjectIdentifier(state.transfers))
      }
      .sheet(
        isPresented: $state.showTabs,
        onDismiss: {
          if state.focusAfterOverview {
            state.focusAfterOverview = false
            state.focusAddress()
          }
        }
      ) { BrowserOverview(state: state) }
      .sheet(
        item: $state.install,
        onDismiss: {
          if let id = state.launchSite {
            state.launchSite = nil
            library.open(WebShell.site.rawValue, arguments: [id])
          }
        }
      ) { draft in
        InstallSheet(draft: draft) { id in
          state.finishInstall(id)
        }
      }
      .sheet(isPresented: $state.showPlaces) {
        NavigationStack {
          places.navigationTitle("Bookmarks and History").toolbar {
            ToolbarItem(placement: .confirmationAction) {
              Button("Done") { state.showPlaces = false }
            }
          }
        }.frame(minWidth: 300, minHeight: 300)
      }
      .toolbar {
        ToolbarItem(placement: .principal) {
          BrowserAddress(state: state, focus: $editing).frame(minWidth: 130, idealWidth: 400)
        }
        #if os(macOS)
          ToolbarItemGroup(placement: .primaryAction) { actions }
        #else
          ToolbarItemGroup(placement: .bottomBar) { actions }
        #endif
      }
  }
  @ViewBuilder var actions: some View {
    Button("Back", systemImage: "chevron.backward") { state.web.goBack() }.disabled(!state.previous)
    Button("Forward", systemImage: "chevron.forward") { state.web.goForward() }.disabled(
      !state.next)
    Button(
      state.loading ? "Stop" : "Reload", systemImage: state.loading ? "xmark" : "arrow.clockwise"
    ) {
      if state.loading {
        state.web.stopLoading()
      } else if state.web.url == nil {
        state.load()
      } else {
        state.web.reload()
      }
    }
    if let url = state.web.url { ShareLink(item: url) }
    Menu {
      Button(
        "New Tab", systemImage: "plus",
        action: {
          state.add()
          editing = true
        }
      )
      Button("New Private Tab", systemImage: "hand.raised") {
        state.add(privateTab: true)
        editing = true
      }
      if state.installable != nil {
        Button("Add Web App…", systemImage: "plus.app", action: state.prepareInstall)
      }
      Button("Bookmarks and History", systemImage: "book") { state.showPlaces = true }
      if state.web.url != nil, state.issue == nil {
        Button("Find on Page", systemImage: "magnifyingglass") {
          editing = false
          state.web.findOnPage(.show)
        }
        Menu("Page Zoom", systemImage: "textformat.size") {
          PageZoomCommands(page: state.web)
        }
        Button("Force Reload", systemImage: "arrow.clockwise.circle") {
          state.web.reloadFromOrigin()
        }
      }
      if let url = state.web.url, !url.isFileURL, !state.isPrivate {
        Button(
          state.marked ? "Remove Bookmark" : "Add Bookmark",
          systemImage: state.marked ? "bookmark.fill" : "bookmark"
        ) {
          state.places("bookmark", url: url.absoluteString, title: state.web.title ?? "")
        }.keyboardShortcut("d")
      }
      if !state.isPrivate {
        if state.web.snapshot != nil {
          Button(
            state.web.pinned ? "Unpin Tab" : "Pin Tab",
            systemImage: state.web.pinned ? "pin.slash" : "pin", action: state.pin)
        }
        Button("Reopen Closed Tab", systemImage: "arrow.uturn.backward", action: state.reopen)
          .disabled(state.closed.isEmpty)
        if !state.before.isEmpty {
          Button(
            "Reopen Tabs from Last Time", systemImage: "clock.arrow.circlepath",
            action: state.restorePrevious)
        }
      }
      Button("Close Tab", systemImage: "xmark", action: state.close)
      Divider()
      ForEach(state.tabs, id: \.self) { tab in
        Button {
          if let i = state.tabs.firstIndex(of: tab) { state.select(i) }
        } label: {
          Label(
            !state.isPrivate && !tab.configuration.websiteDataStore.isPersistent
              ? "Private Tab" : tab.label,
            systemImage: tab === state.web
              ? "checkmark"
              : tab.pinned
                ? "pin.fill"
                : tab.configuration.websiteDataStore.isPersistent ? "globe" : "hand.raised")
        }
      }
    } label: {
      Label("More", systemImage: "ellipsis.circle")
    }
    Button("Show All Tabs", systemImage: "square.on.square") {
      editing = false
      state.showTabs = true
    }
  }
}

extension Host {
  func message(_ msg: Object) {
    guard let target = msg["target"] as? String, let kind = msg["kind"] as? String else { return }
    let props = msg["props"] as? Object ?? [:]
    #if os(iOS)
      if kind == "set", target.hasPrefix("sound:player") {
        setPlayerAudio(String(target.dropFirst("sound:".count)), props)
        return
      }
    #endif
    if target == "host:speech" {
      SpokenText.shared.message(kind, props, from: self)
      return
    }
    if kind == "dropped" {
      files.drops[target] = nil
      return
    }
    if target == window?.id, kind == "fullscreen" || kind == "unfullscreen" {
      let requested = kind == "fullscreen"
      #if os(macOS)
        if let window = desktopWindow, window.styleMask.contains(.fullScreen) != requested {
          window.toggleFullScreen(nil)
        }
      #else
        fullScreen = requested
      #endif
      return
    }
    if kind == "activate", target.hasPrefix("host:window-") {
      let app = String(target.dropFirst("host:window-".count))
      if catalog[app] != nil { launch?(app) }
      return
    }
    if nodes[target]?.kind == "web-view" {
      webDocuments[target]?.command(kind, props)
      return
    }
    if target == "host:capture", kind == "show" {
      captureMode = props["mode"] as? String ?? "window"
      return
    }
    if nodes[target]?.kind == "character-view" {
      let request: Object = ["message": kind, "props": props]
      if characterViews[target]?(request) != true {
        characterMessages[target] = (characterMessages[target] ?? []).suffix(31) + [request]
      }
      return
    }
    if let view = nodes[target], ["file-view", "file-browser"].contains(view.kind) {
      directories[target]?.command(kind == "do" ? props["name"] as? String ?? "" : kind, props)
      return
    }
    if let group = nodes[target], group.kind == "tab-view" {
      if kind == "overview" {
        let show =
          props["open"].map { !["false", "0"].contains(String(describing: $0)) }
          ?? (tabOverview != target)
        presentTabs(group, show)
      } else if kind == "step" {
        stepTab(group, to: props["to"] as? String, by: Int(props["by"] as? String ?? "1") ?? 1)
      }
      return
    }
    if kind == "open", let well = nodes[target], well.kind == "font-well", !well.has("disabled") {
      requestedFont = target
      return
    }
    if kind == "open", let well = nodes[target], well.kind == "color-well", !well.has("disabled") {
      requestedColor = target
      return
    }
    if kind == "select", let field = nodes[target], field.kind == "text-field",
      !field.has("multiline"), !field.password
    {
      fieldSelections[target] = FieldSelection(props)
      return
    }
    if let editor = editors[target] {
      editor.command(kind, props)
      return
    }
    if let player = players[target] {
      player.command(kind, props)
      return
    }
    switch kind {
    case "do": markupCommands.send((target, props))
    case "scroll-to", "scroll-by":
      guard let scroll = nodes[target],
        scroll.kind == "scroll-view" || !responsive(scroll).overflowAxis.isEmpty
      else { return }
      let origin = pendingScroll[target]?.point ?? scrollOffsets[target] ?? .zero
      func coordinate(_ axis: String, _ previous: CGFloat) -> CGFloat {
        let relative = kind == "scroll-by"
        guard let raw = props[relative ? "d" + axis : axis] as? String,
          let number = Double(raw), number.isFinite
        else { return previous }
        return max(0, min(1e9, (relative ? previous : 0) + number))
      }
      pendingScroll[target] = ScrollTarget(
        CGPoint(x: coordinate("x", origin.x), y: coordinate("y", origin.y)))
    case "activate": active = target
    case "write", "scroll", "select", "extend":
      if let tty = nodes[target], tty.kind == "tty" {
        var values = props
        if let data = msg["data"] { values["data"] = data }
        updateTerminal(tty, kind, values)
      }
    default: break
    }
  }
}
