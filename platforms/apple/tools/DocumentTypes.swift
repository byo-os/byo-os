// Build-time lookup only. Use the system registry for public file types,
// never dynamically generated identifiers or arbitrary URL schemes.
import Foundation
import UniformTypeIdentifiers

var mapping: [String: [String]] = [:]
var extensions: [String: [String]] = [:]
for mime in CommandLine.arguments.dropFirst() {
  if let type = UTType(mimeType: mime, conformingTo: .data),
    type.isDeclared && !type.isDynamic && type.preferredFilenameExtension != nil
  {
    mapping[type.identifier, default: []].append(mime)
    extensions[type.identifier] = type.tags[.filenameExtension]
  }
}
// MIME and filename lookups are not inverses. For example, the preferred
// type for audio/mp4 lists .mp4, while Files uses a separate type for .m4a.
var portable: [String: String] = [:]
while let line = readLine() {
  let pair = line.split(separator: "\t").map(String.init)
  guard pair.count == 2 else { continue }
  let ext = pair[0]
  let mime = pair[1]
  portable[ext] = mime
  guard !ext.contains("."), let type = UTType(filenameExtension: ext),
    type.isDeclared, type.conforms(to: .data), type != .data,
    mapping[type.identifier] == nil, type.preferredFilenameExtension != nil
  else { continue }
  mapping[type.identifier] = [mime]
  extensions[type.identifier] = type.tags[.filenameExtension]
}
FileHandle.standardOutput.write(
  try PropertyListSerialization.data(
    fromPropertyList: ["mime": mapping, "extensions": extensions, "portable": portable],
    format: .xml, options: 0))
