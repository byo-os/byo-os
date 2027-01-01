// What people do, as in system/compositor/src/engine/input.rs. What isn't set isn't sent.

import CoreGraphics
import Foundation

enum Phase: String, Encodable {
  case start, move, end, cancel
}

struct Input: Encodable {
  var type: String
  var window: NodeID?
  var node: NodeID?
  var x: Double?
  var y: Double?
  var button: String?
  var down: Bool?
  var isExact: Bool?
  var phase: Phase?
  var finger: UInt64?
  var by: Double?
  var key: String?
  var code: String?
  var text: String?
  var isRepeated: Bool?
  var isFocused: Bool?
  var width: Double?
  var height: Double?
  var scale: Double?
  var event: String?
  var props: [[String]]?
  /// How many characters of an unfinished text are before the caret
  var caret: Int?
  var isFullscreen: Bool?
  var isMaximized: Bool?
  var isMinimized: Bool?
  var area: [Double]?
  var corners: [Double]?
  var isDark: Bool?
  var accent: String?
  var palette: [String: String]?
  var at: [Double]?
  /// Without one of the numbers, it is up to the element.
  var size: [Double?]?
  var paths: [String]?
  var urls: [String]?

  enum CodingKeys: String, CodingKey {
    case type, window, node, x, y, button, down, phase, finger, by, key, code, text, width, height
    case scale, event, props, caret, area, corners, accent, palette, at, size, paths, urls
    case isDark = "is_dark"
    case isFullscreen = "fullscreen"
    case isMaximized = "maximized"
    case isMinimized = "minimized"
    case isExact = "is_exact"
    case isRepeated = "repeat"
    case isFocused = "is_focused"
  }

  init(_ type: String, window: NodeID? = nil) {
    self.type = type
    self.window = window
  }

  static func pointer(_ window: NodeID, _ place: CGPoint) -> Input {
    var input = Input("pointer", window: window)
    input.x = Double(place.x)
    input.y = Double(place.y)
    return input
  }

  static func button(_ window: NodeID, _ button: String, down: Bool) -> Input {
    var input = Input("button", window: window)
    input.button = button
    input.down = down
    return input
  }

  static func leave(_ window: NodeID) -> Input { Input("leave", window: window) }
  static func close(_ window: NodeID) -> Input { Input("close", window: window) }

  /// If it is exact, the engine wants physical pixels, although all else is logical.
  static func scroll(
    _ window: NodeID, x: CGFloat, y: CGFloat, isExact: Bool, scale: CGFloat, phase: Phase
  ) -> Input {
    let unit: CGFloat = isExact ? scale : 1
    var input = Input("scroll", window: window)
    input.x = Double(x * unit)
    input.y = Double(y * unit)
    input.isExact = isExact
    input.phase = phase
    return input
  }

  static func touch(_ window: NodeID, finger: UInt64, _ phase: Phase, _ place: CGPoint) -> Input {
    var input = Input("touch", window: window)
    input.finger = finger
    input.phase = phase
    input.x = Double(place.x)
    input.y = Double(place.y)
    return input
  }

  static func pinch(_ window: NodeID, by: CGFloat) -> Input {
    var input = Input("pinch", window: window)
    input.by = Double(by)
    return input
  }

  static func key(_ window: NodeID, _ key: Key, down: Bool, isRepeated: Bool = false) -> Input {
    var input = Input("key", window: window)
    input.key = key.key
    input.code = key.code
    input.text = down ? key.text : nil
    input.down = down
    input.isRepeated = isRepeated
    return input
  }

  static func focus(_ window: NodeID, _ isFocused: Bool) -> Input {
    var input = Input("focus", window: window)
    input.isFocused = isFocused
    return input
  }

  static func resize(_ window: NodeID, _ size: CGSize, scale: CGFloat) -> Input {
    var input = Input("resize", window: window)
    input.width = Double(size.width)
    input.height = Double(size.height)
    input.scale = Double(scale)
    return input
  }

  /// What the platform has on top of the content: at the top, right, bottom and left, and how wide that is in each corner
  static func covered(_ window: NodeID, area: [Double], corners: [Double]) -> Input {
    var input = Input("covered", window: window)
    input.area = area
    input.corners = corners
    return input
  }

  static func widget(_ node: NodeID, _ event: String, _ props: [[String]]) -> Input {
    var input = Input("widget")
    input.node = node
    input.event = event
    input.props = props
    return input
  }

  /// Without a place, our layout decides again.
  static func place(_ node: NodeID, _ placed: Placed?) -> Input {
    var input = Input("place")
    input.node = node
    input.at = placed.map { [$0.x, $0.y] }
    input.size = placed.map { [$0.width, $0.height] }
    return input
  }

  /// Finished text, for whatever has the focus
  static func text(_ text: String) -> Input {
    var input = Input("text")
    input.text = text
    return input
  }

  /// What an input method hasn't finished. `selection` is what it has selected there, in UTF-16 as everywhere in Cocoa.
  static func compose(_ text: String, selection: NSRange) -> Input {
    var input = Input("compose")
    input.text = text
    let whole = text as NSString
    let end: Int =
      selection.location == NSNotFound ? whole.length : selection.location + selection.length
    let before: String = whole.substring(to: max(0, min(end, whole.length)))
    input.caret = before.unicodeScalars.count
    return input
  }

  static func takeFocus(_ node: NodeID) -> Input {
    var input = Input("take-focus")
    input.node = node
    return input
  }

  static func restyle() -> Input { Input("restyle") }

  /// Files and links that the system gives to the app
  static func open(_ all: [URL]) -> Input {
    var input = Input("open")
    input.paths = all.filter(\.isFileURL).map(\.path)
    input.urls = all.filter { !$0.isFileURL }.map(\.absoluteString)
    return input
  }

  static func surroundings(_ around: Surroundings) -> Input {
    var input = Input("surroundings")
    input.isDark = around.isDark
    input.accent = around.accent
    input.palette = around.palette
    return input
  }
}

/// What people have chosen in the system, whatever the app looks like
struct Surroundings: Equatable {
  let isDark: Bool
  /// Such as `#007aff`, or nothing if each app has its own
  let accent: String?
  /// Colors, by their names in themes
  var palette: [String: String] = [:]
}

/// A key with the names of the W3C
struct Key: Equatable {
  let key: String
  let code: String
  /// What it writes, if anything
  let text: String?

  /// The same one, if an input method has made something else of it
  func writing(_ new: String) -> Key {
    if new == text { return self }
    return Key(key: new.count == 1 ? new : key, code: code, text: new)
  }
}
