#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI
  import ImageIO
  @MainActor extension Library {
    func checkFiles() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      let fm = FileManager.default
      let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
      let orchard = root.appendingPathComponent("Orchard", isDirectory: true)
      do {
        try fm.createDirectory(at: orchard, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        for name in ["Receipts", "Inventory", "Field Notes"] {
          try fm.createDirectory(
            at: orchard.appendingPathComponent(name), withIntermediateDirectories: false)
        }
        func write(_ name: String) throws {
          try "Pears".write(
            to: orchard.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try write("Budget.csv")
        try write("Notes.txt")
        try write(".private")
        open("explorer", arguments: [root.path])
        let host = current
        func session() -> FileSession? {
          host.directories.values.first { $0.node.kind == "file-browser" }
        }
        guard await wait({ session()?.entries.first?.name == "Orchard" }),
          let files = session(), let first = files.entries.first
        else {
          return
            "Explorer startup \(host.issue) \(session()?.folder.lastPathComponent ?? "-") \(session()?.error ?? "-")"
        }
        func menu(_ name: String) {
          if let item = host.nodes.values.first(where: {
            $0.kind == "menu-item" && $0.id.hasSuffix("-" + name)
          }) {
            host.control(item, 0)
          }
        }
        files.open(first.id)
        guard await wait({ files.entries.count == 5 }) else { return "Explorer folder" }
        menu("back")
        guard await wait({ files.entries.first?.name == "Orchard" }) else { return "Explorer back" }
        menu("forward")
        guard await wait({ files.entries.count == 5 }),
          let note = files.entries.first(where: { $0.name == "Notes.txt" })
        else { return "Explorer forward" }
        files.selected = [note.id]
        menu("rename")
        guard await wait({ files.editing && files.filename == "Notes.txt" }) else {
          return "Explorer rename menu"
        }
        let renamed = "Harvest 🍐.txt"
        files.filename = renamed
        files.commit()
        guard
          await wait({
            files.entries.contains { $0.name == renamed }
              && files.selected.first?.lastPathComponent == renamed
          }),
          !fm.fileExists(atPath: note.id.path),
          try String(contentsOf: orchard.appendingPathComponent(renamed), encoding: .utf8)
            == "Pears"
        else {
          return
            "Explorer rename \(files.error) \(files.entries.map(\.name)) selected \(files.selected.map(\.lastPathComponent))"
        }
        try write("Schedule.txt")
        guard await wait({ files.entries.count == 6 }) else { return "Explorer watcher" }
        files.search = "harV"
        guard files.filtered.map(\.name) == [renamed] else { return "Explorer search" }
        files.search = ""
        files.command("hidden")
        guard await wait({ files.entries.count == 7 }) else { return "Explorer hidden" }
        files.command("hidden")
        guard await wait({ files.entries.count == 6 }) else { return "Explorer hidden reset" }
        try await Task.sleep(for: .milliseconds(850))
        #if os(macOS)
          if let path = environment["BYO_POINTER_CAPTURE"],
            let view = host.desktopWindow?.contentView,
            let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
          {
            view.cacheDisplay(in: view.bounds, to: bitmap)
            try bitmap.representation(using: .png, properties: [:])?.write(
              to: URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(
                "mac-explorer.png"))
          }
        #else
          if let window = sceneWindow {
            let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
              window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }
            try image.pngData()?.write(
              to: fm.temporaryDirectory.appendingPathComponent("byo-explorer.png"))
          }
        #endif
        menu("duplicate")
        guard
          await wait({
            files.entries.count == 7
              && files.selected.first?.lastPathComponent == "Harvest 🍐 copy.txt"
          }),
          try String(
            contentsOf: orchard.appendingPathComponent("Harvest 🍐 copy.txt"), encoding: .utf8)
            == "Pears"
        else {
          return
            "Explorer duplicate \(files.error) \(files.operationError) entries=\(files.entries.map(\.name)) selected=\(files.selected.map(\.lastPathComponent)) history=\(files.operations.undo.count)"
        }
        for (action, mode) in [
          ("columns", "columns"), ("tree", "tree"), ("list", "list"), ("icons", "grid"),
        ] {
          menu(action)
          guard await wait({ files.options.mode == mode }) else { return "Explorer mode " + action }
          try await Task.sleep(for: .milliseconds(220))
          guard files.selected.first?.lastPathComponent == "Harvest 🍐 copy.txt" else {
            return "Explorer selection " + mode
          }
        }
        let ops = files.operations
        #if os(macOS)
          let board = NSPasteboard.withUniqueName()
          defer { board.releaseGlobally() }
        #else
          let board = UIPasteboard.withUniqueName()
          defer { UIPasteboard.remove(withName: board.name) }
        #endif
        let trash = root.appendingPathComponent("Recovered", isDirectory: true)
        try fm.createDirectory(at: trash, withIntermediateDirectories: false)
        ops.clipboard = FileClipboard(board)
        ops.testTrash = trash
        defer {
          ops.clipboard = .shared
          ops.testTrash = nil
        }
        func run(_ command: String, _ done: () -> Bool) async -> Bool {
          files.command(command)
          return await wait({
            !ops.busy && !files.loading && files.operationError.isEmpty && done()
          })
        }
        let copy = orchard.appendingPathComponent("Harvest 🍐 copy.txt")
        guard await run("undo", { !fm.fileExists(atPath: copy.path) && files.entries.count == 6 }),
          await run("redo", { files.selected.first?.lastPathComponent == copy.lastPathComponent })
        else { return "Explorer duplicate history " + files.operationError }
        files.command("copy")
        let numbered = orchard.appendingPathComponent("Harvest 🍐 copy 2.txt")
        guard
          await run(
            "paste", { files.selected.first?.lastPathComponent == numbered.lastPathComponent }),
          try String(contentsOf: numbered, encoding: .utf8) == "Pears",
          try String(contentsOf: copy, encoding: .utf8) == "Pears"
        else { return "Explorer paste conflict " + files.operationError }
        files.command("cut")
        let shelf = orchard.appendingPathComponent("Inventory", isDirectory: true)
        let moved = shelf.appendingPathComponent(numbered.lastPathComponent)
        files.navigate(shelf)
        guard
          await run(
            "paste", { fm.fileExists(atPath: moved.path) && !fm.fileExists(atPath: numbered.path) }),
          await run(
            "undo", { !fm.fileExists(atPath: moved.path) && fm.fileExists(atPath: numbered.path) }),
          await run("redo", { files.selected.first?.lastPathComponent == moved.lastPathComponent }),
          await run("trash", { !fm.fileExists(atPath: moved.path) }),
          await run("undo", { fm.fileExists(atPath: moved.path) }),
          try String(contentsOf: moved, encoding: .utf8) == "Pears"
        else { return "Explorer move history " + files.operationError }
        let saved = try FileReference(moved)
        let protected = shelf.appendingPathComponent("Protected.txt")
        try fm.moveItem(at: moved, to: protected)
        try "Replacement".write(to: moved, atomically: true, encoding: .utf8)
        do {
          _ = try FileChange(source: saved, destination: nil).reverse(
            within: root.path, trash: trash)
          return "Explorer moved a replacement"
        } catch {}
        do {
          _ = try FileChange(source: FileReference(protected), destination: moved).reverse(
            within: root.path, trash: trash)
          return "Explorer overwrote a replacement"
        } catch {}
        guard try String(contentsOf: moved, encoding: .utf8) == "Replacement",
          try String(contentsOf: protected, encoding: .utf8) == "Pears"
        else { return "Explorer conflict preservation" }
        #if os(macOS)
          board.clearContents()
          board.setString("Orchard 🍐", forType: .string)
        #else
          board.string = "Orchard 🍐"
        #endif
        guard await run("paste", { files.selected.first?.lastPathComponent == "Text.txt" }),
          try String(contentsOf: shelf.appendingPathComponent("Text.txt"), encoding: .utf8)
            == "Orchard 🍐"
        else { return "Explorer text paste " + files.operationError }
        files.edit(files.selected.first)
        files.filename = "Fruit.txt"
        files.commit()
        guard await wait({ files.selected.first?.lastPathComponent == "Fruit.txt" }),
          await run("undo", { files.selected.first?.lastPathComponent == "Text.txt" }),
          await run("redo", { files.selected.first?.lastPathComponent == "Fruit.txt" })
        else { return "Explorer rename history " + files.operationError }
        #if os(macOS)
          let image = NSImage(size: NSSize(width: 4, height: 4), flipped: false) { rect in
            NSColor.systemGreen.setFill()
            rect.fill()
            return true
          }
          board.clearContents()
          board.writeObjects([image])
        #else
          board.image = UIGraphicsImageRenderer(size: CGSize(width: 4, height: 4)).image {
            context in
            UIColor.systemGreen.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 4, height: 4))
          }
        #endif
        guard await run("paste", { files.selected.first?.lastPathComponent == "Image.png" }),
          let source = CGImageSourceCreateWithURL(
            shelf.appendingPathComponent("Image.png") as CFURL, nil),
          CGImageSourceCreateImageAtIndex(source, 0, nil) != nil
        else { return "Explorer image paste " + files.operationError }
        let archive = orchard.appendingPathComponent("Receipts", isDirectory: true)
        let imageURL = shelf.appendingPathComponent("Image.png")
        let exported = archive.appendingPathComponent("Image.png")
        guard files.accept([FileDrag(urls: [imageURL])], into: archive),
          await wait({ !ops.busy && fm.fileExists(atPath: exported.path) }),
          fm.fileExists(atPath: imageURL.path),
          await run("undo", { !fm.fileExists(atPath: exported.path) })
        else { return "Explorer external drop " + files.operationError }
        let token = try await LocalDrags.shared.begin([imageURL])
        let drag = try await LocalDrags.shared.take(token)
        guard files.accept([drag], into: archive),
          await wait({ !ops.busy && fm.fileExists(atPath: exported.path) }),
          !fm.fileExists(atPath: imageURL.path),
          await run(
            "undo",
            { fm.fileExists(atPath: imageURL.path) && !fm.fileExists(atPath: exported.path) })
        else { return "Explorer local drop " + files.operationError }
        do {
          _ = try await LocalDrags.shared.take(token)
          return "Explorer reused an expired drag"
        } catch {}
        let dropID = "test-drop-" + UUID().uuidString
        host.files.drops[dropID] = IncomingDrop(
          receiver: files.node.id, fields: [:], urls: [imageURL], text: imageURL.absoluteString,
          accepted: true)
        host.message(["kind": "drop", "target": files.node.id, "props": ["drag": dropID]])
        guard host.files.drops[dropID] == nil else { return "unconsumed Explorer drag" }
        guard await wait({ !ops.busy && files.selected.first?.lastPathComponent == "Image 2.png" })
        else {
          return "Explorer forwarded tab drop " + files.operationError
        }
        files.close()
        return nil
      } catch { return "Explorer fixture \(error)" }
    }
  }
#endif
