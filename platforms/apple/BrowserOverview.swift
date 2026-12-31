import SwiftUI
import WebKit

extension BrowserTab {
  var privatePage: Bool { !configuration.websiteDataStore.isPersistent }
  var site: String { url?.host ?? saved?.url.host ?? "" }
}

extension Browsing {
  func group(privatePages: Bool, pinned: Bool) -> [BrowserTab] {
    tabs.filter { $0.privatePage == privatePages && $0.pinned == pinned }
  }

  func move(_ pages: [BrowserTab], from source: IndexSet, to destination: Int) {
    guard let first = pages.first, !source.isEmpty,
      source.allSatisfy(pages.indices.contains), (0...pages.count).contains(destination)
    else { return }
    let indices = tabs.indices.filter {
      tabs[$0].privatePage == first.privatePage && tabs[$0].pinned == first.pinned
    }
    // Ignore stale drags if a page closed or changed groups in the meantime.
    guard indices.map({ tabs[$0] }) == pages else { return }
    let current = web
    var moved = pages
    moved.move(fromOffsets: source, toOffset: destination)
    var next = tabs
    for (index, page) in zip(indices, moved) { next[index] = page }
    tabs = next
    active = next.firstIndex(of: current)!
    if !first.privatePage { remember() }
  }

  func togglePin(_ page: BrowserTab) {
    guard let index = tabs.firstIndex(of: page), page.snapshot != nil else { return }
    let current = web
    var next = tabs
    next.remove(at: index)
    page.pinned.toggle()
    next.insert(page, at: next.prefix(while: { $0.pinned }).count)
    tabs = next
    active = next.firstIndex(of: current)!
    remember()
  }

  func closeTab(_ page: BrowserTab) {
    guard let index = tabs.firstIndex(of: page) else { return }
    let current = web
    let saved = page.snapshot
    if let saved {
      closed.append(saved)
      if closed.count > 25 { closed.removeFirst() }
    }
    page.findOnPage(.close)
    page.stopLoading()
    page.uiDelegate = nil
    page.navigationDelegate = nil
    var next = tabs
    next.remove(at: index)
    if current === page {
      // Prefer a neighbor in the same browsing mode. Closing an ordinary
      // page must never reveal a private one behind the overview.
      let neighbor =
        next[..<index].lastIndex { $0.privatePage == page.privatePage }
        ?? next[index...].firstIndex { $0.privatePage == page.privatePage }
      if next.isEmpty || (neighbor == nil && !page.privatePage) {
        next.append(makeTab(privateTab: false))
      }
      active = neighbor ?? (page.privatePage ? 0 : next.count - 1)
      tabs = next
      select(active)
    } else {
      active = next.firstIndex(of: current)!
      tabs = next
    }
    if page.privatePage && !next.contains(where: { $0.privatePage }) {
      privateDownloads.discardAll()
    }
    if saved != nil { remember(clearIfEmpty: true) }
  }
}

struct BrowserOverview: View {
  @ObservedObject var state: Browsing
  @State private var privatePages: Bool
  @State private var query = ""
  @Environment(\.dismiss) private var dismiss

  init(state: Browsing) {
    self.state = state
    _privatePages = State(initialValue: state.isPrivate)
  }

  private func visible(_ pinned: Bool) -> [BrowserTab] {
    state.group(privatePages: privatePages, pinned: pinned).filter {
      query.isEmpty || $0.label.localizedStandardContains(query)
        || $0.site.localizedStandardContains(query)
    }
  }
  @ViewBuilder private func rows(_ pages: [BrowserTab]) -> some View {
    ForEach(pages, id: \.self) { page in
      HStack(spacing: 12) {
        Button {
          guard let index = state.tabs.firstIndex(of: page) else { return }
          state.select(index)
          dismiss()
        } label: {
          HStack(spacing: 12) {
            Image(systemName: page.pinned ? "pin.fill" : privatePages ? "hand.raised" : "globe")
              .foregroundStyle(.secondary).frame(width: 20)
            VStack(alignment: .leading, spacing: 3) {
              Text(verbatim: page.label).lineLimit(1)
              if !page.site.isEmpty && page.site != page.label {
                Text(verbatim: page.site).foregroundStyle(.secondary).font(.caption).lineLimit(1)
              }
            }
            Spacer()
            if page === state.web { Image(systemName: "checkmark").foregroundStyle(.tint) }
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(page === state.web ? .isSelected : [])
        Button("Close Tab", systemImage: "xmark.circle.fill") { state.closeTab(page) }
          .labelStyle(.iconOnly).buttonStyle(.borderless).foregroundStyle(.secondary)
          .accessibilityLabel("Close \(page.label)")
      }
      .padding(.vertical, 4)
      .contextMenu {
        if page.snapshot != nil {
          Button(
            page.pinned ? "Unpin Tab" : "Pin Tab", systemImage: page.pinned ? "pin.slash" : "pin"
          ) {
            state.togglePin(page)
          }
        }
        Button("Close Tab", systemImage: "xmark", role: .destructive) { state.closeTab(page) }

      }
      #if os(iOS)
        .swipeActions(edge: .trailing) {
          Button("Close Tab", systemImage: "xmark", role: .destructive) { state.closeTab(page) }
        }
        .swipeActions(edge: .leading) {
          if page.snapshot != nil {
            Button(
              page.pinned ? "Unpin Tab" : "Pin Tab", systemImage: page.pinned ? "pin.slash" : "pin"
            ) {
              state.togglePin(page)
            }
          }
        }
      #endif
      .moveDisabled(!query.isEmpty || pages.count < 2)
    }
    .onMove { from, to in
      if query.isEmpty { state.move(pages, from: from, to: to) }
    }
  }

  private var addTab: some View {
    Button(privatePages ? "New Private Tab" : "New Tab", systemImage: "plus") {
      state.add(privateTab: privatePages)
      state.focusAfterOverview = true
      dismiss()
    }
  }

  var body: some View {
    let pinned = visible(true)
    let regular = visible(false)
    NavigationStack {
      VStack(spacing: 0) {
        Picker("Browsing Mode", selection: $privatePages) {
          Text("Tabs").tag(false)
          Label("Private", systemImage: "hand.raised").tag(true)
        }.pickerStyle(.segmented).labelsHidden().padding()
          .onChange(of: privatePages) { query = "" }
        List {
          if !pinned.isEmpty { Section("Pinned") { rows(pinned) } }
          if !regular.isEmpty { Section { rows(regular) } }
        }
        .overlay {
          if regular.isEmpty && pinned.isEmpty {
            if query.isEmpty {
              ContentUnavailableView(
                privatePages ? "No Private Tabs" : "No Tabs",
                systemImage: privatePages ? "hand.raised" : "square.on.square")
            } else {
              ContentUnavailableView.search(text: query)
            }
          }
        }
        .searchable(text: $query, prompt: "Search Tabs")
      }
      .navigationTitle("All Tabs")
      #if os(macOS)
        .safeAreaInset(edge: .bottom, spacing: 0) {
          VStack(spacing: 0) {
            Divider()
            HStack {
              addTab
              Spacer()
              Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }.padding()
          }
        }
      #else
        .toolbar {
          ToolbarItem(placement: .primaryAction) { addTab }
          ToolbarItem(placement: .cancellationAction) {
            EditButton().disabled(!query.isEmpty || max(pinned.count, regular.count) < 2)
          }
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
        .navigationBarTitleDisplayMode(.inline)
      #endif
    }
    #if os(macOS)
      .frame(minWidth: 440, idealWidth: 500, minHeight: 380, idealHeight: 460)
    #endif
  }
}
