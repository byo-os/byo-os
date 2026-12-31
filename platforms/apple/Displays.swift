import Combine
import SwiftUI

struct DisplayInfo {
  var name: String
  var frame: CGRect
  var pixels: CGSize
  var ratio: CGFloat
  var potential: CGFloat
  var headroom: CGFloat
  var wide: Bool
  var traits = ""

  #if os(iOS)
    // UIKit describes the turn of the content. BYO describes the opposite
    // turn of the physical device, including when orientation is locked.
    static func orientation(_ orientation: UIInterfaceOrientation) -> String {
      switch orientation {
      case .portraitUpsideDown: " orientation=upside-down"
      case .landscapeLeft: " orientation=landscape-right"
      case .landscapeRight: " orientation=landscape-left"
      default: ""
      }
    }
  #endif

  var properties: String {
    let clean = name.components(separatedBy: .controlCharacters).joined(separator: " ")
      .replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
    var text =
      "name=\"\(clean)\" x=\(Int(frame.minX)) y=\(Int(frame.minY)) width=\(Int(frame.width)) height=\(Int(frame.height))"
    text +=
      " scale=\(pixels.width / frame.width) pixel-ratio=\(ratio) pixels=\"\(Int(pixels.width)) \(Int(pixels.height))\""
    if potential > 1 { text += " hdr-capable headroom=\(headroom > 1 ? headroom : potential)" }
    if headroom > 1 { text += " hdr" }
    if wide { text += " gamut=display-p3" }
    return text + traits
  }
}

@MainActor extension Host {
  func observeDisplays() {
    #if os(macOS)
      let notice = NSApplication.didChangeScreenParametersNotification
    #else
      let notice = UIScene.didActivateNotification
    #endif
    displayObserver = NotificationCenter.default.publisher(for: notice).sink { [weak self] _ in
      Task { @MainActor in self?.refreshDisplays() }
    }
    refreshDisplays()
  }

  func refreshDisplays() {
    guard let channel else { return }
    var displays: [String: String] = [:]
    #if os(macOS)
      let screens = NSScreen.screens
      guard let first = screens.first else { return }
      for screen in screens {
        guard
          let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
            as? NSNumber
        else { continue }
        let id = number.uint32Value
        let mode = CGDisplayCopyDisplayMode(id)
        let ratio = screen.backingScaleFactor
        let frame = screen.frame
        let logical = CGRect(
          x: frame.minX - first.frame.minX, y: first.frame.maxY - frame.maxY, width: frame.width,
          height: frame.height)
        let pixels =
          mode.map { CGSize(width: $0.pixelWidth, height: $0.pixelHeight) }
          ?? CGSize(width: frame.width * ratio, height: frame.height * ratio)
        var info = DisplayInfo(
          name: screen.localizedName, frame: logical, pixels: pixels, ratio: ratio,
          potential: screen.maximumPotentialExtendedDynamicRangeColorComponentValue,
          headroom: screen.maximumExtendedDynamicRangeColorComponentValue,
          wide: screen.canRepresent(.p3))
        if let left = screen.auxiliaryTopLeftArea, let right = screen.auxiliaryTopRightArea,
          right.minX > left.maxX
        {
          info.traits +=
            " cutout=\"\(Int(left.maxX-frame.minX)) 0 \(Int(right.minX-left.maxX)) \(Int(screen.safeAreaInsets.top))\""
        }
        // A shell layer draws its own bounded desktop inside the host window.
        if let shellSize, !shellSize.equalTo(.zero) {
          guard screen === first else { continue }
          info.frame = CGRect(origin: .zero, size: shellSize)
          info.pixels = CGSize(
            width: (shellSize.width * ratio).rounded(), height: (shellSize.height * ratio).rounded()
          )
          info.traits = " window"
        }
        displays[screen === first ? "main" : "display-\(id)"] = info.properties
      }
    #else
      guard let window = owner?.sceneWindow, let scene = window.windowScene else { return }
      let screen = scene.screen
      let bounds = screen.bounds
      var pixels = screen.nativeBounds.size
      if (bounds.width > bounds.height) != (pixels.width > pixels.height) {
        pixels = CGSize(width: pixels.height, height: pixels.width)
      }
      let device = UIDevice.current
      var info = DisplayInfo(
        name: device.model, frame: bounds, pixels: pixels, ratio: screen.scale,
        potential: screen.potentialEDRHeadroom, headroom: screen.currentEDRHeadroom,
        wide: window.traitCollection.displayGamut == .P3)
      info.traits = device.userInterfaceIdiom == .pad ? " device=tablet" : " device=phone"
      info.traits += DisplayInfo.orientation(scene.effectiveGeometry.interfaceOrientation)
      if window.bounds.size == bounds.size {
        let safe = window.safeAreaInsets
        info.traits +=
          " safe-area=\"\(Int(safe.top)) \(Int(safe.right)) \(Int(safe.bottom)) \(Int(safe.left))\""
      }
      displays["main"] = info.properties
    #endif
    guard displays["main"] != nil, displays != publishedDisplays else { return }
    var commands = publishedDisplays.keys.filter { displays[$0] == nil }.map {
      "-screen host:\($0)"
    }
    for (id, props) in displays where publishedDisplays[id] != props {
      commands.append("+screen host:\(id) \(id == "main" ? "main " : "")\(props)")
    }
    publishedDisplays = displays
    channel.write(Data("\u{1b}_B\(commands.joined(separator: "\n"))\n\u{1b}\\".utf8))
  }
}
