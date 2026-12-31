#if SNAPSHOT
  import AppKit
  import SwiftUI

  // Reconcile a captured stream in a fresh native window, without a running
  // controller or user services. Capture the content view, never the desktop.
  @main
  struct Snapshot {
    @MainActor static func main() async throws {
      _ = NSApplication.shared
      // Opt in for an isolated harness process. The system preference is untouched.
      switch environment["BYO_SNAPSHOT_APPEARANCE"] {
      case "light": NSApp.appearance = NSAppearance(named: .aqua)
      case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
      default: break
      }
      if let failure = await PlaybackChecks.check() {
        print(failure)
        exit(1)
      }
      if let failure = await PlaybackChecks.controller(Library()) {
        print(failure)
        exit(1)
      }
      print("Playback and Player controller checks passed")
      if let failure = TextChecks.run() ?? DocumentChecks.routes() ?? DocumentChecks.orientation() {
        print(failure)
        exit(1)
      }
      print("Verified", Handlers.registered.count, "document types and four page orientations")
      let sample = "A🪴é"
      let offsets = Offsets(sample)
      precondition(offsets.range(1, 2) == NSRange(location: 1, length: 2))
      precondition(offsets.scalar(3) == 2)
      let document = Node([
        "kind": "text-field", "id": "text",
        "props": ["rich": true, "value": sample, "spans": "1-2 bold"],
      ])
      let field = NSTextView()
      let editor = TextSession(document)
      let host = Host()
      editor.update(host, document, field)
      editor.command("select", ["from": "1", "to": "2"])
      editor.command("format", ["style": "italic"])
      precondition(
        editor.styles(field.textStorage!.attributes(at: 1, effectiveRange: nil)) == [
          "bold", "italic",
        ])
      editor.command("replace", ["ranges": "1-2", "text": "B"])
      precondition(field.string == "ABé")
      let dir = URL(fileURLWithPath: CommandLine.arguments[1])
      let sampleField = NSTextView.scrollableTextView()
      sampleField.frame = NSRect(x: 0, y: 0, width: 360, height: 92)
      let sampleWindow = NSWindow(
        contentRect: sampleField.frame, styleMask: [.borderless], backing: .buffered, defer: false)
      sampleWindow.contentView = sampleField
      let sampleNode = Node([
        "kind": "text-field", "id": "find-sample",
        "props": ["value": "Pears and plums\n🍏 Pears and apples", "text-class": "text-[20px]"],
      ])
      let sampleSession = TextSession(sampleNode)
      sampleSession.update(host, sampleNode, sampleField.documentView as! NSTextView)
      sampleSession.command("mark", ["ranges": "0-5, 18-23"])
      sampleField.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(120))
      if let bitmap = sampleField.bitmapImageRepForCachingDisplay(in: sampleField.bounds) {
        sampleField.cacheDisplay(in: sampleField.bounds, to: bitmap)
        try bitmap.representation(using: .png, properties: [:])?.write(
          to: dir.appendingPathComponent("test-find-mac.png"))
      }
      sampleWindow.contentView = nil
      signal(SIGPIPE, SIG_IGN)
      let requested = CommandLine.arguments.dropFirst(2)
      if let home = environment["TEST_HOME"] {
        let parent = URL(fileURLWithPath: home)
        let folder = try Directory.rename(nil, in: parent, to: "First")
        let renamed = try Directory.rename(folder, in: parent, to: "Second")
        precondition(Directory.allowed(renamed, within: home))
        precondition(!Directory.allowed(parent.deletingLastPathComponent(), within: home))
        let link = parent.appendingPathComponent("outside")
        try FileManager.default.createSymbolicLink(
          at: link, withDestinationURL: parent.deletingLastPathComponent())
        precondition(!Directory.allowed(link, within: home))
        precondition(FileManager.default.fileExists(atPath: renamed.path))
        let picture = parent.appendingPathComponent("Image.png")
        precondition(Handlers.choices(picture).first == "viewer")
        precondition(Handlers.choices(picture).contains("paint"))
        let file = parent.appendingPathComponent("Orchard 🍐.txt")
        try "Pears and plums".write(to: file, atomically: true, encoding: .utf8)
        let library = Library()
        precondition(library.openDocument(file, with: "editor"))
        for _ in 0..<80 {
          if library.current.nodes.values.contains(where: { $0["value"] == "Pears and plums" }) {
            break
          }
          try await Task.sleep(for: .milliseconds(100))
        }
        precondition(library.current.nodes.values.contains { $0["value"] == "Pears and plums" })
      }
      let scrolling = Host()
      scrolling.channel = Channel()
      scrolling.apply(
        Data(
          "\u{1b}_B+scroll-view pane direction=both events=scroll { +view paper width=900 height=1200 }\n\u{1b}\\"
            .utf8))
      let scrollView = NSHostingController(
        rootView: Scroller(n: scrolling.nodes["pane"]!)
          .environmentObject(scrolling).frame(width: 320, height: 320))
      let scrollWindow = NSWindow(contentViewController: scrollView)
      scrollWindow.setContentSize(NSSize(width: 320, height: 320))
      scrollView.view.layoutSubtreeIfNeeded()
      for (message, expected) in [
        (".scroll-to pane x=100 y=320", CGPoint(x: 100, y: 320)),
        (".scroll-by pane dy=-40", CGPoint(x: 100, y: 280)),
      ] {
        scrolling.apply(Data("\u{1b}_B\(message)\n\u{1b}\\".utf8))
        for _ in 0..<30 {
          try await Task.sleep(for: .milliseconds(40))
          scrollView.view.layoutSubtreeIfNeeded()
          if scrolling.scrollOffsets["pane"] == expected { break }
        }
        let actual = scrolling.scrollOffsets["pane"] ?? .zero
        precondition(
          abs(actual.x - expected.x) < 1 && abs(actual.y - expected.y) < 1,
          "scroll \(actual) expected \(expected)")
      }
      scrollWindow.contentViewController = nil
      // A populated Table cell is hosted separately from the parent on
      // macOS. Exercise a nested widget even when no real processes arrived.
      let table = Host()
      table.channel = Channel()
      let rows =
        #"+list-view table count=1 columns="name=Name 160\nsize=Size 90 right" { +list-item row index=0 { ::name { +view inner class="flex-row w-full" { +text label content=Sample } } ::size { +text bytes content=12 } } }"#
      table.apply(Data("\u{1b}_B\(rows)\n\u{1b}\\".utf8))
      guard let spec = table.nodes["table"], table.nodes["/slot/row/name"] != nil
      else { throw CocoaError(.coderValueNotFound) }
      let tableView = NSHostingController(
        rootView: CollectionView(n: spec).environmentObject(table).frame(width: 360, height: 200))
      let tableWindow = NSWindow(contentViewController: tableView)
      tableWindow.setContentSize(NSSize(width: 360, height: 200))
      for _ in 0..<4 {
        tableView.view.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(50))
      }
      tableWindow.contentViewController = nil
      let args = requested.isEmpty ? apps.keys.sorted() : Array(requested)
      if let path = environment["TEST_HOME"] {
        print("Using temporary home", path)
      }
      for app in args {
        let host = Host()
        if environment["REPLAY"] != nil {
          host.name = app
          host.channel = Channel()
          host.apply(try Data(contentsOf: dir.appendingPathComponent(app + ".apc")))
        } else {
          if app == "audio-recorder", let home = environment["TEST_HOME"] {
            try PlaybackChecks.recording(home)
          }
          if app == "terminal" {
            let script =
              #"printf '\033[1;32mBYO terminal\033[0m\n\033[36mUnicode\033[0m  café 界\n\nInput  '; read -r line; printf '\033[33mReceived\033[0m  %s\n' "$line"; read -r done"#
            host.start(app, arguments: ["-e", "/bin/sh", "-c", script])
          } else {
            host.start(app)
          }
          try await Task.sleep(for: .milliseconds(400))
          if let window = host.window {
            host.control(window, 11, json([940, 600, false] as [Any]))
          }
          for n in host.nodes.values
          where ["source-list", "list-view", "grid-view"].contains(n.kind) && n.number("count") > 0
          {
            host.event(
              n, "range", ["first": "0", "last": String(min(100, Int(n.number("count")) - 1))])
          }
          if app == "preferences", let failure = await SourceChecks.preferences(host) {
            print(failure)
            exit(1)
          }
          if app == "reminders", let failure = await SourceChecks.reminders(host) {
            print(failure)
            exit(1)
          }
          if app == "audio-recorder", let failure = await PlaybackChecks.recorder(host) {
            print(failure)
            exit(1)
          }
          if app == "viewer" {
            let file = URL(
              fileURLWithPath: FileManager.default.currentDirectoryPath + "/assets/byo-logo.png")
            let sample = URL(fileURLWithPath: environment["TEST_HOME"]!).appendingPathComponent(
              "sample.png")
            try FileManager.default.copyItem(at: file, to: sample)
            let image = PageImage.read(sample)!
            let doc = Node([
              "id": "preview", "kind": "annotation-view", "props": ["path": sample.path],
            ])
            let destination = sample.deletingLastPathComponent().appendingPathComponent(
              "edited.png")
            host.files.allowed.insert(destination)
            let marks = "+page _ number=1 +rect _ at=\"2,2 28,28\" color=\"#ff0000\" width=2 fill"
            let response = try await host.savePage(doc, ["data": marks, "to": destination.path])
            let output = PageImage.read(destination)!
            precondition(response["flattened"] as? Bool == true && output.sizes == image.sizes)
            let before = image.image.dataProvider!.data! as Data
            let after = output.image.dataProvider!.data! as Data
            precondition(before != after)
            if let dialog = host.nodes.values.first(where: { $0.kind == "file-dialog" }) {
              host.event(dialog, "select", ["paths": destination.path])
              try await Task.sleep(for: .milliseconds(300))
            }
          }
          if app == "camera", let stage = host.nodes["stage"] {
            host.event(stage, "resize", ["width": "920", "height": "500"])
            try await Task.sleep(for: .milliseconds(450))
            precondition(host.images.buffers["pixels"] != nil)
          }
          if app == "paint", let stage = host.nodes["stage1"] {
            host.control(stage, 18, json([800, 480, 848, 648]))
            try await Task.sleep(for: .milliseconds(300))
            guard let original = host.images.buffers["pixels1"], let paper = host.nodes["paper1"]
            else { throw CocoaError(.coderReadCorrupt) }
            for (phase, x, y) in [
              ("pointerdown", 180, 320), ("pointermove", 360, 120), ("pointermove", 540, 320),
              ("pointerup", 540, 320),
            ] {
              host.event(
                paper, phase,
                [
                  "x": String(x), "y": String(y), "client-x": String(x), "client-y": String(y),
                  "button": "0",
                ])
            }
            try await Task.sleep(for: .milliseconds(300))
            precondition(host.images.buffers["pixels1"] !== original)
          }
          if app == "trails" {
            host.control(host.nodes["cove"]!, 0)
            try await Task.sleep(for: .milliseconds(200))
            precondition(host.nodes["trails"]?["route"] == "/cove")
            host.control(host.nodes["trails"]!, 5)
            try await Task.sleep(for: .milliseconds(200))
            precondition(host.nodes["trails"]?["route"] == "/")
          }
          if app == "notes", let new = host.nodes["do-new"] {
            host.control(new, 0)
            try await Task.sleep(for: .milliseconds(250))
          }
          if app == "calculator" {
            for key in ["clear", "6", "multiply", "7", "equals"] {
              guard let button = host.nodes["key-" + key] else {
                throw CocoaError(.coderValueNotFound)
              }
              host.control(button, 0)
            }
          }
          try await Task.sleep(for: .milliseconds(350))
          if app == "calculator" { precondition(host.nodes["result"]?["content"] == "42") }
        }
        if app == "screenshot" && environment["REPLAY"] == nil {
          precondition(host.captureMode == "window" && host.issue.isEmpty)
        }
        if app == "viewer", environment["REPLAY"] == nil {
          precondition(host.document?.documentName == "edited.png")
        }
        print(app, host.nodes.count, host.issue)
        fflush(stdout)
        guard host.issue.isEmpty else { continue }
        do {
          let size = NSSize(
            width: ["calculator", "minefield"].contains(app) ? 380 : 940, height: 640)
          let controller = NSHostingController(
            rootView: Shell().environmentObject(host).environmentObject(Library()).frame(
              width: size.width, height: size.height
            ).background(Color(nsColor: .windowBackgroundColor)))
          // The capture has a fixed size. Avoid negotiating the parent
          // window's intrinsic constraints during native list updates.
          controller.sizingOptions = []
          let window = NSWindow(contentViewController: controller)
          window.setContentSize(size)
          let view = controller.view
          view.layoutSubtreeIfNeeded()
          if app == "notes", environment["REPLAY"] == nil {
            for _ in 0..<10 {
              try await Task.sleep(for: .milliseconds(75))
              view.layoutSubtreeIfNeeded()
              if host.editors.values.contains(where: { $0.view?.window === window }) { break }
            }
            guard
              let field = host.editors.values.first(where: {
                $0.node.has("rich") && $0.view?.window === window
              })
            else { throw CocoaError(.coderValueNotFound) }
            let sample = "Garden plans\nPlant rosemary by the kitchen door."
            field.command("insert", ["text": sample])
            field.command("select", ["from": "0", "to": "12"])
            field.command("format", ["paragraph": "heading-1"])
            field.command("select", ["from": "19", "to": "27"])
            field.command("format", ["style": "bold"])
            field.command("select", ["from": "0", "to": "0"])
            // Notes updates the list after its debounced save.
            for _ in 0..<60 {
              if host.nodes["note-0-title"]?["content"] == "Garden plans" { break }
              try await Task.sleep(for: .milliseconds(100))
            }
            view.layoutSubtreeIfNeeded()
            precondition(host.nodes["note-0-title"]?["content"] == "Garden plans")
            precondition(host.editors[field.node.id]?.storage?.string == sample)
          }
          if app == "terminal", environment["REPLAY"] == nil {
            guard let tty = host.nodes.values.first(where: { $0.kind == "tty" }) else {
              throw CocoaError(.coderValueNotFound)
            }
            for _ in 0..<60 {
              try await Task.sleep(for: .milliseconds(60))
              view.layoutSubtreeIfNeeded()
              if host.terminal[tty.id]?.plain.contains("BYO terminal") == true { break }
            }
            guard let input = terminalInput(in: view, for: tty.id) else {
              throw CocoaError(.coderValueNotFound)
            }
            input.insertText(
              "hello from macOS\r", replacementRange: NSRange(location: NSNotFound, length: 0))
            for _ in 0..<60 {
              try await Task.sleep(for: .milliseconds(60))
              view.layoutSubtreeIfNeeded()
              if host.terminal[tty.id]?.plain.contains("Received  hello from macOS") == true {
                break
              }
            }
            precondition(
              host.terminal[tty.id]?.plain.contains("Received  hello from macOS") == true,
              host.terminal[tty.id]?.plain ?? "no terminal")
          }
          // Let SwiftUI mount asynchronous content, deliver geometry and
          // receive the controller's next frame before caching the display.
          for _ in 0..<5 {
            try await Task.sleep(for: .milliseconds(75))
            view.layoutSubtreeIfNeeded()
          }
          if app == "viewer", environment["REPLAY"] == nil {
            print(
              "Viewer document", host.document?["note"] ?? "", host.nodes["all1"]?["width"] ?? "")
          }
          guard
            let bitmap = NSBitmapImageRep(
              bitmapDataPlanes: nil, pixelsWide: Int(size.width), pixelsHigh: Int(size.height),
              bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
              colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
          else { return }
          view.cacheDisplay(in: view.bounds, to: bitmap)
          try bitmap.representation(using: .png, properties: [:])?.write(
            to: dir.appendingPathComponent(app + ".png"))
          window.contentViewController = nil
        }
      }
    }
  }
#endif
