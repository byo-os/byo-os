// Websites and documents, with WebKit. See “Websites” in platforms/WIDGETS.md.

import SwiftUI
import WebKit

struct WebWidget: UIViewRepresentable {
  let widget: Widget
  let act: Act

  func makeCoordinator() -> WebPage { WebPage(widget) }
  func makeUIView(context: Context) -> WKWebView { context.coordinator.view }

  func updateUIView(_ view: WKWebView, context: Context) {
    let page = context.coordinator
    let (item, id) = (act.item, act.item?.id)
    page.tell = { [weak item] (event: String, props: [[String]]) in
      guard let id = id else { return }
      item?.session?.send(Input.widget(id, event, props))
    }
    page.take(widget)
  }

  static func dismantleUIView(_ view: WKWebView, coordinator: WebPage) { coordinator.close() }
}

/// Shows one page after the other, as the props say
@MainActor final class WebPage: NSObject, WKNavigationDelegate, WKUIDelegate {
  /// Nothing comes from the network, whatever a document says.
  private static let nothing =
    "[{\"trigger\":{\"url-filter\":\"^(https?|wss?|ftp):\"},\"action\":{\"type\":\"block\"}}]"

  let view: WKWebView
  var tell: (String, [[String]]) -> Void = { _, _ in }
  private var widget = Widget(name: "web", props: [:])
  /// What of it can't change, as WebKit only takes it in the beginning
  private let hasNetwork: Bool
  private var opened = ""
  private var done = ""
  /// A page that waits until the network is off
  private var waiting: (() -> Void)?
  private var isReady: Bool
  private var error = ""
  private var watched: [NSKeyValueObservation] = []
  private var said: [[String]] = []

  init(_ widget: Widget) {
    let setup = WKWebViewConfiguration()
    if widget.has("private") { setup.websiteDataStore = .nonPersistent() }
    setup.defaultWebpagePreferences.allowsContentJavaScript = widget.has("scripts")
    setup.preferences.javaScriptCanOpenWindowsAutomatically = false
    hasNetwork = widget.has("network")
    isReady = hasNetwork
    view = WKWebView(frame: .zero, configuration: setup)
    super.init()
    view.navigationDelegate = self
    view.uiDelegate = self
    // What is below it can be seen until there is a page.
    view.isOpaque = false
    view.backgroundColor = .clear
    watched = [
      view.observe(\.title) { [weak self] (_, _) in MainActor.assumeIsolated { self?.report() } },
      view.observe(\.isLoading) { [weak self] (_, _) in MainActor.assumeIsolated { self?.report() } },
      view.observe(\.canGoBack) { [weak self] (_, _) in MainActor.assumeIsolated { self?.report() } },
      view.observe(\.canGoForward) { [weak self] (_, _) in MainActor.assumeIsolated { self?.report() } },
    ]
    if !hasNetwork { cutOff() }
  }

  private func cutOff() {
    let store = WKContentRuleListStore.default()
    store?.compileContentRuleList(
      forIdentifier: "byo-nothing", encodedContentRuleList: WebPage.nothing
    ) { [weak self] (rules: WKContentRuleList?, problem: Error?) in
      MainActor.assumeIsolated {
        guard let self = self else { return }
        guard let rules = rules else {
          // Better no page than one that tells others about its reader.
          self.error = "failed"
          self.report()
          return
        }
        self.view.configuration.userContentController.add(rules)
        self.isReady = true
        self.waiting?()
        self.waiting = nil
      }
    }
  }

  func take(_ new: Widget) {
    widget = new
    if new.text("opened") != opened {
      opened = new.text("opened")
      // What it had to do was about the page before.
      done = new.text("do")
      open()
      return
    }
    let wish: String = new.text("do")
    if wish == done { return }
    done = wish
    switch wish.split(separator: " ").last {
    case "reload": view.reload()
    case "stop": view.stopLoading()
    case "back": view.goBack()
    case "forward": view.goForward()
    default: break
    }
  }

  private func open() {
    error = ""
    said = []
    let load: () -> Void
    if let html = widget.props["html"] {
      load = { [weak self] in _ = self?.view.loadHTMLString(html, baseURL: nil) }
    } else if let url = URL(string: widget.text("url")) {
      load = { [weak self] in _ = self?.view.load(URLRequest(url: url)) }
    } else {
      error = "failed"
      report()
      return
    }
    if isReady { load() } else { waiting = load }
  }

  private func report() {
    var props: [[String]] = [
      ["opened", opened], ["url", view.url?.absoluteString ?? ""], ["title", view.title ?? ""],
    ]
    if !error.isEmpty { props.append(["error", error]) }
    if view.isLoading || waiting != nil { props.append(["loading", "true"]) }
    if view.canGoBack { props.append(["back", "true"]) }
    if view.canGoForward { props.append(["forward", "true"]) }
    if props == said { return }
    said = props
    tell("page", props)
  }

  private func tellLink(_ url: URL, _ reason: String) {
    tell("link", [["opened", opened], ["url", url.absoluteString], ["reason", reason]])
  }

  /// Whether a page belongs here
  private func isInScope(_ url: URL) -> Bool {
    let name: String = url.scheme?.lowercased() ?? ""
    guard ["http", "https", "about", "data", "blob"].contains(name) else { return false }
    let scope: String = widget.text("scope")
    if scope.isEmpty || !name.hasPrefix("http") { return true }
    let whole: String = url.absoluteString
    return whole == scope || whole.hasPrefix(scope.hasSuffix("/") ? scope : scope + "/")
  }

  // -- What WebKit asks -------------------------------------------------------

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
  ) {
    guard let url = action.request.url else { return decisionHandler(.cancel) }
    let isMain: Bool = action.targetFrame?.isMainFrame ?? true
    if widget.props["html"] != nil {
      // Going to a place in the document is fine, and what we open ourselves is the document.
      let isOurs: Bool = url.scheme == "about" && (action.navigationType == .other || url.fragment != nil)
      if !isOurs && action.navigationType == .linkActivated { tellLink(url, "document") }
      return decisionHandler(isOurs ? .allow : .cancel)
    }
    if isMain && !isInScope(url) {
      tellLink(url, "scope")
      return decisionHandler(.cancel)
    }
    decisionHandler(.allow)
  }

  /// A link that wants a window of its own
  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
    for action: WKNavigationAction, windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    if let url = action.request.url { tellLink(url, "window") }
    return nil
  }

  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    error = ""
    report()
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { report() }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError problem: Error) {
    fail(problem)
  }

  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError problem: Error
  ) { fail(problem) }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    error = "failed"
    report()
  }

  private func fail(_ problem: Error) {
    let known = problem as NSError
    // Something else was opened meanwhile, or we have said that it isn't opened here.
    let isStopped: Bool = known.domain == NSURLErrorDomain && known.code == NSURLErrorCancelled
    let isRefused: Bool = known.domain == "WebKitErrorDomain" && known.code == 102
    if isStopped || isRefused { return report() }
    error = "failed"
    report()
  }

  func close() {
    watched = []
    waiting = nil
    view.stopLoading()
    view.navigationDelegate = nil
    view.uiDelegate = nil
    tell = { _, _ in }
  }
}
