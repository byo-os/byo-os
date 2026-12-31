#if os(iOS)
  import SwiftUI
  import UIKit

  struct MobileScene: View {
    @ObservedObject var library: Library
    var body: some View {
      let host = library.current
      Shell().focusedSceneObject(host).environmentObject(host).environmentObject(library)
        .id(ObjectIdentifier(host))
        .background(WindowAnchor(library: library))
        .onOpenURL { library.receive($0) }
        .onAppear {
          guard !library.launched, let application else { return }
          library.launched = true
          #if targetEnvironment(simulator)
            if requestedCheck != nil { Task { await library.runCheck() } }
          #endif
          // A document or an address that this was opened with comes right after.
          Task { @MainActor in
            #if targetEnvironment(simulator)
              guard Library.opensApp else { return }
            #endif
            if library.current.name.isEmpty { library.open(application) }
          }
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

  extension Host {
    func presenter() -> UIViewController? {
      guard let owner, owner.current === self else { return nil }
      var vc = owner.sceneWindow?.rootViewController
      while let top = vc?.presentedViewController { vc = top }
      return vc
    }
  }
#endif
