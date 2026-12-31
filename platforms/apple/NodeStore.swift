import Observation

// SwiftUI tracks the exact key paths read by each body, including a lookup
// that currently returns nil. Keep snapshots immutable for event handlers.
final class NodeStore: Observable {
  private let registrar = ObservationRegistrar()
  private var storage: [String: Node] = [:]
  private var index: [String: Set<String>] = [:]
  private static let indexed: Set<String> = [
    "source-list", "toolbar", "document-title", "media-view", "tab-view", "navigation-view",
    "text-field",
  ]

  var keys: Dictionary<String, Node>.Keys { storage.keys }
  var values: Dictionary<String, Node>.Values { storage.values }
  var count: Int { storage.count }
  var isEmpty: Bool { storage.isEmpty }

  private subscript(kind kind: String) -> Set<String> {
    registrar.access(self, keyPath: \.[kind: kind])
    return index[kind] ?? []
  }

  func matching(_ kind: String) -> [Node] {
    precondition(Self.indexed.contains(kind))
    return self[kind: kind].sorted().compactMap { self[$0] }
  }

  // Preserve the controller's traversal order without subscribing the
  // window's chrome to every descendant in unrelated panes.
  func paths(to kind: String) -> Set<String> {
    var result = Set<String>()
    for node in matching(kind) {
      if kind == "text-field", node["purpose"] != "search" { continue }
      var cursor: Node? = node
      while let item = cursor, result.insert(item.id).inserted {
        cursor = item.parent.flatMap { self[$0] }
      }
    }
    return result
  }

  subscript(_ id: String) -> Node? {
    get {
      registrar.access(self, keyPath: \.[id])
      return storage[id]
    }
    set {
      let old = storage[id]?.kind
      let next = newValue?.kind
      registrar.withMutation(of: self, keyPath: \.[id]) {
        storage[id] = newValue
      }
      guard old != next else { return }
      if let old, Self.indexed.contains(old) {
        registrar.withMutation(of: self, keyPath: \.[kind: old]) {
          _ = index[old]?.remove(id)
        }
      }
      if let next, Self.indexed.contains(next) {
        registrar.withMutation(of: self, keyPath: \.[kind: next]) {
          _ = index[next, default: []].insert(id)
        }
      }
    }
  }

  func resize(phone: Bool) {
    for id in Array(keys) {
      guard let node = storage[id] else { continue }
      self[id] = Node(node.baseRecord, phone: phone, sharing: node.live)
    }
  }
}
