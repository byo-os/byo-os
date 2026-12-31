import SwiftUI
import WebKit

// Keep regular and private transfers separate, including when the originating
// tab is in the background. Every offer has its own destination decision.
@MainActor final class Downloads: ObservableObject {
  @Published private(set) var items: [Download] = []
  func receive(_ task: WKDownload, page: WKWebView) {
    let item = Download(task, page: page, owner: self)
    items.append(item)
  }
  func remove(_ item: Download) { items.removeAll { $0 === item } }
  func discardAll() { for item in items { item.clear() } }
}

@MainActor final class Download: NSObject, ObservableObject, WKDownloadDelegate {
  enum Phase { case waiting, offered, running, pausing, paused, restarting, failed, finished }
  private weak var owner: Downloads?
  private let page: WKWebView
  private let request: URLRequest?
  private var task: WKDownload?
  private final class Staging {
    let url: URL
    init() throws {
      url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      try FileManager.default.createDirectory(
        at: url, withIntermediateDirectories: false,
        attributes: [.posixPermissions: 0o700])
    }
    deinit { try? FileManager.default.removeItem(at: url) }
  }
  private var directory: Staging?
  private var destination: URL?
  private var resumeData: Data?
  private var decision: ((URL?) -> Void)?
  @Published private(set) var phase = Phase.waiting
  @Published private(set) var name = ""
  @Published private(set) var ready: URL?
  @Published var errorMessage: String?
  @Published private(set) var progress: Progress?
  var detail: String {
    var parts = [String]()
    if let url = request?.url, let host = url.host {
      let leaf = url.lastPathComponent
      parts.append(leaf.isEmpty || leaf == name || leaf == "/" ? host : host + "/" + leaf)
    }
    if let ready, let size = try? ready.resourceValues(forKeys: [.fileSizeKey]).fileSize {
      parts.append(ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file))
    }
    return parts.joined(separator: " · ")
  }
  var canResume: Bool { resumeData != nil }
  var canRetry: Bool {
    request?.httpMethod == "GET"
      && ["http", "https"].contains(request?.url?.scheme?.lowercased() ?? "")
  }

  init(_ task: WKDownload, page: WKWebView, owner: Downloads) {
    self.page = page
    self.owner = owner
    self.task = task
    request = task.originalRequest
    super.init()
    task.delegate = self
  }

  static func filename(_ suggested: String) -> String {
    let leaf = (suggested as NSString).lastPathComponent
    return ["", ".", "..", "/"].contains(leaf) || leaf.utf8.contains(0) ? "Download" : leaf
  }

  func download(
    _ download: WKDownload, decideDestinationUsing response: URLResponse,
    suggestedFilename: String, completionHandler: @escaping (URL?) -> Void
  ) {
    guard task === download, decision == nil else {
      completionHandler(nil)
      return
    }
    let approved = phase == .restarting || phase == .running
    name = Self.filename(suggestedFilename)
    decision = completionHandler
    phase = .offered
    if approved { accept() }
  }

  func accept() {
    guard let decision, let task else { return }
    self.decision = nil
    do {
      let stage = try Staging()
      directory = stage
      destination = stage.url.appendingPathComponent(name)
      progress = task.progress
      phase = .running
      decision(destination)
    } catch {
      self.task = nil
      task.delegate = nil
      phase = .failed
      errorMessage = error.localizedDescription
      decision(nil)
    }
  }

  private func discardFiles() {
    directory = nil
    destination = nil
    ready = nil
  }

  func clear() {
    owner?.remove(self)
    owner = nil
    task?.delegate = nil
    if let decision { decision(nil) } else { task?.cancel(nil) }
    decision = nil
    task = nil
    resumeData = nil
    progress = nil
    discardFiles()
  }

  func pause() {
    guard phase == .running, let task, canRetry else { return }
    self.task = nil
    task.delegate = nil
    phase = .pausing
    task.cancel { [weak self] data in
      guard let self, self.owner != nil else { return }
      self.resumeData = data
      self.progress = nil
      self.phase = .paused
    }
  }

  func restart() {
    guard phase == .paused || phase == .failed, owner != nil else { return }
    let resuming = resumeData != nil
    guard resuming || canRetry else { return }
    phase = .restarting
    errorMessage = nil
    let attach: @MainActor @Sendable (WKDownload) -> Void = { [weak self] download in
      guard let self, self.owner != nil else {
        download.cancel(nil)
        return
      }
      self.task = download
      download.delegate = self
      if resuming {
        self.progress = download.progress
        self.phase = .running
      }
    }
    if let data = resumeData {
      resumeData = nil
      page.resumeDownload(fromResumeData: data, completionHandler: attach)
    } else if let request {
      discardFiles()
      page.startDownload(using: request, completionHandler: attach)
    }
  }

  func downloadDidFinish(_ download: WKDownload) {
    guard download === task else { return }
    task = nil
    progress = nil
    phase = .finished
    ready = destination
  }

  func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
    guard download === task else { return }
    task = nil
    progress = nil
    self.resumeData = resumeData
    phase = .failed
    errorMessage = error.localizedDescription
  }
}
extension Browsing {
  private func receive(_ task: WKDownload, page: WKWebView) {
    guard tabs.contains(where: { $0 === page }) else {
      task.cancel(nil)
      return
    }
    let queue = page.configuration.websiteDataStore.isPersistent ? downloads : privateDownloads
    queue.receive(task, page: page)
  }

  func webView(
    _ page: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    decisionHandler(action.shouldPerformDownload ? .download : .allow)
  }
  func webView(
    _ page: WKWebView, decidePolicyFor response: WKNavigationResponse,
    decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
  ) {
    let header = (response.response as? HTTPURLResponse)?.value(
      forHTTPHeaderField: "Content-Disposition")
    let attachment =
      header?.lowercased().trimmingCharacters(in: .whitespaces).hasPrefix("attachment") == true
    decisionHandler(attachment || !response.canShowMIMEType ? .download : .allow)
  }
  func webView(
    _ page: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload
  ) {
    receive(download, page: page)
  }
  func webView(
    _ page: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload
  ) {
    receive(download, page: page)
  }
}

struct DownloadBar: View {
  @ObservedObject var queue: Downloads
  var body: some View {
    if !queue.items.isEmpty {
      VStack(spacing: 0) {
        Divider()
        ScrollView {
          VStack(spacing: 0) {
            ForEach(queue.items, id: \.self) { transfer in
              DownloadRow(transfer: transfer)
            }
          }
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(height: min(CGFloat(queue.items.count) * 78, 190))
      }.background(.bar)
    }
  }
}

private struct DownloadRow: View {
  @ObservedObject var transfer: Download
  @State private var saving = false
  var body: some View {
    HStack {
      Image(systemName: transfer.phase == .finished ? "doc" : "arrow.down.circle")
        .imageScale(.large).foregroundStyle(.secondary).accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 4) {
        Text(transfer.name.isEmpty ? "Download" : transfer.name)
          .lineLimit(1).truncationMode(.middle)
        if let message = transfer.errorMessage {
          Text(message).foregroundStyle(.secondary).font(.caption).lineLimit(2)
        } else if let progress = transfer.progress {
          ProgressView(progress).progressViewStyle(.linear)
        } else if !transfer.detail.isEmpty {
          Text(transfer.detail).foregroundStyle(.secondary).font(.caption).lineLimit(1)
            .truncationMode(.middle)
        }
      }.frame(maxWidth: .infinity, alignment: .leading)
      switch transfer.phase {
      case .waiting, .pausing, .restarting: ProgressView().controlSize(.small)
      case .offered: Button("Download") { transfer.accept() }
      case .running:
        if transfer.canRetry {
          Button("Pause", systemImage: "pause.fill") { transfer.pause() }.labelStyle(.iconOnly)
        }
      case .paused, .failed:
        if transfer.canResume || transfer.canRetry {
          Button(transfer.canResume ? "Resume" : "Restart") { transfer.restart() }
        }
      case .finished: Button("Save") { saving = true }
      }
      Button(
        transfer.ready == nil ? "Cancel" : "Discard", systemImage: "xmark.circle", role: .cancel
      ) { transfer.clear() }
      .labelStyle(.iconOnly)
    }
    .padding(.horizontal).frame(minHeight: 78)
    .fileMover(isPresented: $saving, file: transfer.ready) { result in
      switch result {
      case .success: transfer.clear()
      case .failure(let error):
        if (error as NSError).code != NSUserCancelledError {
          transfer.errorMessage = error.localizedDescription
        }
      }
    }
  }
}
