import ImageIO
import SwiftUI
import WebKit

extension Browsing {
  var installable: SavedPage? {
    guard !isPrivate, issue == nil, !loading,
      let page = SavedPage(web.url, title: web.title, pinned: false),
      let host = page.url.host?.lowercased(),
      page.url.scheme?.lowercased() == "https"
        || ["localhost", "127.0.0.1", "[::1]"].contains(host) || host.hasSuffix(".localhost")
    else { return nil }
    return page
  }
  func finishInstall(_ id: String?) {
    launchSite = id
    install = nil
  }
  func prepareInstall() {
    guard let page = installable else { return }
    install = BrowserInstall(page, tab: web)
  }
}

@MainActor final class BrowserInstall: ObservableObject, Identifiable {
  let page: SavedPage
  private weak var tab: BrowserTab?
  private let catalog = SiteLibrary()
  private var fields: Object
  @Published var name: String
  @Published var start: String
  @Published var icon: CGImage?
  @Published var existing: String?
  @Published var error: String?
  @Published var loading = true
  init(_ page: SavedPage, tab: BrowserTab) {
    self.page = page
    self.tab = tab
    name = page.title
    start = page.url.absoluteString
    fields = ["url": page.url.absoluteString, "title": page.title, "site": "preview"]
  }
  // WebKit applies the page's CSP and CORS rules. Fetch only on an explicit
  // request, with no cookies, and cap decoded bytes even for chunked replies.
  private static let read = #"""
    if (location.href !== address) return {};
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 3500);
    async function get(url, limit) {
      const target = new URL(url);
      if (target.protocol !== "https:" && target.origin !== location.origin) throw Error();
      const response = await fetch(target, {credentials:"omit",referrerPolicy:"no-referrer",signal:controller.signal});
      if (!response.ok) throw Error();
      const reader = response.body.getReader(), parts = [];
      let size = 0;
      while (true) {
        const {done,value} = await reader.read();
        if (done) break;
        if ((size += value.byteLength) > limit) { reader.cancel(); throw Error(); }
        parts.push(value);
      }
      return [response.url, new Blob(parts,{type:response.headers.get("Content-Type") || ""})];
    }
    """#
  func discover() async {
    defer { loading = false }
    guard let tab, tab.url == page.url else { return }
    let metadata =
      try? await tab.callAsyncJavaScript(
        Self.read + #"""
          const result = {};
          try {
            const link = document.querySelector('link[rel~="manifest" i]');
            if (link?.href) {
              const [source, blob] = await get(link.href, 1048576);
              result.source = source;
              result.manifest = await blob.text();
            }
          } catch {} finally { clearTimeout(timer); }
          return result;
          """#, arguments: ["address": page.url.absoluteString], in: nil,
        contentWorld: .defaultClient) as? [String: String]
    guard !Task.isCancelled else { return }
    if let metadata { fields.merge(metadata) { old, _ in old } }
    let result = catalog.request(fields)
    guard let launch = result["start"] as? String, let label = result["name"] as? String else {
      error = URLError(.badURL).localizedDescription
      return
    }
    start = launch
    name = label
    existing = result["installed"] as? String
    if let existing {
      icon = catalog.sites.first { $0.id == existing }?.icon
      return
    }
    let icons = result["icons"] as? [String] ?? []
    guard tab.url == page.url,
      let png = try? await tab.callAsyncJavaScript(
        Self.read + #"""
          try {
            const fallback = document.querySelector('link[rel~="apple-touch-icon" i],link[rel~="icon" i]')?.href;
            for (const url of [...icons, fallback, location.origin + "/favicon.ico"].filter(Boolean).slice(0,4)) {
              try {
                const [, blob] = await get(url, 8388608);
                let image;
                try { image = await createImageBitmap(blob); }
                catch {
                  const reader = new FileReader();
                  const data = await new Promise((resolve,reject) => {
                    reader.onload = () => resolve(reader.result);
                    reader.onerror = reject;
                    reader.readAsDataURL(blob);
                  });
                  image = new Image();
                  image.src = data;
                  await image.decode();
                }
                if (!image.width || !image.height) continue;
                const canvas = document.createElement("canvas");
                canvas.width = canvas.height = 256;
                const scale = 256 / Math.max(image.width,image.height);
                const w = image.width*scale, h = image.height*scale;
                canvas.getContext("2d").drawImage(image,(256-w)/2,(256-h)/2,w,h);
                image.close?.();
                return canvas.toDataURL("image/png").split(",")[1];
              } catch {}
            }
          } finally { clearTimeout(timer); }
          return "";
          """#, arguments: ["icons": icons, "address": page.url.absoluteString], in: nil,
        contentWorld: .defaultClient) as? String,
      !Task.isCancelled, let bytes = Data(base64Encoded: png),
      let source = CGImageSourceCreateWithData(bytes as CFData, nil),
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { return }
    fields["png"] = png
    icon = image
  }
  func save() -> String? {
    guard !loading else { return nil }
    if let existing { return existing }
    do { return try catalog.install(page.url.absoluteString, name: name, details: fields) } catch {
      self.error = error.localizedDescription
      return nil
    }
  }
}

struct InstallSheet: View {
  @ObservedObject var draft: BrowserInstall
  let finish: (String?) -> Void
  var body: some View {
    NavigationStack {
      Form {
        Section {
          HStack(spacing: 12) {
            if draft.loading {
              ProgressView().frame(width: 48, height: 48)
            } else if let icon = draft.icon {
              Image(decorative: icon, scale: 1).resizable().frame(width: 48, height: 48).clipShape(
                RoundedRectangle(cornerRadius: 10))
            } else {
              Image(systemName: "globe").font(.largeTitle).frame(width: 48, height: 48)
            }
            TextField("Name", text: $draft.name).disabled(draft.loading || draft.existing != nil)
          }
          LabeledContent("Opens", value: draft.start).textSelection(.enabled)
        } footer: {
          if let error = draft.error {
            Text(verbatim: error).foregroundStyle(.red)
          } else if draft.existing != nil {
            Text("This website is already in Web App.")
          } else {
            Text("Open this website in its own window from Web App.")
          }
        }
      }.formStyle(.grouped)
        .navigationTitle("Add Web App")
        #if os(iOS)
          .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { Button("Cancel") { finish(nil) } }
          ToolbarItem(placement: .confirmationAction) {
            Button(draft.existing == nil ? "Add" : "Open") {
              if let id = draft.save() { finish(id) }
            }.disabled(
              draft.loading || draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
          }
        }
    }
    #if os(macOS)
      .frame(width: 440, height: 260)
    #else
      .presentationDetents([.medium, .large])
    #endif
    .task { await draft.discover() }
  }
}
