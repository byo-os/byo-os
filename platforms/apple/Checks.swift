#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  /// All that the host has for tests: `check.py` starts the bundle of an app
  /// with the name of a check in BYO_CHECK, which runs inside of that app.
  @MainActor extension Library {
    static let phase = environment["BYO_CHECK_PHASE"] ?? ""

    /// Most checks open the app themselves, with something in it.
    static var opensApp: Bool { ["startup", "document"].contains(requestedCheck ?? "startup") }

    func runCheck() async {
      let name = requestedCheck ?? ""
      let issue = await check(name)
      #if os(macOS)
        print(issue.map { "Failed " + $0 } ?? "Passed " + name)
        fflush(stdout)
        exit(issue == nil ? 0 : 1)
      #else
        let result = issue.map { "failed " + $0 } ?? "passed"
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
        try? result.write(to: file, atomically: true, encoding: .utf8)
      #endif
    }

    private func check(_ name: String) async -> String? {
      switch name {
      case "alerts": return await checkAlerts()
      case "appearance", "sorting", "sorted", "following", "editing":
        return await checkSettings(name)
      case "audio": return await checkAudioDevices()
      case "browser", "downloads", "site": return await checkBrowser()
      case "calendar": return await checkCalendar()
      case "calculations": return await checkCalculations()
      case "characters": return await checkCharacters()
      case "clipboard": return await checkClipboard()
      case "colors": return await checkColors()
      case "contacts": return await checkContacts()
      case "crop": return await checkCrop()
      case "devices": return await checkDevices()
      case "draft": return await checkDraft()
      case "fields": return await checkFields()
      case "files": return await checkFiles()
      case "fonts": return await checkFontBook()
      case "grid": return await checkGrid()
      case "letters": return await checkLetters()
      case "mail": return await checkMail()
      case "menus": return await checkPopups()
      case "notices": return await checkNotices()
      case "numbers": return await checkNumbers()
      case "paint": return await checkPaintClipboard()
      case "pdf", "sign": return await checkPDFMarks()
      case "pixels": return await checkPixels()
      case "pointer": return await checkPointer()
      case "preview": return await checkDocumentPreview()
      case "print": return await checkPrint()
      case "prose": return await checkLinks()
      case "reaction": return await checkReaction()
      case "reader": return await checkReader(Self.phase)
      case "reminders": return await checkReminders(Self.phase)
      case "rich-copy": return await checkRichCopy()
      case "secret": return await checkSecretCopy()
      case "site-app":
        guard let port = environment["BYO_SITE_PORT"].flatMap(UInt16.init) else { return "port" }
        return await checkInstalledSite(port)
      case "startup": return await checkStartup()
      case "table": return await checkTable()
      case "tasks": return await checkTasks()
      case "terminal":
        if let issue = await checkTerminalKeys() { return issue }
        #if os(iOS)
          return await checkTerminalInput()
        #else
          return nil
        #endif
      case "wrap": return await checkWrap()
      #if os(macOS)
        case "document": return await checkExternalDocument()
        case "sidebar": return await checkSidebar()
        case "window": return await checkWindow()
      #else
        case "calculator": return await checkCalculator()
        case "canvas": return await checkCanvas()
        case "character-search": return await checkCharacterSearch()
        case "editor": return await checkEditor()
        case "html": return await checkUntrusted()
        case "local-page": return await checkBrowserFile()
        case "playback":
          if let issue = await PlaybackChecks.check() { return issue }
          return await PlaybackChecks.controller(self)
        case "recording": return await RecordingChecks.check(self)
        case "screenshot": return await checkScreenshot()
        case "sidebars": return await checkSidebars()
        case "task-lists":
          open("reminders")
          return await SourceChecks.reminders(current)
        case "trails": return await checkTrails()
        case "units": return await checkUnits()
        case "viewer": return await checkViewer()
      #endif
      default: return "There is no check " + name
      }
    }

    /// Any app: it shows a window of its own, and has nothing to say against it.
    private func checkStartup() async -> String? {
      guard let application else { return "no app in the bundle" }
      open(application)
      let host = current
      func isShown() -> Bool {
        host.window != nil || host.browser != nil || host.sites != nil || host.captureMode != nil
          || !host.pendingDialogs.isEmpty
      }
      for _ in 0..<150 where !isShown() && host.issue.isEmpty {
        try? await Task.sleep(for: .milliseconds(100))
      }
      guard isShown() else { return application + " has no window. " + host.issue }
      try? await Task.sleep(for: .milliseconds(700))
      guard host.issue.isEmpty else { return host.issue }
      guard
        Bundle.main.bundleIdentifier == Installed.identifier(application)
          || application.isEmpty || apps[application]?.isEmpty == true
      else { return "identifier " + (Bundle.main.bundleIdentifier ?? "") }
      #if os(macOS)
        let title = Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? ""
        guard let menus = NSApp.mainMenu?.items, let own = menus.first?.submenu else {
          return "no menus"
        }
        guard own.items.contains(where: { $0.title.contains(title) }),
          !menus.contains(where: { $0.title == "Applications" })
        else { return "menus " + menus.map(\.title).joined(separator: ", ") }
        guard NSApp.windows.contains(where: { $0.isVisible && $0.canBecomeMain }) else {
          return "no window on the screen"
        }
        if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
          let window = host.desktopWindow
        {
          guard
            let data = try? await composedImage(window).representation(
              using: .png, properties: [:])
          else { return "capture" }
          try? data.write(to: URL(fileURLWithPath: path))
        }
      #else
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .seconds(2))
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          for _ in 0..<100
          where !FileManager.default.fileExists(atPath: file.path + ".captured") {
            try? await Task.sleep(for: .milliseconds(100))
          }
        }
      #endif
      return nil
    }
  }
#endif
