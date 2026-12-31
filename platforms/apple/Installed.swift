import SwiftUI

/// The other apps, each of which is a bundle that the system knows. Whatever
/// one of them asks for goes through the system, as between any two apps.
@MainActor enum Installed {
  static func identifier(_ app: String) -> String { catalog[app]?["StartupWMClass"] ?? "" }

  /// The addresses that our apps open themselves, such as `help:`
  static let schemes: Set<String> = Set(
    catalog.values.flatMap { ($0["MimeType"] ?? "").split(separator: ";") }
      .filter { $0.hasPrefix("x-scheme-handler/") }
      .map { $0.dropFirst("x-scheme-handler/".count).lowercased() })
  static func owns(_ url: URL) -> Bool {
    guard let application, let scheme = url.scheme?.lowercased() else { return false }
    let own = (catalog[application]?["MimeType"] ?? "").split(separator: ";")
    return own.contains(Substring("x-scheme-handler/" + scheme))
  }

  #if os(macOS)
    static func url(_ app: String) -> URL? {
      guard let name = catalog[app]?["Name"], !identifier(app).isEmpty else { return nil }
      // Those next to this one are of the same version.
      let next = Bundle.main.bundleURL.deletingLastPathComponent()
        .appendingPathComponent(name + ".app")
      if Bundle(url: next)?.bundleIdentifier == identifier(app) { return next }
      return NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier(app))
    }
    static func has(_ app: String) -> Bool { url(app) != nil }
  #else
    // iOS doesn't say which apps there are. Opening one tells if it is there.
    static func has(_ app: String) -> Bool { !identifier(app).isEmpty }
  #endif

  static func open(
    _ app: String, documents: [URL] = [], arguments: [String] = [],
    failed: @escaping @MainActor (String) -> Void
  ) {
    let missing = "“\(applicationTitle(app))” isn’t installed."
    #if os(macOS)
      guard let bundle = url(app) else {
        failed(missing)
        return
      }
      let options = NSWorkspace.OpenConfiguration()
      options.arguments = arguments
      // Arguments only reach a new process, such as another website.
      options.createsNewApplicationInstance = !arguments.isEmpty
      let done: @Sendable (NSRunningApplication?, Error?) -> Void = { _, error in
        guard let text = error?.localizedDescription else { return }
        Task { @MainActor in failed(text) }
      }
      if documents.isEmpty {
        NSWorkspace.shared.openApplication(
          at: bundle, configuration: options, completionHandler: done)
      } else {
        NSWorkspace.shared.open(
          documents, withApplicationAt: bundle, configuration: options, completionHandler: done)
      }
    #else
      var address = URLComponents()
      address.scheme = identifier(app).lowercased()
      address.host = "open"
      address.queryItems = arguments.map { URLQueryItem(name: "argument", value: $0) }
      guard documents.isEmpty, let url = address.url else {
        failed(missing)
        return
      }
      UIApplication.shared.open(url) { opened in if !opened { failed(missing) } }
    #endif
  }

  /// What another of our apps asks this one for when it opens it on iOS
  static func arguments(_ url: URL) -> [String]? {
    guard let application, url.scheme?.lowercased() == identifier(application).lowercased() else {
      return nil
    }
    let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
    return items.filter { $0.name == "argument" }.compactMap(\.value)
  }
}
