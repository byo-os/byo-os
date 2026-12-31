import SwiftUI
import WebKit

extension WKWebView {
  enum PageScale { case larger, smaller, actual }
  func resizePage(_ action: PageScale) {
    switch action {
    case .larger: pageZoom = min(5, pageZoom * 1.2)
    case .smaller: pageZoom = max(0.25, pageZoom / 1.2)
    case .actual: pageZoom = 1
    }
  }
}

extension Browsing {
  func focusAddress() {
    web.findOnPage(.close)
    addressRequest = UUID()
  }
  func cycleTab(_ delta: Int) {
    guard tabs.count > 1 else { return }
    select((active + tabs.count + delta) % tabs.count)
  }
}

// Share actions between the tab menu and the currently focused scene's
// command groups. Only the scene installs hardware keyboard shortcuts.
struct BrowserCommands: View {
  @ObservedObject var state: Browsing
  let section: String
  var body: some View {
    let page = state.web
    let hasContent = page.url != nil && state.issue == nil
    switch section {
    case "file":
      Button("New Tab", systemImage: "plus") {
        state.add()
        state.focusAddress()
      }.keyboardShortcut("t")
      Button("New Private Tab", systemImage: "hand.raised") {
        state.add(privateTab: true)
        state.focusAddress()
      }
      Button("Open Location…", systemImage: "globe", action: state.focusAddress).keyboardShortcut(
        "l")
      Button("Add Web App…", systemImage: "plus.app", action: state.prepareInstall)
        .disabled(state.installable == nil)
      Button("Reopen Closed Tab", systemImage: "arrow.uturn.backward", action: state.reopen)
        .keyboardShortcut("t", modifiers: [.command, .shift])
        .disabled(state.isPrivate || state.closed.isEmpty)
    case "edit":
      Button("Find on Page", systemImage: "magnifyingglass") { page.findOnPage(.show) }
        .keyboardShortcut("f").disabled(!hasContent)
      Button("Find Next", systemImage: "chevron.down") { page.findOnPage(.next) }
        .keyboardShortcut("g").disabled(!hasContent)
      Button("Find Previous", systemImage: "chevron.up") { page.findOnPage(.previous) }
        .keyboardShortcut("g", modifiers: [.command, .shift]).disabled(!hasContent)
    case "view":
      Button("Reload Page", systemImage: "arrow.clockwise") { page.reload() }
        .keyboardShortcut("r").disabled(page.url == nil)
      Button("Force Reload", systemImage: "arrow.clockwise.circle") { page.reloadFromOrigin() }
        .keyboardShortcut("r", modifiers: [.command, .shift]).disabled(page.url == nil)
      Button("Stop Loading", systemImage: "xmark") { page.stopLoading() }
        .keyboardShortcut(".").disabled(!state.loading)
      Divider()
      PageZoomCommands(page: page, shortcuts: true).disabled(!hasContent)
      Divider()
      Button("Back", systemImage: "chevron.backward") { page.goBack() }
        .keyboardShortcut("[", modifiers: .command).disabled(!state.previous)
      Button("Forward", systemImage: "chevron.forward") { page.goForward() }
        .keyboardShortcut("]", modifiers: .command).disabled(!state.next)
      Button("Bookmarks and History", systemImage: "book") { state.showPlaces = true }
        .keyboardShortcut("h", modifiers: [.command, .shift])
    case "window":
      Button("Show All Tabs", systemImage: "square.on.square") { state.showTabs = true }
        .keyboardShortcut("\\", modifiers: [.command, .shift])
      Button("Show Previous Tab", systemImage: "chevron.backward") { state.cycleTab(-1) }
        .keyboardShortcut(.tab, modifiers: [.control, .shift]).disabled(state.tabs.count < 2)
      Button("Show Next Tab", systemImage: "chevron.forward") { state.cycleTab(1) }
        .keyboardShortcut(.tab, modifiers: .control).disabled(state.tabs.count < 2)
    default: EmptyView()
    }
  }
}

struct PageZoomCommands: View {
  let page: BrowserTab
  var shortcuts = false
  var body: some View {
    Button("Zoom In", systemImage: "plus.magnifyingglass") { page.resizePage(.larger) }
      .keyboardShortcut(shortcuts ? KeyboardShortcut("=") : nil)
    Button("Zoom Out", systemImage: "minus.magnifyingglass") { page.resizePage(.smaller) }
      .keyboardShortcut(shortcuts ? KeyboardShortcut("-") : nil)
    Button("Actual Size", systemImage: "1.magnifyingglass") { page.resizePage(.actual) }
      .keyboardShortcut(shortcuts ? KeyboardShortcut("0") : nil)
  }
}
