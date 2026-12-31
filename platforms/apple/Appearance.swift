import SwiftUI

extension Color {
  static var separator: Color {
    #if os(macOS)
      Color(nsColor: .separatorColor)
    #else
      Color(uiColor: .separator)
    #endif
  }
  static var surface: Color {
    #if os(macOS)
      Color(nsColor: .windowBackgroundColor)
    #else
      Color(uiColor: .systemBackground)
    #endif
  }
  static var canvas: Color {
    #if os(macOS)
      Color(nsColor: .underPageBackgroundColor)
    #else
      Color(uiColor: .systemGroupedBackground)
    #endif
  }
  static var raised: Color {
    #if os(macOS)
      Color(nsColor: .controlBackgroundColor)
    #else
      Color(uiColor: .secondarySystemBackground)
    #endif
  }
  static let shades = resources.object(forInfoDictionaryKey: "Palette") as? [String: String] ?? [:]
  static func resolve(_ name: String, increased: Bool = false) -> Color? {
    let parts = name.split(separator: "/", maxSplits: 1)
    guard var base = parts.first.map(String.init) else { return nil }
    if base.hasPrefix("["), base.hasSuffix("]") { base = String(base.dropFirst().dropLast()) }
    let color: Color
    switch base {
    case "fg", "foreground", "label": color = .primary
    case "fg-muted", "secondary": color = increased ? .primary : .secondary
    case "fg-faint": color = increased ? .secondary : .secondary.opacity(0.65)
    case "on-accent": color = .white
    case "hover": color = .primary.opacity(0.08)
    case "field":
      #if os(macOS)
        color = Color(nsColor: .textBackgroundColor)
      #else
        color = Color(uiColor: .tertiarySystemBackground)
      #endif
    case "surface", "window", "background": color = .surface
    case "canvas": color = .canvas
    case "control", "raised", "panel": color = .raised
    case "line", "separator": color = increased ? .secondary : .separator
    case "line-faint": color = increased ? .secondary : .separator.opacity(0.55)
    case "accent", "selected": color = .accentColor
    case "white": color = .white
    case "black": color = .black
    case "danger", "error": color = .red
    case "success": color = .green
    case "warning": color = .orange
    case "transparent", "none": color = .clear
    default:
      let value = shades[base] ?? base
      guard value.hasPrefix("#") else { return nil }
      var hex = String(value.dropFirst())
      if hex.count == 3 || hex.count == 4 {
        hex = hex.map { String(repeating: String($0), count: 2) }.joined()
      }
      if hex.count == 6 { hex += "ff" }
      guard hex.count == 8, let rgba = UInt32(hex, radix: 16) else { return nil }
      func component(_ offset: Int) -> Double { Double((rgba >> offset) & 255) / 255 }
      color = Color(
        red: component(24), green: component(16), blue: component(8), opacity: component(0))
    }
    if parts.count == 2, let opacity = Double(parts[1]) { return color.opacity(opacity / 100) }
    return color
  }
}

extension Node {
  func color(_ prefix: String, _ scheme: ColorScheme, increased: Bool = false) -> Color? {
    var value: Color?
    for raw in self["class"].split(separator: " ") {
      let key = scheme == .dark && raw.hasPrefix("dark:") ? raw.dropFirst(5) : raw[...]
      if key.hasPrefix(prefix),
        let color = Color.resolve(String(key.dropFirst(prefix.count)), increased: increased)
      {
        value = color
      }
    }
    return value
  }
  func foreground(_ scheme: ColorScheme, _ reading: Reading) -> Color {
    Color.resolve(self["color"], increased: reading.highContrast)
      ?? color("text-", scheme, increased: reading.highContrast) ?? .primary
  }
  var borderWidth: CGFloat {
    for token in self["class"].split(separator: " ").reversed() {
      if token == "border" { return 1 }
      guard token.hasPrefix("border-") else { continue }
      var raw = token.dropFirst(7)
      if raw.hasPrefix("["), raw.hasSuffix("px]") { raw = raw.dropFirst().dropLast(3) }
      if let value = Double(raw), value.isFinite { return max(0, value) }
    }
    return 0
  }
  // Resolve the portable corner vocabulary in declaration order, so a
  // single edge or corner can override a previously specified radius.
  var corners: RectangleCornerRadii {
    var radii = RectangleCornerRadii()
    if let radius = length("border-radius") {
      let value = max(0, radius)
      return RectangleCornerRadii(
        topLeading: value, bottomLeading: value, bottomTrailing: value, topTrailing: value)
    }
    guard classes.contains(where: { $0.hasPrefix("rounded") }) else { return radii }
    for token in self["class"].split(separator: " ")
    where token == "rounded" || token.hasPrefix("rounded-") {
      var suffix = token.dropFirst(8)
      var edge: Substring = ""
      if let start = suffix.split(separator: "-", maxSplits: 1).first,
        ["t", "b", "l", "r", "tl", "tr", "bl", "br"].contains(start)
      {
        edge = start
        suffix = suffix.dropFirst(start.count + 1)
      }
      // The host has no concentric layout, so use the minimum it names.
      if suffix.hasPrefix("concentric") {
        suffix = suffix.dropFirst(10)
        suffix = suffix.isEmpty ? "none" : suffix.dropFirst()
      }
      let size: CGFloat
      switch suffix {
      case "", "DEFAULT": size = 4
      case "none": size = 0
      case "sm": size = 2
      case "md": size = 6
      case "lg": size = 8
      case "xl": size = 12
      case "2xl": size = 16
      case "3xl": size = 24
      case "full": size = 9999
      // Named corners of the default theme, as in the compositor's theme.rs
      case "check": size = 4
      case "control", "item": size = 6
      case "card", "menu", "window": size = 12
      default:
        if suffix.hasPrefix("["), suffix.hasSuffix("px]"),
          let value = Double(suffix.dropFirst().dropLast(3)), value.isFinite
        {
          size = max(0, value)
        } else {
          continue
        }
      }
      if edge.isEmpty || edge == "t" || edge == "l" || edge == "tl" { radii.topLeading = size }
      if edge.isEmpty || edge == "b" || edge == "l" || edge == "bl" { radii.bottomLeading = size }
      if edge.isEmpty || edge == "b" || edge == "r" || edge == "br" { radii.bottomTrailing = size }
      if edge.isEmpty || edge == "t" || edge == "r" || edge == "tr" { radii.topTrailing = size }
    }
    return radii
  }
  var surfaceShape: UnevenRoundedRectangle {
    UnevenRoundedRectangle(cornerRadii: corners)
  }
}

// Copy a complete frame before acknowledging release. The producer can
// immediately overwrite its mapping once it sees that acknowledgement.
extension Host {
  func pixels(_ n: Node) {
    var fields: Object = ["frame": n["frame"]]
    defer { send(["event": "release", "message": true, "id": n.id, "props": fields]) }
    let yuv = n["format"] == "yuv420"
    guard let w = Int(n["width"]), let h = Int(n["height"]),
      (1...16384).contains(w), (1...16384).contains(h)
    else {
      fields["error"] = "unsupported"
      return
    }
    let stride = yuv ? w * 4 : Int(n["stride"]) ?? w * 4
    guard !yuv || w % 2 == 0 && h % 2 == 0,
      (w * 4...131072).contains(stride),
      stride * h <= 256 * 1024 * 1024, ["xrgb8888", "argb8888", "yuv420"].contains(n["format"])
    else {
      fields["error"] = "unsupported"
      return
    }
    let fd: Int32
    #if os(macOS)
      let name = n["shm"]
      guard name.hasPrefix("/byo-m"), !name.dropFirst().contains("/") else {
        fields["error"] = "not-found"
        return
      }
      fd = apple_open_frame(name)
    #else
      let url = URL(fileURLWithPath: n["path"]).resolvingSymlinksInPath()
      let root = FileManager.default.temporaryDirectory.resolvingSymlinksInPath()
        .appendingPathComponent("byo-shared-\(getuid())")
      guard url.deletingLastPathComponent().path == root.path,
        url.lastPathComponent.hasPrefix("byo-f")
      else {
        fields["error"] = "not-found"
        return
      }
      fd = open(url.path, O_RDONLY | O_NOFOLLOW)
    #endif
    guard fd >= 0 else {
      fields["error"] = "not-found"
      return
    }
    defer { close(fd) }
    var status = stat()
    let count = yuv ? w * h * 3 / 2 : stride * h
    guard fstat(fd, &status) == 0, status.st_size >= count,
      let address = mmap(nil, count, PROT_READ, MAP_SHARED, fd, 0), address != MAP_FAILED
    else {
      fields["error"] = "not-found"
      return
    }
    defer { munmap(address, count) }
    let data: Data
    if yuv {
      var converted = Data(count: stride * h)
      let ok = converted.withUnsafeMutableBytes { raw in
        apple_decode_yuv(
          address.assumingMemoryBound(to: UInt8.self), raw.bindMemory(to: UInt8.self).baseAddress,
          w, h, n["color-range"] == "full", n["color-matrix"] == "bt709")
      }
      guard ok else {
        fields["error"] = "unsupported"
        return
      }
      data = converted
    } else {
      data = Data(bytes: address, count: count)
    }
    guard let source = CGDataProvider(data: data as CFData) else { return }
    let alpha: CGImageAlphaInfo = n["format"] == "argb8888" ? .premultipliedFirst : .noneSkipFirst
    let flags = CGBitmapInfo.byteOrder32Little.union(CGBitmapInfo(rawValue: alpha.rawValue))
    images.buffers[n.id] = CGImage(
      width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: stride,
      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: flags, provider: source, decode: nil,
      shouldInterpolate: false, intent: .defaultIntent)
  }
}

// Shadow layers are opt-in application styles, drawn behind the surface.
// A negative spread shrinks only the shadow, never the contents or hit area.
struct SurfaceShadow: View {
  let shape: UnevenRoundedRectangle
  let style: String
  func layer(_ y: CGFloat, _ blur: CGFloat, _ inset: CGFloat, _ opacity: Double = 0.1) -> some View
  {
    shape.inset(by: inset).fill(.black.opacity(opacity)).blur(radius: blur / 2).offset(y: y)
  }
  var body: some View {
    switch style {
    case "shadow-sm": layer(1, 2, 0, 0.05)
    case "shadow":
      layer(1, 3, 0)
      layer(1, 2, 1)
    case "shadow-md":
      layer(4, 6, 1)
      layer(2, 4, 2)
    case "shadow-lg":
      layer(10, 15, 3)
      layer(4, 6, 4)
    case "shadow-xl":
      layer(20, 25, 5)
      layer(8, 10, 6)
    case "shadow-2xl": layer(25, 50, 12, 0.25)
    default: EmptyView()
    }
  }
}

// A scene may follow the system or have an explicit BYO override. Always
// resolve automatic mode against that scene, including after switching apps.
@MainActor final class NativeAppearance: ObservableObject {
  static let shared = NativeAppearance()
  @Published private(set) var scheme: ColorScheme?
  @Published private(set) var accent: String?
  @Published private(set) var reading = Reading()
  private var snapshots = [ColorScheme: Data]()
  private let channels = NSHashTable<Channel>.weakObjects()
  var ready: Bool { !snapshots.isEmpty }

  func update(_ value: Object) {
    guard let light = value["light"] as? String, let dark = value["dark"] as? String else { return }
    snapshots = [.light: Data(light.utf8), .dark: Data(dark.utf8)]
    switch value["scheme"] as? String {
    case "light": scheme = .light
    case "dark": scheme = .dark
    default: scheme = nil
    }
    let color = value["accent"] as? String
    accent = color?.hasPrefix("#") == true ? color : nil
    let options = Reading(
      scale: (value["scale"] as? NSNumber)?.doubleValue ?? 1,
      reduceMotion: value["reduceMotion"] as? Bool == true,
      highContrast: value["contrast"] as? Bool == true)
    if options != reading { reading = options }
    for channel in channels.allObjects { publish(channel) }
  }
  func attach(_ channel: Channel) {
    channels.add(channel)
    publish(channel)
  }
  func publish(_ channel: Channel) {
    if let resolved = scheme ?? channel.sceneScheme, let frame = snapshots[resolved] {
      channel.write(frame)
    }
  }
}

struct SceneAppearance: ViewModifier {
  @ObservedObject private var appearance = NativeAppearance.shared
  @Environment(\.dynamicTypeSize) private var systemSize
  @Environment(\.accessibilityReduceMotion) private var systemMotion
  func body(content: Content) -> some View {
    let options = appearance.reading
    let scene = content.preferredColorScheme(appearance.scheme)
      .environment(\.reading, options)
      .transaction { transaction in
        if systemMotion || options.reduceMotion { transaction.disablesAnimations = true }
      }
      .tint(appearance.accent.flatMap { Color.resolve($0) })
      .onAppear {
        Provider.startSettings()
        #if !SNAPSHOT
          Provider.startHistory()
        #endif
      }
    #if os(iOS)
      scene.dynamicTypeSize(options.size(relativeTo: systemSize))
    #else
      scene.transformEnvironment(\.font) { font in
        if options.scale != 1 && font == nil { font = options.font(.body) }
      }
    #endif
  }
}
