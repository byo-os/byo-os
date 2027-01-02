// A frame as it comes from the engine. Everything has the names and meanings of system/compositor/src/engine/scene.rs.

import CoreGraphics
import Foundation

/// It can have all 64 bits, so it is never a floating-point number.
typealias NodeID = UInt64

struct Frame: Decodable {
  let windows: [WindowState]
  let closed: [NodeID]
  let asked: [Asked]
  let changed: [Element]
  let removed: [NodeID]
  let images: [NewThing<PictureSize>]
  let fonts: [NewThing<FontPlace>]
  let unused: [UInt64]
  let cursor: String?
  let isDark: Bool?
  /// Keys that nobody had a use for
  let keys: [KeyLeft]
  /// Whether text can be typed now, if that has changed
  let typing: Typing?
  /// Those that are new or different, each with all that is in it
  let menus: [MenuState]
  let menusGone: [NodeID]
  /// The same for questions and dialogs for files
  let dialogs: [DialogState]
  let dialogsGone: [NodeID]
  /// What plays
  let players: [PlayerState]
  let playersGone: [NodeID]
  /// What the app says about what it plays, for the lock screen
  let playing: [PlayerState]
  let playingGone: [NodeID]
  /// What we have to do, and then to tell about
  let tasks: [PlayerState]
  let tasksGone: [NodeID]
  let isMoving: Bool

  enum CodingKeys: String, CodingKey {
    case windows, closed, asked, changed, removed, images, fonts, unused, cursor, keys, typing
    case menus, dialogs, players, playing, tasks
    case menusGone = "menus_gone"
    case dialogsGone = "dialogs_gone"
    case playersGone = "players_gone"
    case playingGone = "playing_gone"
    case tasksGone = "tasks_gone"
    case isDark = "is_dark"
    case isMoving = "is_moving"
  }

  /// Nothing looks different.
  var isEmpty: Bool {
    windows.isEmpty && closed.isEmpty && asked.isEmpty && changed.isEmpty && removed.isEmpty
      && isDark == nil && !isMoving
  }
}

struct KeyLeft: Decodable {
  let key: String
  let code: String
  let shift: Bool
  let ctrl: Bool
  let alt: Bool
  let meta: Bool
  let isRepeated: Bool

  enum CodingKeys: String, CodingKey {
    case key, code, shift, ctrl, alt, meta
    case isRepeated = "repeat"
  }

  /// Only the key itself, which a widget can use
  var isPlain: Bool { !shift && !ctrl && !alt && !meta }
}

/// Whether something of ours that has the focus takes text, so that a phone shows its keyboard, and input methods are on
struct Typing: Decodable {
  let isOn: Bool
  /// What has the focus
  let node: NodeID?
  /// Such as `password`, `email`, `number` or `search`
  let purpose: String?
  /// Where the caret is drawn in `node`, if anybody knows
  let caret: Four?

  enum CodingKeys: String, CodingKey {
    case node, purpose, caret
    case isOn = "is_on"
  }

  /// Only the caret is somewhere else, if anything is.
  func isSameField(_ other: Typing?) -> Bool {
    isOn == other?.isOn && node == other?.node && purpose == other?.purpose
  }
}

/// A menu, or the menu bar of a window. See platforms/WIDGETS.md.
struct MenuState: Decodable, Equatable {
  let id: NodeID
  let window: NodeID
  let isBar: Bool
  /// What it opens next to, in the window
  let at: Four
  let props: [String: String]
  let items: [MenuEntry]

  enum CodingKeys: String, CodingKey {
    case id, window, at, props, items
    case isBar = "is_bar"
  }

  func has(_ key: String) -> Bool { props[key] != nil && props[key] != "false" }
}

struct MenuEntry: Decodable, Equatable {
  let id: NodeID
  let props: [String: String]
  /// What is in its submenu
  let items: [MenuEntry]

  func text(_ key: String) -> String { props[key] ?? "" }
  func has(_ key: String) -> Bool { props[key] != nil && props[key] != "false" }
  var isSeparator: Bool { text("type") == "separator" }
}

/// What has happened to an object, with props
typealias DialogTeller = @MainActor (NodeID, String, [[String]]) -> Void

/// A question, or a dialog for choosing files. See “Dialogs” in platforms/WIDGETS.md.
struct DialogState: Decodable, Equatable {
  let id: NodeID
  /// What it is about
  let window: NodeID?
  /// `alert`, `files`, `color` or `font`
  let kind: String
  let props: [String: String]
  /// The buttons of an alert
  let items: [MenuEntry]

  func text(_ key: String) -> String { props[key] ?? "" }
  func has(_ key: String) -> Bool { props[key] != nil && props[key] != "false" }

  /// There can be nothing in it yet.
  var hasField: Bool { props["field"] != nil }
  /// The button for Enter
  var main: MenuEntry? { items.first { $0.has("default") } }
  /// The button for Escape, which can be the same one
  var wayOut: MenuEntry? { items.first { $0.has("cancel") } }

  /// An alert with the same buttons and so on, which only say something else
  func hasSameParts(as other: DialogState) -> Bool {
    let flags: [String] = ["default", "cancel", "danger"]
    func parts(_ one: DialogState) -> [[String]] {
      one.items.map { (item: MenuEntry) -> [String] in
        [String(item.id)] + flags.filter { item.has($0) }
      }
    }
    return kind == other.kind && parts(self) == parts(other) && hasField == other.hasField
      && text("purpose") == other.text("purpose") && has("check") == other.has("check")
  }

  /// What is said with a button that was pressed
  static func answer(text: String?, isChecked: Bool) -> [[String]] {
    var props: [[String]] = []
    if let text = text { props.append(["text", text]) }
    if isChecked { props.append(["checked", "true"]) }
    return props
  }
}

/// Something that plays, a `media-player` object that says so, or a task. See “Players” and “Tasks” in platforms/WIDGETS.md.
struct PlayerState: Decodable, Equatable {
  let id: NodeID
  /// How a `video` refers to it
  let name: String
  let props: [String: String]

  func text(_ key: String) -> String { props[key] ?? "" }
  func has(_ key: String) -> Bool { props[key] != nil && props[key] != "false" }
  func number(_ key: String) -> Double? { Double(text(key)).flatMap { $0.isFinite ? $0 : nil } }

  var isPlaying: Bool { text("status") == "playing" }
  var source: String { text("source") }
  /// Another number for each time that something is opened
  var opened: String { text("opened") }
  /// In seconds
  var start: Double { number("start") ?? 0 }
  /// How many times it had to go somewhere in this file, and where to
  var seek: (Int, Double) {
    let parts: [Substring] = text("seek").split(separator: " ")
    guard parts.count == 2, let count = Int(parts[0]), let position = Double(parts[1]) else { return (0, 0) }
    return (count, position)
  }
}

struct WindowState: Decodable {
  let id: NodeID
  let name: String
  let title: String
  let size: [Double]
  let min: [Double]
  let max: [Double?]
  let isResizable: Bool
  let canMinimize: Bool
  let appID: String?
  let parent: NodeID?
  let isModal: Bool
  let decorations: String?
  let isNewSize: Bool

  enum CodingKeys: String, CodingKey {
    case id, name, title, size, min, max, parent, decorations
    case isResizable = "is_resizable"
    case canMinimize = "can_minimize"
    case appID = "app_id"
    case isModal = "is_modal"
    case isNewSize = "is_new_size"
  }

  /// It belongs to a window that can be used while it is open.
  var isPanel: Bool { parent != nil && !isModal }

  var wanted: CGSize { size.count == 2 ? CGSize(width: size[0], height: size[1]) : .zero }
}

/// Something to do with a window, such as `minimize`
struct Asked: Decodable {
  let window: NodeID
  let what: String

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    window = try all.decode(NodeID.self)
    if let name = try? all.decode(String.self) {
      what = name
    } else {
      // Only `resize` has something in it: which edge.
      let detail: [String: String] = try all.decode([String: String].self)
      what = detail.keys.first ?? ""
    }
  }
}

/// A number with what it is for
struct NewThing<Thing: Decodable>: Decodable {
  let id: UInt64
  let thing: Thing

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    id = try all.decode(UInt64.self)
    thing = try all.decode(Thing.self)
  }
}

struct PictureSize: Decodable {
  let width: Int
  let height: Int
}

struct FontPlace: Decodable {
  let index: Int
  let family: String
  let axes: [Axis]
}

struct Axis: Decodable {
  let tag: String
  let value: Double

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    tag = try all.decode(String.self)
    value = try all.decode(Double.self)
  }
}

struct Element: Decodable, Equatable {
  let id: NodeID
  /// What it is in a widget that it is in, such as `sidebar`
  let slot: String?
  let children: [NodeID]
  let rect: CGRect
  let form: Form
  /// `role` and what else begins with `aria-`, for screen readers
  let aria: [String: String]
  let look: Look

  enum CodingKeys: String, CodingKey {
    case id, slot, children, rect, aria, look
  }

  init(from decoder: Decoder) throws {
    let all = try decoder.container(keyedBy: CodingKeys.self)
    id = try all.decode(NodeID.self, forKey: .id)
    slot = try all.decodeIfPresent(String.self, forKey: .slot)
    children = try all.decode([NodeID].self, forKey: .children)
    rect = try all.decode(Four.self, forKey: .rect).rect
    aria = try all.decode([String: String].self, forKey: .aria)
    look = try all.decode(Look.self, forKey: .look)
    form = try Form(from: decoder)
  }
}

/// How something is drawn as a whole, with all that is in it
struct Form: Decodable, Equatable {
  var transform: [Double]?
  var opacity: Double = 1
  var clips: [Bool] = [false, false]
  var clipsCorners: Bool = false
  var radii: Four = Four()
  var isInert: Bool = false

  enum CodingKeys: String, CodingKey {
    case transform, opacity, clips, radii
    case clipsCorners = "clips_corners"
    case isInert = "is_inert"
  }

  var clipsX: Bool { clips.first ?? false }
  var clipsY: Bool { clips.last ?? false }

  /// Around the center of something this large
  func matrix(_ size: CGSize) -> CGAffineTransform {
    guard let t = transform, t.count == 4 else { return .identity }
    let x: Double = Double(size.width) / 2
    let y: Double = Double(size.height) / 2
    let tx: Double = x - (t[0] * x + t[2] * y)
    let ty: Double = y - (t[1] * x + t[3] * y)
    return CGAffineTransform(a: t[0], b: t[1], c: t[2], d: t[3], tx: tx, ty: ty)
  }
}

/// Four numbers: a rectangle, or something for each side or corner in the order of CSS
struct Four: Decodable, Equatable {
  var a: Double = 0
  var b: Double = 0
  var c: Double = 0
  var d: Double = 0

  init(_ a: Double = 0, _ b: Double = 0, _ c: Double = 0, _ d: Double = 0) {
    self.a = a
    self.b = b
    self.c = c
    self.d = d
  }

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    // JSON has no numbers without an end, and one of them must not cost us the whole frame.
    a = try all.decodeIfPresent(Double.self) ?? 0
    b = try all.decodeIfPresent(Double.self) ?? 0
    c = try all.decodeIfPresent(Double.self) ?? 0
    d = try all.decodeIfPresent(Double.self) ?? 0
  }

  var rect: CGRect { CGRect(x: a, y: b, width: c, height: d) }
  var isZero: Bool { a == 0 && b == 0 && c == 0 && d == 0 }
  var isSame: Bool { a == b && b == c && c == d }
}

struct Two: Decodable, Equatable {
  let x: Double
  let y: Double

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    x = try all.decode(Double.self)
    y = try all.decode(Double.self)
  }

  var point: CGPoint { CGPoint(x: x, y: y) }
}

enum Look: Decodable, Equatable {
  case nothing
  case box(BoxLook)
  case text(DrawnText)
  case widget(Widget)

  enum CodingKeys: String, CodingKey {
    case box, text, widget
  }

  init(from decoder: Decoder) throws {
    // It is only a word if there is nothing.
    guard let all = try? decoder.container(keyedBy: CodingKeys.self) else {
      self = .nothing
      return
    }
    if all.contains(.box) {
      self = .box(try all.decode(BoxLook.self, forKey: .box))
    } else if all.contains(.text) {
      self = .text(try all.decode(DrawnText.self, forKey: .text))
    } else {
      self = .widget(try all.decode(Widget.self, forKey: .widget))
    }
  }

  var widget: Widget? {
    if case .widget(let widget) = self { return widget }
    return nil
  }
}

struct BoxLook: Decodable, Equatable {
  let shadows: [ShadowLook]
  let background: Four
  let gradients: [GradientLook]
  let image: ImageLook?
  let border: Four
  let borderColors: [Four]
  let rings: [Ring]
  let outlines: [OutlineLook]

  enum CodingKeys: String, CodingKey {
    case shadows, background, gradients, image, border, rings, outlines
    case borderColors = "border_colors"
  }

  /// A shape in one color is enough for it.
  var isPlain: Bool {
    shadows.isEmpty && gradients.isEmpty && image == nil && border.isZero && rings.isEmpty
      && outlines.isEmpty
  }
}

struct ShadowLook: Decodable, Equatable {
  let color: Four
  let x: Double
  let y: Double
  let blur: Double
  let spread: Double
}

struct OutlineLook: Decodable, Equatable {
  let color: Four
  let width: Double
  let isInside: Bool

  enum CodingKeys: String, CodingKey {
    case color, width
    case isInside = "is_inside"
  }
}

struct Ring: Decodable, Equatable {
  let start: Four
  let end: Four
  let isDotted: Bool

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    start = try all.decode(Four.self)
    end = try all.decode(Four.self)
    isDotted = try all.decode(Bool.self)
  }
}

struct GradientLook: Decodable, Equatable {
  let shape: GradientShape
  let stops: [Stop]
  let repeats: Bool
}

struct Stop: Decodable, Equatable {
  let at: Double
  let color: Four

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    at = try all.decode(Double.self)
    color = try all.decode(Four.self)
  }
}

enum GradientShape: Decodable, Equatable {
  case linear(LinearShape)
  case radial(RadialShape)

  enum CodingKeys: String, CodingKey {
    case linear, radial
  }

  init(from decoder: Decoder) throws {
    let all = try decoder.container(keyedBy: CodingKeys.self)
    if all.contains(.linear) {
      self = .linear(try all.decode(LinearShape.self, forKey: .linear))
    } else {
      self = .radial(try all.decode(RadialShape.self, forKey: .radial))
    }
  }
}

struct LinearShape: Decodable, Equatable {
  let from: Two
  let to: Two
}

struct RadialShape: Decodable, Equatable {
  let center: Two
  let radius: Two
}

struct ImageLook: Decodable, Equatable {
  let id: UInt64
  let tint: Four
  let parts: [ImagePart]
}

/// Which part of a picture goes where. Its width or height is negative if it is flipped.
struct ImagePart: Decodable, Equatable {
  let from: Four
  let to: Four

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    from = try all.decode(Four.self)
    to = try all.decode(Four.self)
  }
}

struct DrawnText: Decodable, Equatable {
  let content: String
  let below: [Mark]
  let runs: [GlyphRun]
  let pictures: [TextPicture]
  let above: [Mark]
  let shadow: TextShadow?
}

struct Mark: Decodable, Equatable {
  let rect: Four
  let color: Four
  let radius: Double
}

struct GlyphRun: Decodable, Equatable {
  let font: UInt64
  let size: Double
  let color: Four
  let glyphs: [Glyph]
}

struct Glyph: Decodable, Equatable {
  let number: UInt16
  let x: Double
  let y: Double

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    number = try all.decode(UInt16.self)
    x = try all.decode(Double.self)
    y = try all.decode(Double.self)
  }
}

struct TextPicture: Decodable, Equatable {
  let id: UInt64
  let from: Four
  let to: Four

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    id = try all.decode(UInt64.self)
    from = try all.decode(Four.self)
    to = try all.decode(Four.self)
  }
}

struct TextShadow: Decodable, Equatable {
  let offset: Two
  let color: Four

  init(from decoder: Decoder) throws {
    var all = try decoder.unkeyedContainer()
    offset = try all.decode(Two.self)
    color = try all.decode(Four.self)
  }
}

/// See platforms/WIDGETS.md.
struct Widget: Decodable, Equatable {
  let name: String
  let props: [String: String]
  let hasFocus: Bool

  enum CodingKeys: String, CodingKey {
    case name, props
    case hasFocus = "has_focus"
  }

  init(name: String, props: [String: String]) {
    self.name = name
    self.props = props
    self.hasFocus = false
  }

  func text(_ key: String) -> String { props[key] ?? "" }
  func has(_ key: String) -> Bool { props[key] != nil && props[key] != "false" }

  func number(_ key: String) -> Double? {
    guard let text = props[key], let number = Double(text), number.isFinite else { return nil }
    return number
  }
}
