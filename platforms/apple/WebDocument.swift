import SwiftUI
import WebKit

/// A change of document or privacy policy gets a new WebKit view
/// and data store. The HTML filter and link decoder are shared with webview.
@MainActor final class WebDocument: NSObject, ObservableObject, WKNavigationDelegate {
  let web: WKWebView
  let restricted: Bool
  private weak var host: Host?
  private var node: Node?
  private var query = ""
  private var search: Task<Void, Never>?
  private var searchID = UUID()
  private var initial = true
  private(set) var blocked = 0
  private(set) var finished = false

  init(restricted: Bool, ephemeral: Bool) {
    self.restricted = restricted
    let config = WKWebViewConfiguration()
    if restricted || ephemeral { config.websiteDataStore = .nonPersistent() }
    if restricted {
      config.defaultWebpagePreferences.allowsContentJavaScript = false
    }
    web = WKWebView(frame: .zero, configuration: config)
    super.init()
    web.navigationDelegate = self
    web.allowsLinkPreview = !restricted
  }

  private func filter(_ request: Object) -> Object {
    guard let data = host?.channel?.exchange(Data(json(request).utf8), feed: false),
      let response = try? JSONSerialization.jsonObject(with: data) as? Object
    else { return [:] }
    return response
  }

  func load(_ node: Node, host: Host) {
    guard self.node == nil else { return }
    self.host = host
    self.node = node
    if restricted {
      let result = filter(["untrusted": node["html"], "remote": node.has("remote-content")])
      guard let html = result["html"] as? String else {
        failed()
        return
      }
      blocked = result["blocked"] as? Int ?? 0
      host.event(node, "blocked", ["pictures": String(blocked)])
      web.loadHTMLString(html, baseURL: nil)
    } else if let html = node.props["html"] as? String {
      web.loadHTMLString(html, baseURL: nil)
    } else if let url = URL(string: node["url"]),
      ["http", "https"].contains(url.scheme?.lowercased() ?? "")
    {
      web.load(URLRequest(url: url))
    } else {
      failed()
    }
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    let url = action.request.url
    if initial && action.targetFrame?.isMainFrame == true && action.navigationType == .other
      && url?.absoluteString == "about:blank"
    {
      initial = false
      decisionHandler(.allow)
      return
    }
    if !restricted, let url, ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
      if action.targetFrame?.isMainFrame != false, let node {
        let scope = host?.nodes[node.id]?["scope"] ?? node["scope"]
        let outside =
          !scope.isEmpty
          && filter(["site": "scope", "url": url.absoluteString, "scope": scope])["inside"] as? Bool
            != true
        if outside || action.targetFrame == nil {
          decisionHandler(.cancel)
          host?.event(
            node, "link", ["url": url.absoluteString, "reason": outside ? "scope" : "window"])
          return
        }
      }
      decisionHandler(.allow)
      return
    }
    decisionHandler(.cancel)
    if restricted, action.navigationType == .linkActivated, let node, let url,
      let destination = filter(["document_link": url.absoluteString])["url"] as? String
    {
      host?.event(node, "link", ["url": destination])
    }
  }

  private func resetSearch() {
    searchID = UUID()
    search?.cancel()
    search = nil
    query = ""
  }

  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    finished = false
    resetSearch()
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    finished = true
    guard let node else { return }
    var props: Object = [
      "title": web.title ?? "", "url": web.url?.absoluteString ?? "",
      "zoom": String(describing: web.pageZoom),
    ]
    if web.canGoBack { props["back"] = true }
    if web.canGoForward { props["forward"] = true }
    host?.event(node, "state", props)
  }

  func command(_ kind: String, _ props: Object) {
    guard !restricted else { return }
    switch kind {
    case "load":
      if let value = props["url"] as? String, let url = URL(string: value),
        ["https", "http"].contains(url.scheme?.lowercased() ?? "")
      {
        web.load(URLRequest(url: url))
      }
    case "stop": web.stopLoading()
    case "back": if web.canGoBack { web.goBack() }
    case "forward": if web.canGoForward { web.goForward() }
    case "reload": web.reload()
    case "zoom":
      switch props["by"] as? String {
      case "in": web.resizePage(.larger)
      case "out": web.resizePage(.smaller)
      case "none": web.resizePage(.actual)
      default: break
      }
    case "find", "next", "previous", "find-end":
      // Steps through a query are ordered. Replacing or ending the query
      // invalidates the whole chain, including already dispatched WebKit calls.
      if kind == "find" || kind == "find-end" {
        resetSearch()
        if kind == "find" { query = props["text"] as? String ?? "" }
      } else if query.isEmpty {
        return
      }
      let text = query
      let generation = searchID
      let previous = search
      search = Task { [weak self, weak web] in
        await previous?.value
        guard let web, self?.searchID == generation, !Task.isCancelled else { return }
        let options = WKFindConfiguration()
        options.backwards = kind == "previous"
        options.wraps = true
        guard let result = try? await web.find(text, configuration: options),
          !Task.isCancelled, self?.searchID == generation, !text.isEmpty
        else { return }
        let props =
          result.matchFound ? await web.selectedMatch(for: text) : ["at": "0", "total": "0"]
        guard !Task.isCancelled, let self, self.searchID == generation, let node = self.node,
          let host = self.host, host.webDocuments[node.id] === self
        else { return }
        host.event(node, "found", props)
      }
    default: break
    }
  }
  func displays(_ next: Node) -> Bool {
    guard let node else { return false }
    return node["url"] == next["url"] && node["html"] == next["html"]
      && restricted == next.has("untrusted") && node.has("private") == next.has("private")
      && node.has("remote-content") == next.has("remote-content")
  }

  private func failed() {
    if let node { host?.event(node, "state", ["error": "failed"]) }
  }
  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    failed()
  }
  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError error: Error
  ) {
    if (error as NSError).code != NSURLErrorCancelled { failed() }
  }
  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    resetSearch()
    if let node { host?.event(node, "state", ["error": "crashed"]) }
  }
}

struct DocumentPage: View {
  @StateObject private var document: WebDocument
  let host: Host
  let node: Node

  init(_ node: Node, host: Host) {
    self.node = node
    self.host = host
    _document = StateObject(wrappedValue: Self.page(for: node, in: host))
  }

  private static func page(for node: Node, in host: Host) -> WebDocument {
    if let existing = host.webDocuments[node.id], existing.displays(node) { return existing }
    return WebDocument(restricted: node.has("untrusted"), ephemeral: node.has("private"))
  }
  var body: some View {
    WebCanvas(web: document.web).task {
      if let old = host.webDocuments.updateValue(document, forKey: node.id), old !== document {
        old.web.navigationDelegate = nil
        old.web.stopLoading()
      }
      document.load(node, host: host)
    }
  }
}
