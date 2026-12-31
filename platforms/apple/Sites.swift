import ImageIO
import SwiftUI

/// The only two apps that the host knows by name. BYO/OS shows websites with
/// an engine of its own, and here the system has another one: the browser is a
/// window of the host, and websites that are apps are chosen from a list if
/// there is no shortcut. See `WEB` in build.py.
enum WebShell: String {
  case browser
  case site = "web-app"
}

/// Web App normally starts with an installed ID from a desktop shortcut.
/// A native launch without an ID needs a way to choose one.
@MainActor final class SiteLibrary: ObservableObject {
  struct Site: Identifiable {
    let id, name, url: String
    private let iconPath: String?
    init?(_ fields: [String: String]) {
      guard let id = fields["id"], let name = fields["name"], let url = fields["url"] else {
        return nil
      }
      self.id = id
      self.name = name
      self.url = url
      iconPath = fields["icon"]
    }
    var icon: CGImage? {
      if let path = iconPath, FileManager.default.fileExists(atPath: path),
        let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)
      {
        return CGImageSourceCreateThumbnailAtIndex(
          source, 0,
          [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 128,
          ] as CFDictionary)
      } else {
        return nil
      }
    }
  }
  @Published var sites: [Site] = []
  private let bridge = Channel()
  init() { reload() }
  func reload() {
    #if !SNAPSHOT
      let rows = request(["site": "list"])["sites"] as? [[String: String]] ?? []
      sites = rows.compactMap(Site.init).sorted {
        $0.name.localizedStandardCompare($1.name) == .orderedAscending
      }
    #endif
  }
  func request(_ fields: Object) -> Object {
    guard let result = bridge.exchange(Data(json(fields).utf8), feed: false),
      let answer = try? JSONSerialization.jsonObject(with: result) as? Object
    else { return [:] }
    return answer
  }
  static let changed = Notification.Name("BYOSitesChanged")
  func install(_ address: String, name: String, details: Object = [:]) throws -> String {
    let url = address.contains("://") ? address : "https://" + address
    let result = request(
      details.merging(["site": "install", "name": name, "url": url]) { _, new in new })
    guard let id = result["id"] as? String else {
      if let error = result["error"] as? String {
        throw NSError(domain: "BYO", code: 1, userInfo: [NSLocalizedDescriptionKey: error])
      }
      throw URLError(.badURL)
    }
    reload()
    NotificationCenter.default.post(name: Self.changed, object: self)
    return id
  }
}

struct SiteChooser: View {
  @EnvironmentObject var library: Library
  @ObservedObject var catalog: SiteLibrary
  @State private var adding = false
  @State private var address = ""
  @State private var name = ""
  @State private var error = ""
  var body: some View {
    List(catalog.sites) { site in
      Button {
        library.open(WebShell.site.rawValue, arguments: [site.id])
      } label: {
        Label {
          VStack(alignment: .leading) {
            Text(site.name)
            Text(site.url).foregroundStyle(.secondary).font(.caption).lineLimit(1)
          }
        } icon: {
          if let icon = site.icon {
            Image(decorative: icon, scale: 1).resizable().frame(width: 32, height: 32).clipShape(
              RoundedRectangle(cornerRadius: 7))
          } else {
            Image(systemName: "globe")
          }
        }
      }.buttonStyle(.plain)
    }
    .overlay {
      if catalog.sites.isEmpty {
        ContentUnavailableView {
          Label("No Web Apps", systemImage: "globe")
        } description: {
          Text("Save a website to open it in its own window.")
        } actions: {
          Button("Add Web App") { adding = true }
        }
      }
    }
    .onAppear { catalog.reload() }
    .onReceive(NotificationCenter.default.publisher(for: SiteLibrary.changed)) { _ in
      catalog.reload()
    }
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Button("Add Web App", systemImage: "plus") { adding = true }
      }
    }
    .sheet(isPresented: $adding) {
      NavigationStack {
        Form {
          TextField("https://example.com", text: $address)
            .autocorrectionDisabled()
            #if os(iOS)
              .keyboardType(.URL).textInputAutocapitalization(.never)
            #endif
          TextField("Name (optional)", text: $name)
          if !error.isEmpty { Text(error).foregroundStyle(.red) }
        }.formStyle(.grouped)
          .navigationTitle("Add Web App")
          .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { adding = false } }
            ToolbarItem(placement: .confirmationAction) {
              Button("Add") {
                do {
                  _ = try catalog.install(
                    address.trimmingCharacters(in: .whitespacesAndNewlines), name: name)
                  adding = false
                  name = ""
                  address = ""
                  error = ""
                } catch { self.error = error.localizedDescription }
              }.disabled(address.isEmpty)
            }
          }
      }.frame(minWidth: 300, minHeight: 220)
        #if os(iOS)
          .presentationDetents([.medium, .large])
        #endif
    }
  }
}
