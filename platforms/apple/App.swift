// Where the program starts, called from src/lib.rs

import Foundation

/// Which widgets are done, see platforms/WIDGETS.md
let widgetTypes: [String] = [
  "window", "button", "checkbox", "switch", "radio-group", "segmented", "select", "slider",
  "stepper", "progress-bar",
]

@_cdecl("byo_host_run")
public func byoHostRun(_ input: Int, _ output: Int) -> Int32 {
  MainActor.assumeIsolated { runHost(input: input, output: output) }
}
