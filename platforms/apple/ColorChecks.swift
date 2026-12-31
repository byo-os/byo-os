#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkColors() async -> String? {
      func wait(_ test: () -> Bool) async -> Bool {
        for _ in 0..<90 {
          if test() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }
      let test = Host()
      let well = Node(["kind": "color-well", "id": "brush", "props": ["alpha": true]])
      let peer = Node(["kind": "color-well", "id": "peer", "props": ["group": "brush"]])
      test.nodes[well.id] = well
      test.nodes[peer.id] = peer
      guard let color = Color.resolve("#33669980") else { return "parse color" }
      test.updateColor(well, color)
      guard test.pickerColor(peer).pickerValue(alpha: true) == "#33669980",
        test.pickerColor(well).pickerValue(alpha: false) == "#336699"
      else { return "alpha and linked colors" }
      test.message(["kind": "open", "target": well.id])
      guard test.activeColor?.id == well.id else { return "open color well" }
      test.closeColor(well)
      open("color-meter")
      let meter = current
      guard await wait({ meter.nodes["do-colors"] != nil }), let colors = meter.nodes["do-colors"]
      else { return "color meter" }
      meter.control(colors, 0)
      guard await wait({ meter.activeColor?.id == "colors" }) else { return "color dialog" }
      #if os(macOS)
        func findWell(_ view: NSView?) -> PanelWell.Well? {
          if let well = view as? PanelWell.Well { return well }
          for child in view?.subviews ?? [] {
            if let found = findWell(child) { return found }
          }
          return nil
        }
        guard
          await wait({
            findWell(meter.desktopWindow?.contentView)?.isActive == true
              && NSColorPanel.shared.isVisible
          }),
          let panelWell = findWell(meter.desktopWindow?.contentView)
        else { return "AppKit panel" }
        func select(_ color: Color) {
          panelWell.color = NSColor(color)
          _ = panelWell.sendAction(panelWell.action, to: panelWell.target)
        }
      #else
        func findPicker(_ controller: UIViewController?) -> UIColorPickerViewController? {
          guard let controller else { return nil }
          if let picker = controller as? UIColorPickerViewController { return picker }
          if let presented = findPicker(controller.presentedViewController) { return presented }
          for child in controller.children {
            if let found = findPicker(child) { return found }
          }
          return nil
        }
        guard
          await wait({
            findPicker(self.sceneWindow?.rootViewController)?.viewIfLoaded?.window != nil
          }),
          let picker = findPicker(sceneWindow?.rootViewController),
          let delegate = picker.delegate as? ColorPickerSurface.Delegate, !picker.supportsAlpha
        else { return "UIKit picker" }
        func select(_ color: Color) {
          picker.selectedColor = UIColor(color)
          delegate.colorPickerViewController(
            picker, didSelect: picker.selectedColor, continuously: false)
        }
      #endif
      func held(_ hex: String) -> Bool {
        meter.nodes.values.contains {
          $0.id.hasPrefix("held-color") && $0["background-color"] == hex
        }
      }
      select(Color(red: 1, green: 0, blue: 0))
      guard await wait({ held("#ff0000") }) else {
        return "red selection " + String(describing: meter.colorValues)
      }
      select(Color(red: 0, green: 1, blue: 0))
      guard await wait({ held("#00ff00") && !held("#ff0000") }) else { return "update held color" }
      #if os(macOS)
        NSColorPanel.shared.performClose(nil)
      #else
        if environment["BYO_CAPTURE_PREVIEW"] == "1" {
          // UIKit renders the picker in its own surface. Let simctl
          // capture the display while the picker is still presented.
          try? await Task.sleep(for: .milliseconds(900))
          let file = FileManager.default.temporaryDirectory.appendingPathComponent("byo-check.txt")
          try? "preview".write(to: file, atomically: true, encoding: .utf8)
          guard await wait({ FileManager.default.fileExists(atPath: file.path + ".captured") })
          else {
            return "picker capture timeout"
          }
        }
        delegate.colorPickerViewControllerDidFinish(picker)
      #endif
      guard await wait({ meter.nodes["colors"] == nil && meter.activeColor == nil }) else {
        return "dismiss color picker"
      }
      #if os(iOS)
        guard await wait({ findPicker(self.sceneWindow?.rootViewController) == nil }) else {
          return "dismiss UIKit presentation"
        }
      #endif
      return nil
    }
  }
#endif
