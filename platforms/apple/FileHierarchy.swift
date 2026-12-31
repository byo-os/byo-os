import SwiftUI

// Each visible branch owns its watcher. Closing a disclosure or leaving column
// view releases the child without changing the controller's current folder.
struct FileBranch<Content: View>: View {
  @ObservedObject var root: FileSession
  @StateObject private var branch: FileSession
  let content: (FileSession) -> Content

  init(root: FileSession, folder: URL, @ViewBuilder content: @escaping (FileSession) -> Content) {
    self.root = root
    _branch = StateObject(wrappedValue: FileSession(root.node, host: nil, at: folder))
    self.content = content
  }

  var body: some View {
    Group {
      if !branch.error.isEmpty {
        Text(branch.error).foregroundStyle(.secondary)
      } else if branch.loading && branch.entries.isEmpty {
        ProgressView()
      } else {
        content(branch)
      }
    }
    .onAppear {
      branch.options = root.options
      branch.activate()
    }
    .onChange(of: root.options) { _, options in
      branch.options = options
      branch.reload()
    }
    .onDisappear { branch.close() }
  }
}

struct FileTreeRow<Row: View>: View {
  @ObservedObject var root: FileSession
  let item: Directory.Item
  let row: (Directory.Item) -> Row
  @State private var expanded = false
  var body: some View {
    if item.directory {
      DisclosureGroup(isExpanded: $expanded) {
        if expanded {
          FileBranch(root: root, folder: item.id) { child in
            ForEach(child.entries) { entry in
              FileTreeRow(root: root, item: entry, row: row)
            }
          }
        }
      } label: {
        row(item).tag(item.id)
      }
    } else {
      row(item).tag(item.id)
    }
  }
}
