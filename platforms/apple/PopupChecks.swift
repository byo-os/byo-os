#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkPopups() async -> String? {
      func wait(attempts: Int = 120, _ test: () -> Bool) async -> Bool {
        for _ in 0..<attempts {
          if test() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      let test = Host()
      func add(_ kind: String, _ id: String, _ props: Object = [:], _ children: [String] = []) {
        test.nodes[id] = Node(["kind": kind, "id": id, "props": props, "children": children])
      }
      add("popup", "pop", ["menu": "ref"], ["proxy", "sub"])
      add("menu", "ref", [:], ["disabled", "line"])
      add("menu-item", "disabled", ["disabled": true])
      add("menu-item", "line", ["type": "separator"])
      add("menu-item", "proxy", ["type": "item", "from": "real"])
      add("menu-item", "real", ["checked": true])
      add("menu-item", "sub", ["type": "menu", "from": "ref"], ["other"])
      add("menu-item", "other", ["danger": true])
      let items = test.popupItems(test.nodes["pop"]!)
      guard items.map({ $0.node.id }) == ["disabled", "line", "real", "sub"], items[0].disabled,
        items[1].separator, items[2].node.has("checked"), items[3].children.count == 3
      else { return "popup references" }
      open("notes")
      let notes = current
      guard await wait({ notes.nodes["menu-new"] != nil || notes.nodes["do-new"] != nil }),
        let new = notes.nodes["do-new"] ?? notes.nodes["menu-new"]
      else { return "notes menu " + notes.issue }
      try? await Task.sleep(for: .milliseconds(450))
      notes.control(new, 0)
      try? await Task.sleep(for: .milliseconds(750))
      func debugEditors() -> String {
        notes.editors.map {
          "\($0.key) window=\($0.value.view?.window != nil) length=\($0.value.storage?.length ?? -1)"
        }.joined(separator: ",")
      }
      guard
        await wait({
          notes.editors.values.contains { $0.view?.window != nil && $0.node.has("rich") }
            && notes.nodes["do-styles"] != nil
        }),
        let field = notes.editors.values.first(where: {
          $0.view?.window != nil && $0.node.has("rich")
        }),
        let styles = notes.nodes["do-styles"]
      else {
        #if os(macOS)
          return "notes text " + debugEditors()
            + " visible=\(notes.desktopWindow?.isVisible == true) count=\(notes.textSurfaces.values.map { $0.count })"
        #else
          return "notes text " + debugEditors()
        #endif
      }

      field.command("insert", ["text": "Orchard"])
      field.command("select", ["by": "all"])
      #if os(macOS)
        var selected = false
        var trackedRow = false
        // An inactive window can lose tracking before the cancellation timer fires.
        let observer = NotificationCenter.default.addObserver(
          forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main
        ) { notification in
          MainActor.assumeIsolated {
            guard let menu = notification.object as? NSMenu, menu === notes.popup?.menu else {
              return
            }
            if !selected,
              let index = menu.items.firstIndex(where: {
                $0.representedObject as? String == "pop-bold"
              })
            {
              selected = true
              menu.performActionForItem(at: index)
            }
            if menu.items.contains(where: { $0.representedObject as? String == "pop-duplicate" }) {
              trackedRow = true
            }
          }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        let timer = Timer(timeInterval: 0.05, repeats: true) { _ in
          MainActor.assumeIsolated {
            guard let menu = notes.popup?.menu else { return }
            if selected {
              trackedRow =
                trackedRow
                || menu.items.contains {
                  $0.representedObject as? String == "pop-duplicate"
                }
              menu.cancelTracking()
              return
            }
            if let index = menu.items.firstIndex(where: {
              $0.representedObject as? String == "pop-bold"
            }) {
              selected = true
              menu.performActionForItem(at: index)
            }
            menu.cancelTracking()
          }
        }
        RunLoop.main.add(timer, forMode: .eventTracking)
        defer { timer.invalidate() }
      #endif
      #if os(macOS)
        // Let the controller consume the selection change first. AppKit can
        // dismiss a new menu when the toolbar updates in an inactive window.
        guard await wait({ field.selection.length == 7 && notes.desktopWindow?.isVisible == true })
        else { return "notes selection " + debugEditors() }
        for _ in 0..<3 {
          notes.control(notes.nodes[styles.id] ?? styles, 0)
          if await wait(attempts: 40, { selected }) || notes.popup != nil || NSApp.isActive {
            break
          }
        }
      #else
        guard
          let trigger = notes.popupMarkers[styles.id]?.allObjects.first(where: { $0.window != nil })
            as? UIButton
        else {
          return "missing UIKit toolbar button"
        }
        trigger.sendActions(for: .primaryActionTriggered)
      #endif
      #if os(iOS)
        guard await wait({ notes.popup?.shown == true }), let popup = notes.popup else {
          return "UIKit popup " + String(describing: notes.popup?.items.count) + " "
            + String(describing: notes.popup?.button?.attempted) + " "
            + String(describing: notes.popup?.button?.window != nil)
        }
        guard popup.items.contains(where: { $0.node.id == "pop-bold" && !$0.disabled }) else {
          return "bold popup action"
        }
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          try? await Task.sleep(for: .milliseconds(700))
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          guard
            await wait(
              attempts: 600, { FileManager.default.fileExists(atPath: file.path + ".captured") })
          else {
            return "menu capture timeout"
          }
        }
        guard let button = popup.button, let window = button.window, popup.anchor.width > 1,
          popup.anchor.midX > window.bounds.midX,
          abs(button.convert(button.bounds, to: window).midX - popup.anchor.midX) < 2
        else {
          let key = popup.source["at"]
          let markers =
            notes.popupMarkers[key]?.allObjects.map { "\($0.frame) \($0.window != nil)" } ?? []
          return "toolbar anchor \(key) \(popup.anchor) \(markers)"
        }
        popup.choose("pop-bold")
        popup.button?.dismiss()
      #endif
      #if os(macOS)
        guard await wait({ selected }) else {
          let status =
            notes.popup.map { "shown=\($0.shown) finished=\($0.finished) items=\($0.items.count)" }
            ?? "closed"
          return "menu tracking \(status) active=\(NSApp.isActive) " + debugEditors()
        }
      #endif
      guard
        await wait({
          guard notes.popup == nil, let storage = notes.editors[field.node.id]?.storage,
            storage.length > 0
          else {
            return false
          }
          return field.styles(storage.attributes(at: 0, effectiveRange: nil)).contains("bold")
        })
      else {
        return "popup action or dismissal " + (notes.popup?.source.id ?? "closed") + " "
          + String(describing: field.selection) + debugEditors()
          + " same=\(field === notes.editors[field.node.id])"
      }
      if !notes.phone {
        try? await Task.sleep(for: .milliseconds(650))
        guard let list = notes.nodes["notes"], let row = notes.nodes["note-0"],
          notes.rowReceiver(row, in: list)?.id == "notes-box"
        else { return "note row menu receiver" }
        notes.requestRowMenu(row, in: list, index: 0, at: CGPoint(x: 230, y: 160))
        #if os(macOS)
          // As with the formatting menu, an inactive window can lose
          // tracking before AppKit posts the menu notification.
          if !(await wait(attempts: 40, { trackedRow })), !NSApp.isActive, notes.popup == nil,
            let refreshed = notes.nodes[row.id], let container = notes.nodes[list.id]
          {
            notes.requestRowMenu(refreshed, in: container, index: 0, at: CGPoint(x: 230, y: 160))
          }
          guard await wait({ trackedRow }) else { return "AppKit note row menu" }
        #else
          guard await wait({ notes.popup?.shown == true }), let menu = notes.popup,
            menu.items.contains(where: { $0.node.id == "pop-duplicate" }),
            menu.anchor.origin == CGPoint(x: 230, y: 160)
          else { return "UIKit note row menu" }
          try? await Task.sleep(for: .milliseconds(500))
          menu.button?.dismiss()
        #endif
        guard await wait({ notes.popup == nil }) else { return "note row menu dismissal" }
      }
      return nil
    }
  }
#endif
