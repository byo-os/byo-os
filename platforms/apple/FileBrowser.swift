import QuickLook
import SwiftUI
import UniformTypeIdentifiers

struct FileBrowserTools: ToolbarContent {
  @ObservedObject var session: FileSession
  var body: some ToolbarContent {
    #if os(macOS)
      ToolbarItemGroup(placement: .navigation) { arrows }
    #else
      ToolbarItemGroup(placement: .bottomBar) {
        arrows
        Spacer()
        if session.node.has("editable") {
          Button("New Folder", systemImage: "folder.badge.plus") { session.edit(nil) }
        }
        Spacer()
        if !session.selected.isEmpty { ShareLink(items: Array(session.selected)) }
      }
    #endif
    ToolbarItemGroup(placement: .primaryAction) {
      #if os(macOS)
        if session.node.has("editable") {
          Button("New Folder", systemImage: "folder.badge.plus") { session.edit(nil) }
        }
        if !session.selected.isEmpty { ShareLink(items: Array(session.selected)) }
      #endif
      Menu {
        #if os(iOS)
          if session.node.has("multiple") {
            Button(session.selecting ? "Done" : "Select", systemImage: "checkmark.circle") {
              session.selecting.toggle()
            }
          }
        #endif
        Picker(
          "View",
          selection: Binding(get: { session.options.mode }, set: { session.set(\.mode, $0) })
        ) {
          Label("List", systemImage: "list.bullet").tag("list")
          Label("Tree", systemImage: "list.bullet.indent").tag("tree")
          Label("Columns", systemImage: "rectangle.split.3x1").tag("columns")
          Label("Icons", systemImage: "square.grid.2x2").tag("grid")
        }
        Picker(
          "Sort",
          selection: Binding(get: { session.options.sort }, set: { session.set(\.sort, $0) })
        ) {
          ForEach(["name", "size", "modified", "kind"], id: \.self) { Text($0.capitalized).tag($0) }
        }
        Toggle(
          "Descending",
          isOn: Binding(get: { session.options.reverse }, set: { session.set(\.reverse, $0) }))
        Toggle(
          "Show Hidden Files",
          isOn: Binding(get: { session.options.hidden }, set: { session.set(\.hidden, $0) }))
        Toggle(
          "Show Info",
          isOn: Binding(get: { session.options.info }, set: { session.set(\.info, $0) }))
        if session.options.mode == "grid" {
          ControlGroup {
            Button("Smaller Icons", systemImage: "minus.magnifyingglass") {
              session.command("smaller")
            }
            Button("Actual Size", systemImage: "1.magnifyingglass") {
              session.command("usual-size")
            }
            Button("Larger Icons", systemImage: "plus.magnifyingglass") {
              session.command("larger")
            }
          }
        }
        if session.node.has("editable") {
          FileEditActions(session: session, history: session.operations)
        }
        Button("Refresh", systemImage: "arrow.clockwise") { session.reload() }
        if session.within.isEmpty {
          Button("Open Folder…", systemImage: "folder") {
            session.host?.choose(["mode": "folder"]) { urls in
              if let url = urls.first { session.navigate(url) }
            }
          }
        }
      } label: {
        Label("Options", systemImage: "ellipsis.circle")
      }
    }
  }
  @ViewBuilder var arrows: some View {
    Button("Back", systemImage: "chevron.backward") { session.command("back") }.disabled(
      session.history.isEmpty)
    Button("Forward", systemImage: "chevron.forward") { session.command("forward") }.disabled(
      session.future.isEmpty)
    Button("Up", systemImage: "arrow.up") { session.command("up") }.disabled(!session.canGoUp)
  }
}

struct FilesView: View {
  @EnvironmentObject var host: Host
  @ObservedObject var session: FileSession
  @Environment(\.horizontalSizeClass) var sizeClass
  @State private var sidebar: NavigationSplitViewVisibility = .all
  @State private var places = false
  var n: Node { session.node }
  var grid: Bool { session.options.mode == "grid" }
  var iconSize: CGFloat { CGFloat(session.options.iconSize) }
  var browser: Bool { n.kind == "file-browser" }
  var favorites: [URL] {
    if !session.within.isEmpty { return [Directory.url(session.within)] }
    #if os(macOS)
      let folders: [FileManager.SearchPathDirectory] = [
        .desktopDirectory, .documentDirectory, .downloadsDirectory, .picturesDirectory,
        .musicDirectory, .moviesDirectory,
      ]
      return [Directory.url("~")]
        + folders.compactMap { FileManager.default.urls(for: $0, in: .userDomainMask).first }
    #else
      return [Directory.documents]
        + host.files.scoped.filter { $0.hasDirectoryPath && $0 != Directory.documents }.sorted {
          $0.path < $1.path
        }
    #endif
  }
  func symbol(_ url: URL) -> String {
    if url.hasDirectoryPath {
      if url.path == Directory.url("~").path { return "house" }
      return [
        "Desktop": "desktopcomputer", "Documents": "doc", "Downloads": "arrow.down.circle",
        "Pictures": "photo", "Music": "music.note", "Movies": "film",
      ][url.lastPathComponent] ?? "folder"
    }
    guard let type = UTType(filenameExtension: url.pathExtension) else { return "doc" }
    if type.conforms(to: .image) { return "photo" }
    if type.conforms(to: .audio) { return "waveform" }
    if type.conforms(to: .movie) { return "film" }
    if type.conforms(to: .archive) { return "doc.zipper" }
    if type.conforms(to: .text) { return "doc.text" }
    return "doc"
  }
  @ViewBuilder func icon(_ item: Directory.Item, size: CGFloat) -> some View {
    #if os(macOS)
      Image(nsImage: NSWorkspace.shared.icon(forFile: item.id.path)).resizable().scaledToFit()
        .frame(width: size, height: size)
    #else
      Image(systemName: item.directory ? "folder.fill" : symbol(item.id)).resizable().scaledToFit()
        .frame(width: size, height: size).foregroundStyle(.tint)
    #endif
  }
  func select(_ url: URL, extend: Bool) {
    if extend && n.has("multiple") {
      if !session.selected.insert(url).inserted { session.selected.remove(url) }
    } else {
      session.selected = [url]
    }
  }
  @ViewBuilder func label(_ item: Directory.Item) -> some View {
    if grid {
      VStack {
        icon(item, size: iconSize)
        Text(item.name).lineLimit(2).truncationMode(.middle)
      }.padding(6).frame(maxWidth: .infinity, minHeight: iconSize + 44)
        .background(
          session.selected.contains(item.id) ? Color.accentColor.opacity(0.16) : .clear,
          in: RoundedRectangle(cornerRadius: 8))
    } else {
      HStack {
        icon(item, size: 24)
        VStack(alignment: .leading) {
          Text(item.name).lineLimit(1).truncationMode(.middle)
          #if os(iOS)
            if let date = item.modified {
              Text(
                [date.formatted(date: .abbreviated, time: .shortened), item.bytes].filter {
                  !$0.isEmpty
                }.joined(separator: "  ")
              ).font(.caption).foregroundStyle(.secondary)
            }
          #endif
        }
        Spacer()
        #if os(macOS)
          if session.options.mode != "columns" && session.options.columns.contains("kind") {
            Text(item.kind).lineLimit(1).foregroundStyle(.secondary).frame(
              width: 120, alignment: .leading)
          }
          if session.options.mode != "columns" && session.options.columns.contains("modified"),
            let date = item.modified
          {
            Text(date.formatted(date: .abbreviated, time: .shortened)).foregroundStyle(.secondary)
          }
          if session.options.mode != "columns" && session.options.columns.contains("size") {
            Text(item.bytes).foregroundStyle(.secondary).frame(width: 84, alignment: .trailing)
          }
        #else
          if item.directory { Image(systemName: "chevron.forward").foregroundStyle(.tertiary) }
        #endif
      }
    }
  }
  @ViewBuilder func control(_ item: Directory.Item) -> some View {
    #if os(macOS)
      label(item).contentShape(Rectangle()).onTapGesture(count: 2) { session.open(item.id) }
        .onTapGesture {
          if session.options.mode == "columns" && item.directory {
            session.open(item.id)
          } else {
            select(item.id, extend: NSEvent.modifierFlags.contains(.command))
          }
        }
    #else
      Button {
        if session.selecting { select(item.id, extend: true) } else { session.open(item.id) }
      } label: {
        label(item).contentShape(Rectangle()).overlay(alignment: .topTrailing) {
          if session.selecting {
            Image(
              systemName: session.selected.contains(item.id) ? "checkmark.circle.fill" : "circle"
            ).foregroundStyle(.tint)
          }
        }
      }.buttonStyle(.plain)
    #endif
  }
  func entry(_ item: Directory.Item) -> some View {
    let url = item.id
    return Group {
      if n.has("editable") {
        control(item).draggable(
          FileDrag(
            urls: session.selected.contains(url)
              ? [url] + session.selected.filter { $0 != url } : [url]
          )
        )
      } else {
        control(item).draggable(url)
      }
    }
    .modifier(FolderDestination(session: session, folder: item.directory ? url : nil))
    .contextMenu {
      Button("Open", systemImage: item.directory ? "folder" : "doc") { session.open(url) }
      if item.directory && n.has("tabs") {
        Button("Open in New Tab", systemImage: "plus.square") {
          session.selected = [url]
          session.command("tab")
        }
      } else if !item.directory {
        let handlers = Handlers.choices(url)
        if !handlers.isEmpty {
          Menu("Open With", systemImage: "square.and.arrow.up") {
            ForEach(handlers, id: \.self) { name in
              Button(catalog[name]?["Name"] ?? name, systemImage: catalog[name]?["Symbol"] ?? "app")
              {
                if Directory.allowed(url, within: session.within) { _ = host.openFile?(url, name) }
              }
            }
          }
        }
        Button("Quick Look", systemImage: "eye") {
          session.selected = [url]
          session.command("peek")
        }
      }
      Button("Get Info", systemImage: "info.circle") {
        session.selected = [url]
        session.set(\.info, true)
      }
      if n.has("editable") {
        Button("Duplicate", systemImage: "plus.square.on.square") {
          if !session.selected.contains(url) { session.selected = [url] }
          session.command("duplicate")
        }
        Button("Rename", systemImage: "pencil") { session.edit(url) }
        FileEditActions(session: session, history: session.operations, item: url)
      }
      ShareLink(item: url)
    }
  }
  var placesList: some View {
    List(
      selection: Binding<URL?>(
        get: { session.folder },
        set: {
          if let url = $0 {
            session.navigate(url)
            places = false
          }
        })
    ) {
      Section("Locations") {
        ForEach(favorites, id: \.self) { url in
          Label(Directory.title(url), systemImage: symbol(url)).tag(url).modifier(
            FolderDestination(session: session, folder: url))
        }
      }
      if session.within.isEmpty {
        Button("Open Folder…", systemImage: "folder.badge.plus") {
          places = false
          Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(400))
            host.choose(["mode": "folder"]) { urls in
              if let url = urls.first { session.navigate(url) }
            }
          }
        }
      }
    }.listStyle(.sidebar)
  }
  @ViewBuilder var files: some View {
    if session.options.mode == "columns" {
      ScrollViewReader { proxy in
        ScrollView(.horizontal) {
          HStack(spacing: 0) {
            ForEach(session.columns, id: \.self) { folder in
              Group {
                if folder == session.folder {
                  listing
                } else {
                  FileBranch(root: session, folder: folder) { branch in
                    List(branch.entries) { item in
                      Button {
                        session.open(item.id)
                      } label: {
                        Label(item.name, systemImage: symbol(item.id)).lineLimit(1)
                      }.buttonStyle(.plain)
                        .listRowBackground(
                          session.columns.contains(item.id)
                            ? Color.accentColor.opacity(0.16) : Color.clear)
                    }.listStyle(.plain)
                  }
                }
              }.frame(width: 264).id(folder)
              Divider()
            }
          }
        }
        .onChange(of: session.folder, initial: true) { _, folder in
          proxy.scrollTo(folder, anchor: .trailing)
        }
      }
    } else {
      listing
    }
  }
  @ViewBuilder var listing: some View {
    let items = session.filtered
    if !session.error.isEmpty {
      ContentUnavailableView {
        Label("Folder Error", systemImage: "exclamationmark.triangle")
      } description: {
        Text(session.error)
      } actions: {
        Button("Dismiss") {
          session.error = ""
          session.reload()
        }
      }
    } else if items.isEmpty {
      if session.loading {
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if !session.search.isEmpty {
        ContentUnavailableView.search(text: session.search)
      } else {
        ContentUnavailableView("Empty Folder", systemImage: "folder")
      }
    } else if session.options.mode == "tree" {
      List(selection: $session.selected) {
        ForEach(items) { item in
          FileTreeRow(root: session, item: item, row: entry)
        }
      }.listStyle(.plain)
    } else if grid {
      ScrollView {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: iconSize + 48))]) {
          ForEach(items) { item in entry(item) }
        }.padding()
      }
    } else {
      List(
        items,
        selection: Binding(
          get: { session.selected },
          set: { value in
            if n.has("multiple") || value.count <= 1 { session.selected = value }
          })
      ) { item in entry(item).tag(item.id) }.listStyle(.plain)
    }
  }
  @ViewBuilder var workspace: some View {
    if browser {
      Group {
        if sizeClass == .compact {
          files.toolbar {
            ToolbarItem(placement: .automatic) {
              Button("Locations", systemImage: "sidebar.left") { places = true }
            }
          }.sheet(isPresented: $places) {
            NavigationStack {
              placesList.navigationTitle("Browse").toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { places = false } }
              }
            }
          }
        } else {
          NavigationSplitView(columnVisibility: $sidebar) {
            placesList.navigationSplitViewColumnWidth(min: 150, ideal: 210)
          } detail: {
            files
          }
        }
      }.toolbar { FileBrowserTools(session: session) }
        .searchable(text: $session.search, isPresented: $session.finding, prompt: "Search Folder")
    } else {
      files
    }
  }
  var body: some View {
    workspace.modifier(FolderDestination(session: session, folder: session.folder))
      .quickLookPreview($host.preview)
      .modifier(FileCommands(session: session))
      .alert(
        "File Operation Failed",
        isPresented: Binding(
          get: { !session.operationError.isEmpty },
          set: { if !$0 { session.operationError = "" } }
        )
      ) {
        Button("OK") { session.operationError = "" }
      } message: {
        Text(session.operationError)
      }
      .onAppear { session.activate() }
      .inspector(
        isPresented: Binding(get: { session.options.info }, set: { session.set(\.info, $0) })
      ) {
        let item = session.entries.first { session.selected.contains($0.id) }
        if let item {
          List {
            icon(item, size: 96).frame(maxWidth: .infinity)
            Text(item.name).font(.headline).textSelection(.enabled)
            LabeledContent("Kind", value: item.kind)
            if let date = item.modified { LabeledContent("Modified", value: date.formatted()) }
            if !item.directory { LabeledContent("Size", value: item.bytes) }
            Text(item.id.path).font(.caption).textSelection(.enabled)
          }
        } else {
          ContentUnavailableView("No Selection", systemImage: "info.circle")
        }
      }
      .alert(session.original == nil ? "New Folder" : "Rename", isPresented: $session.editing) {
        TextField("Name", text: $session.filename)
        Button("Cancel", role: .cancel) {}
        Button("Save") { session.commit() }
      }
  }
}
