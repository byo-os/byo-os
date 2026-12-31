import SwiftUI
import WebKit

struct SavedPage {
  let url: URL
  let title: String
  var pinned: Bool

  init?(_ url: URL?, title: String?, pinned: Bool) {
    guard let url, ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
      url.host?.isEmpty == false, url.user == nil, url.password == nil
    else { return nil }
    self.url = url
    self.title = title ?? ""
    self.pinned = pinned
  }

  var record: Object { ["url": url.absoluteString, "title": title, "pinned": pinned] }
}

@MainActor final class BrowserTab: WKWebView {
  var observedTitle: NSKeyValueObservation?
  var visited: URL?
  var pinned = false
  var saved: SavedPage?
  var deferredLoad = false
  var failure: String?
  var label: String {
    if let title, !title.isEmpty { return title }
    if let saved, !saved.title.isEmpty { return saved.title }
    return url?.host ?? saved?.url.host ?? url?.lastPathComponent ?? "New Tab"
  }
  var snapshot: SavedPage? {
    guard configuration.websiteDataStore.isPersistent else { return nil }
    if var saved {
      saved.pinned = pinned
      return saved
    }
    return SavedPage(url, title: title, pinned: pinned)
  }
}

extension Browsing {
  func remember(clearIfEmpty: Bool = false) {
    let records = tabs.compactMap { $0.snapshot?.record }
    guard !records.isEmpty || clearIfEmpty else { return }
    _ = exchange(["browser": "keep", "tabs": records])
  }

  func pin() { togglePin(web) }

  func reopen() {
    guard !isPrivate, let page = closed.popLast() else { return }
    restore([page])
  }

  func restorePrevious() {
    guard !isPrivate, !before.isEmpty else { return }
    let pages = before
    before.removeAll()
    restore(pages)
  }

  private func restore(_ pages: [SavedPage]) {
    let blank = web.url == nil && web.saved == nil && !web.isLoading && text.isEmpty
    if blank { tabs.remove(at: active).stopLoading() }
    var first: BrowserTab?
    for page in pages {
      let tab = makeTab(privateTab: false)
      tab.saved = page
      tab.deferredLoad = true
      tab.pinned = page.pinned
      let index = page.pinned ? tabs.prefix(while: { $0.pinned }).count : tabs.count
      tabs.insert(tab, at: index)
      if first == nil { first = tab }
    }
    if let index = tabs.firstIndex(where: { $0 === first }) { select(index) }
    remember()
  }
}

// The settings provider can finish loading after a document or a deep link
// has opened. Apply launch preferences once, only to an untouched new tab.
@MainActor final class BrowserPreferences {
  static let shared = BrowserPreferences()
  private let pending = NSHashTable<Browsing>.weakObjects()
  private var values: [String: String] = [:]
  var engine: String { values["search"] ?? "DuckDuckGo" }
  var ready: Bool {
    values["start"] != nil && values["search"] != nil && values["start-page"] != nil
  }
  func update(_ changes: [String: String]) {
    values.merge(changes) { _, new in new }
    guard ready else { return }
    let browsers = pending.allObjects
    pending.removeAllObjects()
    for browser in browsers { begin(browser) }
  }
  func begin(_ browser: Browsing) {
    guard ready else {
      pending.add(browser)
      return
    }
    guard browser.tabs.count == 1, !browser.isPrivate, browser.text.isEmpty,
      browser.web.url == nil, !browser.web.isLoading, browser.web.saved == nil
    else { return }
    switch values["start"] {
    case "before": browser.restorePrevious()
    case "page":
      guard let home = values["start-page"], !home.isEmpty,
        let target = browser.exchange(["browser": "homepage", "url": home])?["url"] as? String,
        let url = URL(string: target), SavedPage(url, title: nil, pinned: false) != nil
      else { return }
      browser.text = url.absoluteString
      browser.web.load(URLRequest(url: url))
    default: break
    }
  }
}
