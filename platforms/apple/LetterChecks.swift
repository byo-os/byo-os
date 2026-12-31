#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkLetters() async -> String? {
      let sample = LetterIndex("0 #\n2 A\n2 B\n1 invalid\n5 ㄱ\n9 Z", count: 9, headings: true)
      guard sample.parts.map(\.label) == ["#", "A", "B", "ㄱ", "Z"],
        sample.next(from: 1, down: true)?.row == 3, sample.next(from: 6, down: false)?.row == 3,
        sample.next(from: 6, down: true) == nil, sample.headings == [0, 2, 5]
      else { return "section boundaries" }
      guard environment["XDG_DATA_HOME"] != nil else { return "missing isolated contacts" }
      let path = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString + ".vcf")
      var data = ""
      for (index, letter) in "ABCDEFGHIJKLMNOPQRSTUVWXYZ".enumerated() {
        // Leave Q empty and put four more cards in P to keep Z at row 100.
        if letter == "Q" { continue }
        let extra = letter == "P" ? ["lake", "peak", "crest", "hill"] : []
        for (offset, suffix) in (["lane", "river", "vale"] + extra).enumerated() {
          let name = String(letter) + suffix
          data += [
            "BEGIN:VCARD", "VERSION:3.0", "N:\(name);\(name);;;", "FN:\(name) \(name)",
            "EMAIL:person\(index)-\(offset)@example.invalid", "END:VCARD", "",
          ].joined(separator: "\r\n")
        }
      }
      do { try data.write(to: path, atomically: true, encoding: .utf8) } catch {
        return "index fixture"
      }
      defer { try? FileManager.default.removeItem(at: path) }
      guard receiveDocument(path) else { return "index import" }
      let host = current
      func wait(_ ready: () -> Bool) async -> Bool {
        for _ in 0..<220 {
          if ready() { return true }
          try? await Task.sleep(for: .milliseconds(80))
        }
        return false
      }
      func mounted(_ row: Int) -> Bool {
        host.testRows.allObjects.contains { $0.key == "people/\(row)" && $0.visible }
      }
      func status() -> String {
        let visible = host.testRows.allObjects.filter { $0.visible }.map(\.key).sorted()
        var details = "pending=" + String(describing: host.reveal["people"]?.index)
        #if os(iOS)
          var parent = host.testRows.allObjects.first { $0.visible }?.superview
          while let view = parent, !(view is UICollectionView) { parent = view.superview }
          if let list = parent as? UICollectionView {
            details +=
              " offset=\(list.contentOffset.y) extent=\(list.contentSize.height) height=\(list.bounds.height) inset=\(list.adjustedContentInset)"
          }
        #endif
        return details + " " + visible.joined(separator: ",") + " " + host.issue
      }
      guard await wait({ host.nodes["people"]?["count"] == "104" && mounted(1) }),
        let list = host.nodes["people"]
      else { return "initial index " + status() }
      let sections = LetterIndex(list["sections"], count: 104, headings: list.has("headings"))
      guard sections.parts.count == 26, sections.parts.last?.range == 100..<104,
        sections.next(from: 1, down: true)?.row == 5
      else { return "directory sections" }
      let selected = host.selections[list.id] ?? list["selected"]
      guard sections.parts[16].range == 68..<68 else { return "empty letter" }
      #if os(iOS)
        var ancestor = host.testRows.allObjects.first { $0.key == "people/1" }?.superview
        while let view = ancestor, !(view is UICollectionView) { ancestor = view.superview }
        if #available(iOS 26, *), let collection = ancestor as? UICollectionView,
          let source = collection.dataSource, let titles = source.indexTitles?(for: collection)
        {
          guard let offset = titles.firstIndex(of: "R"),
            let target = source.collectionView?(
              collection, indexPathForIndexTitle: "R", at: offset)
          else { return "native index titles " + titles.joined(separator: ",") }
          let row = target.item == NSNotFound ? 0 : target.item
          guard target.section < collection.numberOfSections,
            row < collection.numberOfItems(inSection: target.section)
          else { return "native index path \(target) of \(collection.numberOfSections)" }
          collection.scrollToItem(
            at: IndexPath(item: row, section: target.section), at: .top, animated: false)
        } else {
          host.applyListMessage(list.id, kind: "reveal", value: "68")
        }
      #else
        host.applyListMessage(list.id, kind: "reveal", value: "68")
      #endif
      guard await wait({ mounted(68) && host.nodes["row-69-in"] != nil }) else {
        return "middle letter " + status()
      }
      host.applyListMessage(list.id, kind: "reveal", value: "103")
      guard await wait({ mounted(103) && host.nodes["row-103-in"] != nil }),
        (host.selections[list.id] ?? host.nodes[list.id]?["selected"]) == selected
      else { return "last letter " + status() }
      #if os(macOS)
        guard sections.navigate(host, list: list, from: 101, down: false),
          await wait({ mounted(97) && host.nodes[list.id]?["selected"] == "97" })
        else {
          return "previous letter selection " + status()
        }
      #endif
      host.applyListMessage(list.id, kind: "reveal", value: "0")
      guard await wait({ mounted(0) && host.nodes["row-1-in"] != nil }) else {
        return "first letter " + status()
      }
      #if os(iOS)
        // Cross the empty section, evict the initial range, and reverse
        // direction without waiting for the next batch of row contents.
        for index in [103, 0, 69, 1, 103, 0, 103, 0] {
          host.applyListMessage(list.id, kind: "reveal", value: String(index))
          guard await wait({ mounted(index) && host.reveal[list.id] == nil }),
            (host.selections[list.id] ?? host.nodes[list.id]?["selected"]) == selected
          else { return "repeated jump \(index) " + status() }
        }
        guard await wait({ host.nodes["row-1-in"] != nil }) else {
          return "missing first contact after jumps " + status()
        }
      #endif
      return nil
    }
  }
#endif
