// Build-time only: icons for app bundles. Reads four lines for each app: its
// key, its name, its color, and the path of a picture, which can be empty.
import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])
let mac = CommandLine.arguments[2] == "mac"

func color(_ hex: String) -> NSColor {
  let value = UInt32(hex.dropFirst(), radix: 16) ?? 0x64748b
  return NSColor(
    srgbRed: CGFloat(value >> 16 & 255) / 255, green: CGFloat(value >> 8 & 255) / 255,
    blue: CGFloat(value & 255) / 255, alpha: 1)
}

func png(_ size: Int, _ title: String, _ accent: NSColor, _ picture: NSImage?) -> Data {
  let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
  let side = CGFloat(size)
  // iOS cuts the shape itself. On a Mac, the picture has the shape and a margin.
  let tile = NSRect(x: 0, y: 0, width: side, height: side).insetBy(
    dx: mac ? side * 0.098 : 0, dy: mac ? side * 0.098 : 0)
  let radius = mac ? tile.width * 0.225 : 0
  let shape = NSBezierPath(roundedRect: tile, xRadius: radius, yRadius: radius)
  if let picture {
    if !mac {
      NSColor.white.setFill()
      shape.fill()
    }
    picture.draw(
      in: mac
        ? NSRect(x: 0, y: 0, width: side, height: side)
        : tile.insetBy(
          dx: side * 0.1, dy: side * 0.1))
  } else {
    NSGradient(
      starting: accent.blended(withFraction: 0.22, of: .white)!,
      ending: accent.blended(withFraction: 0.12, of: .black)!)!.draw(in: shape, angle: -90)
    let text = NSAttributedString(
      string: String(title.prefix(1)),
      attributes: [
        .font: NSFont.systemFont(ofSize: tile.height * 0.56, weight: .semibold),
        .foregroundColor: NSColor.white,
      ])
    let bounds = text.size()
    text.draw(at: NSPoint(x: tile.midX - bounds.width / 2, y: tile.midY - bounds.height / 2))
  }
  NSGraphicsContext.current?.flushGraphics()
  return bitmap.representation(using: .png, properties: [:])!
}

var lines: [String] = []
while let line = readLine() { lines.append(line) }
while lines.count % 4 != 0 { lines.append("") }
for i in stride(from: 0, to: lines.count, by: 4) {
  let (key, title, accent) = (lines[i], lines[i + 1], color(lines[i + 2]))
  let picture = lines[i + 3].isEmpty ? nil : NSImage(contentsOfFile: lines[i + 3])
  if mac {
    let set = folder.appendingPathComponent(key + ".iconset")
    try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
    for size in [16, 32, 128, 256, 512] {
      for scale in [1, 2] {
        let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
        try png(size * scale, title, accent, picture).write(to: set.appendingPathComponent(name))
      }
    }
    let convert = Process()
    convert.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
    convert.arguments = [
      "-c", "icns", set.path, "-o", folder.appendingPathComponent(key + ".icns").path,
    ]
    try convert.run()
    convert.waitUntilExit()
    if convert.terminationStatus != 0 { exit(1) }
    try FileManager.default.removeItem(at: set)
  } else {
    try png(1024, title, accent, picture).write(to: folder.appendingPathComponent(key + ".png"))
  }
}
