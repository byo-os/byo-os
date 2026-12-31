import SwiftUI

struct CharacterGrid: View {
  @EnvironmentObject var host: Host
  @StateObject private var grid = Host()
  let node: Node

  var body: some View {
    Group {
      if let root = grid.nodes["unicode-root"] {
        Box(node: root).environmentObject(grid)
      } else {
        Color.clear
      }
    }
    .onChange(of: node.props as NSDictionary, initial: true) { _, _ in
      if grid.channel == nil {
        grid.channel = Channel()
        grid.phone = host.phone
        #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
          grid.probeFrames = host.probeFrames
          host.testCharacterGrid = grid
        #endif
      }
      let id = node.id
      grid.gridEvent = { [weak grid = grid, weak host = host] request in
        guard let host, let grid, let owner = host.nodes[id], owner.kind == "character-view" else {
          return
        }
        grid.exchangeCharacters(request, owner: owner, host: host)
      }
      grid.exchangeCharacters(["props": node.props], owner: node, host: host)
    }
    .onChange(of: host.phone) { _, phone in grid.phone = phone }
  }
}

extension Host {
  fileprivate func exchangeCharacters(_ request: Object, owner: Node, host: Host) {
    guard let result = channel?.exchange(Data(json(["characterGrid": request]).utf8), feed: false),
      let reply = try? JSONSerialization.jsonObject(with: result) as? Object
    else { return }
    if let page = reply["page"] as? String, !page.isEmpty {
      applyLocal(Data("\u{1b}_B\(page)\n\u{1b}\\".utf8))
    }
    for message in reply["events"] as? [Object] ?? [] {
      if let kind = message["kind"] as? String, let fields = message["props"] as? Object {
        host.event(owner, kind, fields)
      }
    }
  }
}
