// Where the program starts, called from src/lib.rs

import Foundation

/// Which widgets are done, see platforms/WIDGETS.md
let widgetTypes: [String] = {
  var types: [String] = [
    "window", "button", "checkbox", "switch", "radio-group", "segmented", "select", "slider",
    "stepper", "progress-bar", "toolbar", "toolbar-title", "button-group", "bubble",
    "navigation-view", "source-list", "source-item", "text-frame", "spinner",
    "hyperlink",
  ]
  #if os(iOS)
    // Alerts of UIKit have no checkboxes.
    types += ["tab-bar", "alert", "file-dialog", "no-check", "photo-picker", "player", "now-playing"]
    // That for fonts has neither styles nor sizes.
    types += ["color-dialog", "font-family-dialog"]
    // Before that, only people could open a menu of UIKit.
    if #available(iOS 17.4, *) { types.append("menu") }
  #else
    types += ["menu", "menu-bar", "app-menu", "alert", "file-dialog", "help-button", "dial"]
    // They are panels, which can't be sheets. That for fonts shows all of them.
    types += ["color-dialog", "font-dialog", "no-modal", "no-monospaced"]
  #endif
  return types
}()

@_cdecl("byo_host_run")
public func byoHostRun(_ input: Int, _ output: Int) -> Int32 {
  MainActor.assumeIsolated { runHost(input: input, output: output) }
}
