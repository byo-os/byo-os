import SwiftUI

extension Host {
  func sourceExpanded(_ heading: Node) -> Binding<Bool> {
    Binding(
      get: {
        !(self.sourceCollapsed[heading.id] ?? heading.has("collapsed"))
      },
      set: { expanded in
        guard heading.has("collapsible"), !heading.has("disabled"),
          (self.sourceCollapsed[heading.id] ?? heading.has("collapsed")) == expanded
        else { return }
        self.sourceCollapsed[heading.id] = !expanded
        self.event(heading, "change", ["collapsed": String(!expanded)])
      })
  }

  // One click can invoke both List's selection binding and the row gesture.
  // Coalesce only for this run loop turn. Tapping the selected row again is
  // a real select event, needed to re-enter a compact detail page.
  func chooseSource(_ list: Node, _ item: Node, _ index: Int) {
    guard !list.has("disabled"), !item.has("heading"), !item.has("editing"), !item.has("disabled"),
      index >= 0, pendingSourceSelection[list.id] != index
    else { return }
    pendingSourceSelection[list.id] = index
    DispatchQueue.main.async { [weak self] in
      guard let self, self.pendingSourceSelection[list.id] == index else { return }
      self.pendingSourceSelection[list.id] = nil
      // Device discovery can insert a row between the initial click and
      // the deferred event. Follow the same item, never the old position.
      guard let current = self.nodes[item.id], current.parent == list.id,
        let live = self.nodes[list.id], live.kind == list.kind, !live.has("disabled"),
        !current.has("disabled"), !current.has("heading"), !current.has("editing"), !current.hidden
      else { return }
      let position = Int(current["index"]) ?? index
      guard position >= 0, position < (Int(live["count"]) ?? live.children.count) else { return }
      // A full-row event layer handles the press itself (for example,
      // a visibility toggle). It must not also navigate or select the row.
      if let overlay = self.children(current).first(where: {
        $0.kind == "view" && $0.classes.contains("absolute") && $0.classes.contains("inset-0")
          && $0.inputEvents.contains("pointerdown") && !$0.inputEvents.contains("dragover")
      }) {
        self.event(overlay, "pointerdown", ["button": "0", "buttons": "1", "target": overlay.id])
        return
      }
      let value = String(position)
      if self.moreList == live.id { self.moreList = nil }
      self.revealDetail(from: live)
      self.selections[live.id] = value
      self.event(live, "select", ["selected": value, "current": value])
      if self.phone && live["tap"] == "open" { self.event(live, "open", ["index": value]) }
    }
  }

  func sourceSlot(_ item: Node, _ name: String) -> [Node] {
    nodes["/slot/" + item.id + "/" + name].map(children) ?? []
  }
}

struct SourceList: View {
  @Environment(\.reading) var reading
  @ObservedObject var host: Host
  let node: Node
  let count: Int
  let items: [Int: Node]

  var selection: Binding<Int?> {
    Binding(
      get: {
        guard let index = Int(host.selections[node.id] ?? node["selected"]),
          let item = items[index], !item.has("editing"), !item.has("heading")
        else { return nil }
        return index
      },
      set: { index in
        if let index, let item = items[index] { host.chooseSource(node, item, index) }
      })
  }

  @ViewBuilder func slots(_ item: Node, _ name: String) -> some View {
    ForEach(host.sourceSlot(item, name)) { child in Widget(n: child).environmentObject(host) }
  }

  @ViewBuilder func label(_ item: Node) -> some View {
    VStack(alignment: .leading, spacing: 2) {
      if host.sourceSlot(item, "label").isEmpty {
        Text(verbatim: item.title).lineLimit(item["detail"].isEmpty ? 2 : 1)
      } else {
        slots(item, "label")
      }
      if !item["detail"].isEmpty {
        Text(verbatim: item["detail"]).font(reading.font(.caption)).foregroundStyle(.secondary)
          .lineLimit(2)
      }
    }
  }

  @ViewBuilder func action(_ item: Node) -> some View {
    if !item["action"].isEmpty {
      let icon = Node(["id": item.id, "kind": "icon", "props": ["name": item["action-icon"]]])
        .symbol
      Button {
        host.event(item, "press")
      } label: {
        if let icon {
          Label(item["action"], systemImage: icon).labelStyle(.iconOnly)
        } else {
          Text(verbatim: item["action"])
        }
      }.buttonStyle(.borderless).help(item["action"])
    }
    slots(item, "end")
  }

  @ViewBuilder func row(_ item: Node, _ index: Int) -> some View {
    let locked = item.has("disabled") || item.has("editing")
    HStack {
      HStack {
        if !host.sourceSlot(item, "start").isEmpty {
          // A flex row in the leading slot should measure its contents
          // before the label is offered the rest of the native cell.
          slots(item, "start").fixedSize(horizontal: true, vertical: false)
          label(item).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        } else if let icon = item.symbol {
          Label {
            label(item)
          } icon: {
            Image(systemName: icon)
          }
        } else {
          label(item)
        }
        Spacer(minLength: 0)
        if !item["count"].isEmpty {
          Text(item["count"]).foregroundStyle(.secondary).monospacedDigit()
        }
        if host.phone && !locked && item["action"].isEmpty {
          Image(systemName: "chevron.forward").font(.caption.bold()).foregroundStyle(.tertiary)
        }
      }
      .contentShape(Rectangle())
      .onTapGesture { host.chooseSource(node, item, index) }
      action(item)
    }
    .padding(.leading, min(16, max(0, item.number("level"))) * 14)
    .badge(item["badge"].isEmpty ? nil : Text(item["badge"]))
    .disabled(item.has("disabled"))
    .selectionDisabled(locked || !item["action"].isEmpty || !host.sourceSlot(item, "end").isEmpty)
    .modifier(RowMenu(list: node, item: item, index: index))
    #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
      .background {
        if RowProbe.enabled {
          RowProbe(host: host, key: item.id).allowsHitTesting(false)
        }
      }
    #endif
    .accessibilityIdentifier(item.id)
    .tag(index)
    .id(index)
  }

  @ViewBuilder func rows(_ range: Range<Int>) -> some View {
    ForEach(range, id: \.self) { i in
      if let item = items[i] { row(item, i) }
    }
  }

  @ViewBuilder func group(_ start: Int, _ end: Int) -> some View {
    let range = (start + 1)..<end
    if let heading = items[start] {
      let header = HStack {
        Text(verbatim: heading.title)
        Spacer()
        action(heading)
      }
      if heading.has("collapsible") {
        let expanded = host.sourceExpanded(heading)
        #if os(iOS)
          if host.phone {
            Section {
              DisclosureGroup(isExpanded: expanded) {
                rows(range)
              } label: {
                header
              }
            }
          } else {
            Section(isExpanded: expanded) {
              rows(range)
            } header: {
              header
            }
          }
        #else
          Section(isExpanded: expanded) {
            rows(range)
          } header: {
            header
          }
        #endif
      } else {
        Section {
          rows(range)
        } header: {
          header
        }
      }
    } else if !range.isEmpty {
      Section { rows(range) }
    }
  }

  var body: some View {
    let headings =
      [-1]
      + items.keys.filter { items[$0]?.has("heading") == true && $0 >= 0 && $0 < count }.sorted()
      + [count]
    let list = List(selection: selection) {
      ForEach(0..<(headings.count - 1), id: \.self) { j in
        group(headings[j], headings[j + 1])
      }
    }
    #if os(iOS)
      let styled =
        host.phone ? AnyView(list.listStyle(.insetGrouped)) : AnyView(list.listStyle(.sidebar))
    #else
      let styled = list.listStyle(.sidebar)
    #endif
    // A native column can be recreated after a compact navigation or
    // scene change. Restore its selection once the selected row exists.
    // Explicit reveals take precedence and never alter the selection.
    styled.task(id: selection.wrappedValue) {
      guard let index = selection.wrappedValue else { return }
      await Task.yield()
      guard !Task.isCancelled, host.reveal[node.id] == nil else { return }
      host.reveal[node.id] = ListJump(index: index)
    }.onChange(of: count, initial: true) { _, size in
      if node.has("count") && size > 0 {
        host.event(node, "range", ["first": "0", "last": String(size - 1)])
      }
    }
  }
}
