#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkReminders(_ phase: String) async -> String? {
      guard environment["XDG_DATA_HOME"] != nil else { return "profile" }
      open("reminders")
      let app = current
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<160 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      func status() -> String {
        ["places", "todos", "trouble", "hint-text", "pages"].compactMap { key in
          guard let n = app.nodes[key] else { return nil }
          return key + " " + [n.title, n["count"], n["selected"], n["body"]].joined(separator: "/")
        }.joined(separator: " ") + app.issue
      }
      func select(_ index: Int) async -> Bool {
        guard let list = app.nodes["places"], let row = app.nodes["place-\(index)"] else {
          return false
        }
        app.chooseSource(list, row, index)
        return await wait({ app.nodes["places"]?["selected"] == String(index) })
      }
      func row(_ title: String) -> String? {
        app.nodes.values.first {
          $0.id.hasPrefix("row-") && $0.id.hasSuffix("-title") && $0.title == title
        }.map { String($0.id.dropFirst(4).dropLast(6)) }
      }
      func check(_ title: String) -> Node? {
        guard let index = row(title) else { return nil }
        return app.nodes["check-" + index]
      }
      guard
        await wait({
          app.nodes["menu-newlist"]?.has("disabled") == false && app.nodes["place-4"] != nil
        })
      else { return "lists " + status() }
      let task = "Water the seedlings"
      let other = "Pick up compost"
      if phase == "write" {
        guard await select(2) else { return "all " + status() }
        for (i, title) in [task, other, "Clean the garden tools"].enumerated() {
          let id = "add-\(i)"
          guard await wait({ app.nodes[id] != nil }), let field = app.nodes[id] else {
            return "input " + status()
          }
          let text = title + [" tomorrow at 5 #garden !!", " #errands", ""][i]
          app.control(field, 2, text)
          if i == 0 {
            guard await wait({ app.nodes["hint-text"]?.title.contains("#garden") == true }) else {
              return "parse " + status()
            }
          }
          app.control(field, 4, text)
          guard await wait({ check(title) != nil && app.nodes["add-\(i+1)"] != nil }) else {
            return "add " + title + " " + status()
          }
        }
        guard app.nodes["place-6"] != nil, let index = row(task),
          app.nodes["row-" + index + "-due"]?.title.contains("Tomorrow") == true,
          app.nodes["row-" + index + "-rest"]?.title.contains("#garden") == true,
          app.nodes["row-" + index + "-marks"]?.title == "!!",
          let box = check(task), !app.checkBinding(box).wrappedValue
        else { return "metadata " + status() }
        guard let todos = app.nodes["todos"], let otherIndex = row(other),
          let toFlag = app.nodes["row-" + otherIndex], let position = Int(otherIndex),
          let flag = RowAction.actions("swipe", list: todos, item: toFlag).first(where: {
            $0.id == "flag"
          }),
          RowTarget(app, list: todos, item: toFlag, index: position).perform(flag, in: app),
          await wait({
            app.nodes["place-3"]?["count"] == "1" && app.nodes["row-" + otherIndex + "-flag"] != nil
          })
        else { return "flag task " + status() }
        app.checkBinding(box).wrappedValue = true
        guard await wait({ check(task) == nil && check(other) != nil }), await select(4),
          await wait({ check(task)?.has("checked") == true })
        else { return "completion " + status() }
      } else {
        guard await select(4), await wait({ check(task)?.has("checked") == true }),
          let box = check(task)
        else { return "relaunch " + status() }
        app.checkBinding(box).wrappedValue = false
        guard await wait({ check(task) == nil }), await select(2),
          await wait({ check(task)?.has("checked") == false && check(other) != nil })
        else { return "restore " + status() }
        guard await select(3),
          await wait({ check(other) != nil && check(task) == nil }),
          let flagged = row(other), app.nodes["row-" + flagged + "-flag"]?.symbol == "flag.fill",
          await select(2), await wait({ check(task) != nil && check(other) != nil })
        else { return "flagged after relaunch " + status() }
        #if os(iOS)
          if app.phone {
            func tabBar(_ view: UIView?) -> UITabBar? {
              if let bar = view as? UITabBar, !bar.isHidden { return bar }
              for child in view?.subviews ?? [] {
                if let bar = tabBar(child) { return bar }
              }
              return nil
            }
            guard await wait({ tabBar(self.sceneWindow)?.items?.count == 5 }),
              let tabs = app.phoneTabs, tabs.selected == 2,
              tabs.entries.map({ $0.label }) == ["Today", "Scheduled", "All", "Flagged", "More"]
            else { return "native tabs " + (app.phoneTabs?.title ?? "none") + " " + status() }
            tabs.choose(PhoneTabs.more, host: app)
            guard await wait({ app.phoneTabs?.sidebar == true }), await select(6),
              await wait({ app.phoneTabs?.moreDetail == true }), let extra = app.phoneTabs
            else { return "More " + status() }
            extra.choose(PhoneTabs.more, host: app)
            guard await wait({ app.phoneTabs?.sidebar == true }) else { return "back to More" }
            tabs.choose(1, host: app)
            guard
              await wait({
                app.nodes["places"]?["selected"] == "1" && check(task) != nil && check(other) == nil
              })
            else { return "scheduled " + status() }
            tabs.choose(2, host: app)
            guard await wait({ app.nodes["places"]?["selected"] == "2" && check(other) != nil })
            else { return "all tab " + status() }
          } else if app.phoneTabs != nil {
            return "wide tabs"
          }
        #endif
        try? await Task.sleep(for: .milliseconds(900))
        #if os(macOS)
          if let path = environment["BYO_REMINDER_CAPTURE"], !path.isEmpty,
            let window = app.desktopWindow
          {
            guard
              let data = try? await composedImage(window).representation(
                using: .png, properties: [:])
            else { return "capture" }
            do { try data.write(to: URL(fileURLWithPath: path)) } catch {
              return "write screenshot"
            }
          }
        #endif
      }
      return nil
    }
  }
#endif
