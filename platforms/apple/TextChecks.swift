#if SNAPSHOT || targetEnvironment(simulator)
  import SwiftUI

  @MainActor enum TextChecks {
    static func run() -> String? {
      let sample = Node([
        "kind": "text-field", "id": "field",
        "props": ["default-value": "Pear", "purpose": "password", "read-only": true],
      ])
      guard sample.initialText == "Pear", sample.password, sample.readOnly,
        let selection = FieldSelection(["from": "1", "to": "2"])?.bounds(in: "a🍏b"),
        String("a🍏b"[selection]) == "🍏"
      else { return "text field traits" }
      let original = "A🪴B🪴C"
      let document = Node([
        "kind": "text-field", "id": "probe",
        "props": ["value": original, "rich": true, "spans": "1-2 bold, 3-4 italic"],
      ])
      let host = Host()
      let field = PlatformText()
      let editor = TextSession(document)
      editor.update(host, document, field)
      guard let storage = editor.storage else { return "TextKit storage" }
      let undo = field.undoManager ?? editor.detachedUndo
      undo.groupsByEvent = false
      editor.command("select", ["from": "1", "to": "2"])
      let initial = editor.selection
      let ranges = ["ranges": "1-2, 3-4"]
      editor.command("mark", ranges)
      guard editor.marked == [NSRange(location: 1, length: 2), NSRange(location: 4, length: 2)],
        storage.attribute(.backgroundColor, at: 1, effectiveRange: nil) == nil
      else { return "find marks" }
      undo.beginUndoGrouping()
      editor.command("replace", ["ranges": "1-2, 3-4", "text": "fig"])
      undo.endUndoGrouping()
      guard storage.string == "AfigBfigC", editor.marked.isEmpty, editor.selection.location == 4,
        undo.canUndo
      else { return "replace all" }
      let rebuilt = TextSession(document)
      let replacement = PlatformText()
      rebuilt.update(host, document, replacement)
      guard rebuilt.storage?.string == storage.string, rebuilt.selection == editor.selection,
        let restored = rebuilt.storage,
        rebuilt.styles(restored.attributes(at: 5, effectiveRange: nil)) == ["italic"]
      else { return "rich text remount" }
      editor.command("undo", [:])
      guard storage.string == original, editor.selection == initial, !undo.canUndo, undo.canRedo,
        editor.styles(storage.attributes(at: 4, effectiveRange: nil)) == ["italic"]
      else { return "replace undo" }
      editor.command("redo", [:])
      guard storage.string == "AfigBfigC",
        editor.styles(storage.attributes(at: 5, effectiveRange: nil)) == ["italic"]
      else { return "replace redo" }
      editor.command("undo", [:])
      undo.beginUndoGrouping()
      editor.command("format", ["style": "italic"])
      undo.endUndoGrouping()
      guard editor.styles(storage.attributes(at: 1, effectiveRange: nil)) == ["bold", "italic"]
      else { return "apply format" }
      editor.command("undo", [:])
      guard editor.styles(storage.attributes(at: 1, effectiveRange: nil)) == ["bold"] else {
        return "format undo"
      }
      for bad in ["0-2, 1-3", "0-1, 4-200", "0-1, broken", "-1-3"] {
        guard editor.ranges(bad) == nil else { return "invalid edit ranges" }
      }
      field.isEditable = false
      editor.command("replace", ["text": "bad"])
      editor.command("format", ["style": "strike"])
      guard storage.string == original,
        editor.styles(storage.attributes(at: 1, effectiveRange: nil)) == ["bold"]
      else { return "readonly" }
      return nil
    }
  }
#endif
