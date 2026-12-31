#if os(iOS)
  import SwiftUI
  import UIKit

  // Each window owns its selection. The embedded controller libraries keep
  // one pair of streams per app, so the process owns the controller pool.
  struct MobileRequest: Codable, Hashable {
    let id: UUID
    let app: String
    init(_ app: String) {
      self.id = UUID()
      self.app = app
    }
  }

  @MainActor final class MobileSessions {
    static let shared = MobileSessions()
    var running: [String: Host] = [:]
    var launched = false
  }

  struct MobileScene: View {
    let request: MobileRequest?
    @StateObject private var library = Library()
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow
    var body: some View {
      let host = library.current
      Shell().focusedSceneObject(host).environmentObject(host).environmentObject(library)
        .id(ObjectIdentifier(host))
        .background(WindowAnchor(library: library))
        .onOpenURL { url in library.receiveDocument(url) }
        .onAppear {
          signal(SIGPIPE, SIG_IGN)
          library.createWindow = { [openWindow] app in
            openWindow(id: "mobile", value: MobileRequest(app))
          }
          if let request {
            library.closeWindow = { [dismissWindow] in dismissWindow(id: "mobile", value: request) }
          }
          guard !library.launched else { return }
          library.launched = true
          let first = !MobileSessions.shared.launched
          MobileSessions.shared.launched = true
          #if targetEnvironment(simulator)
            if first && ProcessInfo.processInfo.environment["BYO_SIMULATOR_TEST"] == "1" {
              Task { await library.smokeTest() }
              return
            }
          #endif
          let initial = first ? ProcessInfo.processInfo.environment["BYO_APP"] : nil
          library.open(initial ?? request?.app ?? "")
        }
    }
  }

  private struct WindowAnchor: UIViewRepresentable {
    @Environment(\.reading) private var reading
    let library: Library
    final class Anchor: UIView {
      weak var library: Library?
      var highContrast = false
      func applyContrast() {
        guard let window else { return }
        if highContrast {
          window.traitOverrides.accessibilityContrast = .high
        } else if window.traitOverrides.contains(UITraitAccessibilityContrast.self) {
          window.traitOverrides.remove(UITraitAccessibilityContrast.self)
        }
      }
      override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        library?.current.refreshDisplays()
      }
      override func didMoveToWindow() {
        super.didMoveToWindow()
        if let window {
          library?.sceneWindow = window
          library?.current.refreshDisplays()
        }
        applyContrast()
      }
    }
    func makeUIView(context: Context) -> Anchor {
      let anchor = Anchor()
      anchor.isUserInteractionEnabled = false
      anchor.library = library
      return anchor
    }
    func updateUIView(_ view: Anchor, context: Context) {
      guard view.highContrast != reading.highContrast else { return }
      view.highContrast = reading.highContrast
      DispatchQueue.main.async { [weak view] in view?.applyContrast() }
    }
  }

  extension Library {
    func owner(of key: String) -> Library? {
      guard let session = MobileSessions.shared.running[key],
        let owner = session.owner, owner.current === session,
        let scene = owner.sceneWindow?.windowScene, scene.activationState != .unattached,
        UIApplication.shared.connectedScenes.contains(scene),
        UIApplication.shared.openSessions.contains(where: {
          $0.persistentIdentifier == scene.session.persistentIdentifier
        })
      else { return nil }
      return owner
    }

    func activate(_ other: Library) {
      guard let scene = other.sceneWindow?.windowScene else { return }
      UIApplication.shared.activateSceneSession(
        for: UISceneSessionActivationRequest(session: scene.session)
      ) {
        [weak self] error in
        self?.current.issue = error.localizedDescription
      }
    }

    func separate(_ app: String) {
      guard app.isEmpty || apps[app] != nil else { return }
      if let owner = owner(of: app) { activate(owner) } else { createWindow?(app) }
    }
  }

  extension Host {
    func presenter() -> UIViewController? {
      guard let owner, owner.current === self else { return nil }
      var vc = owner.sceneWindow?.rootViewController
      while let top = vc?.presentedViewController { vc = top }
      return vc
    }
  }
#endif
