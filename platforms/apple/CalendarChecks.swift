#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkCalendar() async -> String? {
      guard environment["XDG_DATA_HOME"] != nil else { return "missing temporary calendar profile" }
      open("agenda")
      let calendar = current
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<120 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(60))
        }
        return false
      }
      func press(_ name: String) {
        if let button = calendar.nodes["do-" + name] { calendar.control(button, 0) }
      }
      guard await wait({ calendar.nodes["do-new"] != nil }) else { return "calendar controls" }
      try? await Task.sleep(for: .milliseconds(500))
      let compact = calendar.nodes["do-calendars"] != nil
      if compact {
        press("calendars")
        guard
          await wait({
            calendar.nodes["split"]?["panes"] == "sidebar" && calendar.nodes["do-back"] != nil
          })
        else { return "show calendars" }
      }
      guard await wait({ calendar.nodes["cal-0"] != nil }) else {
        return "calendar provider " + calendar.issue
      }
      if compact {
        try? await Task.sleep(for: .milliseconds(500))
        press("back")
        guard await wait({ calendar.nodes["split"]?["panes"] == "content" }) else {
          return "calendar return"
        }
      }
      if compact { try? await Task.sleep(for: .milliseconds(500)) }
      press("day")
      guard await wait({ calendar.nodes["grid"] != nil && calendar.toolbarHeading != nil }),
        let day = calendar.toolbarHeading
      else {
        return "calendar day title " + (calendar.nodes["heading"]?.title ?? "missing") + " panes "
          + (calendar.nodes["split"]?["panes"] ?? "none")
      }
      press("new")
      guard
        await wait({ calendar.nodes["in-title"] != nil && calendar.nodes["in-calendar"] != nil }),
        let title = calendar.nodes["in-title"]
      else { return "create event " + (calendar.nodes["error"]?["body"] ?? calendar.issue) }
      let name = "Orchard visit"
      let place = "Greenhouse"
      func commit(_ field: Node, _ value: String) {
        calendar.control(field, 2, value)
        calendar.control(field, 3, value)
        calendar.event(field, "blur")
      }
      commit(title, name)
      guard await wait({ calendar.nodes["in-title"]?.initialText == name }),
        let location = calendar.nodes["in-place"]
      else { return "event title" }
      commit(location, place)
      guard await wait({ calendar.nodes["in-place"]?.initialText == place }) else {
        return "event location"
      }
      if let back = calendar.nodes["do-back"] {
        calendar.control(back, 0)
      } else if let split = calendar.nodes["split"] {
        calendar.control(split, 5)
      }
      guard
        await wait({
          calendar.nodes["in-title"] == nil || calendar.nodes["split"]?["panes"] == "content"
        })
      else {
        return "close calendar details"
      }
      if compact { try? await Task.sleep(for: .milliseconds(500)) }
      press("next")
      guard await wait({ calendar.toolbarHeading != day && calendar.toolbarHeading != nil }) else {
        return "next day"
      }
      press("previous")
      guard
        await wait({
          calendar.toolbarHeading == day && calendar.nodes.values.contains { $0["content"] == name }
        }), let find = calendar.nodes["find"]
      else { return "reload saved day" }
      calendar.control(find, 2, name)
      guard
        await wait({
          calendar.nodes["result-0-t"]?.title == name
            && calendar.nodes["result-0-p"]?.title == place
        }),
        let result = calendar.nodes["result-0"]
      else { return "calendar search" }
      calendar.event(result, "click")
      guard
        await wait({
          calendar.nodes["in-title"]?.initialText == name
            && calendar.nodes["split"]?["panes"] != "content"
            && calendar.nodes["in-place"]?.initialText == place
        })
      else { return "reopen event" }
      try? await Task.sleep(for: .milliseconds(650))
      #if os(macOS)
        if let path = environment["BYO_POINTER_CAPTURE"],
          let view = calendar.desktopWindow?.contentView,
          let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
        {
          view.cacheDisplay(in: view.bounds, to: bitmap)
          try? bitmap.representation(using: .png, properties: [:])?.write(
            to: URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(
              "mac-calendar.png"))
        }
      #else
        if let window = sceneWindow {
          let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
          }
          try? image.pngData()?.write(
            to: FileManager.default.temporaryDirectory.appendingPathComponent("byo-calendar.png"))
        }
      #endif
      return nil
    }
  }
#endif
