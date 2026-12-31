#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import WebKit

  @MainActor extension Library {
    func checkSite(_ port: UInt16) async -> String? {
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<200 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(75))
        }
        return false
      }
      let root = "http://127.0.0.1:\(port)"
      let launch = root + "/garden/home"
      open("browser")
      let host = current
      guard let browser = host.browser else { return "browser startup" }
      let tab = browser.web
      browser.add(privateTab: true)
      browser.web.load(URLRequest(url: URL(string: root + "/intro")!))
      guard
        await wait({ browser.web.title == "Home" && !browser.web.isLoading && !browser.loading })
      else { return "private navigation" }
      browser.prepareInstall()
      guard browser.install == nil else { return "private install" }
      browser.close()
      guard browser.web === tab else { return "regular tab" }

      tab.load(URLRequest(url: URL(string: root + "/intro")!))
      guard
        await wait({
          tab.window != nil && tab.title == "Home" && !tab.isLoading && browser.installable != nil
        })
      else { return "page " + (browser.issue ?? "") }
      #if os(iOS)
        var diagnostic = "missing field"
        func addressSelected(_ view: UIView) -> Bool {
          if let field = view as? UITextField {
            diagnostic =
              "field " + (field.text ?? "-") + " focus=" + String(field.isFirstResponder)
              + " selection="
              + String(field.selectedTextRange.map { field.text(in: $0)?.count ?? -1 } ?? -2)
          }
          if let field = view as? UITextField, field.isFirstResponder,
            field.text == root + "/intro",
            let range = field.selectedTextRange, field.text(in: range) == field.text
          {
            return true
          }
          return view.subviews.contains(where: addressSelected)
        }
        guard let window = sceneWindow else { return "scene" }
        browser.focusAddress()
        guard await wait({ addressSelected(window) }) else {
          return "address selection " + browser.text + " " + diagnostic + " request="
            + String(browser.addressRequest != nil)
        }
        window.endEditing(true)
        try? await Task.sleep(for: .milliseconds(450))
      #endif
      browser.prepareInstall()
      guard let draft = browser.install, await wait({ !draft.loading }),
        draft.name == "Garden Journal", draft.start == launch, draft.icon != nil,
        draft.existing == nil
      else {
        return "manifest " + (browser.install?.name ?? "?") + " " + (browser.install?.start ?? "?")
          + " " + (browser.install?.error ?? "")
      }
      try? await Task.sleep(for: .milliseconds(750))
      #if os(macOS)
        guard let sheet = host.desktopWindow?.attachedSheet else { return "site sheet" }
        if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty {
          guard
            let data = try? windowImage(sheet, background: .windowBackgroundColor).representation(
              using: .png, properties: [:])
          else { return "capture" }
          try? data.write(to: URL(fileURLWithPath: path))
        }
      #else
        guard sceneWindow?.rootViewController?.presentedViewController != nil else {
          return "site sheet"
        }
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          guard await wait({ FileManager.default.fileExists(atPath: file.path + ".captured") })
          else { return "capture" }
        }
      #endif
      draft.name = "My Garden"
      guard let id = draft.save(), let saved = SiteLibrary().sites.first(where: { $0.id == id }),
        saved.icon != nil, saved.name == draft.name, saved.url == launch
      else { return "store " + (draft.error ?? "") }
      let existing = BrowserInstall(draft.page, tab: tab)
      await existing.discover()
      guard existing.existing == id, existing.name == "My Garden", existing.save() == id else {
        return "duplicate install"
      }
      return nil
    }

    /// The bundle for websites, with the one that the check above has installed
    func checkInstalledSite(_ port: UInt16) async -> String? {
      let root = "http://127.0.0.1:\(port)"
      guard let site = SiteLibrary().sites.first else { return "no installed site" }
      open("web-app", arguments: [site.id])
      for _ in 0..<200 {
        let ready =
          current.nodes.values.contains {
            $0.kind == "web-view" && $0["url"] == root + "/garden/home"
              && $0["scope"] == root + "/garden/"
          }
          && current.webDocuments.values.contains {
            $0.web.title == "Garden Calendar" && $0.finished
          }
        if ready { return nil }
        try? await Task.sleep(for: .milliseconds(75))
      }
      return "web app launch " + current.issue + " " + String(current.webDocuments.count)
    }
  }
#endif
