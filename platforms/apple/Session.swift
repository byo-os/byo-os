import Combine
import Foundation
import SwiftUI

typealias Object = [String: Any]
#if SNAPSHOT
  let resources = Bundle(
    path: FileManager.default.currentDirectoryPath + "/target/apple/macosx/BYO.app")!
#else
  let resources = Bundle.main
#endif
let apps = resources.object(forInfoDictionaryKey: "Controllers") as? [String: String] ?? [:]
let environment = ProcessInfo.processInfo.environment
// Test sessions must not read or replace saved drafts and preferences.
let sessionDefaults: UserDefaults? = {
  #if SNAPSHOT
    return nil
  #else
    if environment["BYO_DOCUMENT_TEST"] == "1" || environment["BYO_WINDOWS_TEST"] == "1"
      || environment["BYO_SIMULATOR_TEST"] == "1"
    {
      return nil
    }
    return .standard
  #endif
}()
func json(_ value: Any) -> String {
  guard let data = try? JSONSerialization.data(withJSONObject: value) else { return "" }
  return String(decoding: data, as: UTF8.self)
}

// Keep commonly changing properties on the mounted control. Layout and
// visibility read static keys without observing unrelated value changes.
@Observable final class LiveProperties {
  let keys: [String]
  var values: Object
  var local: String?
  var committed: Double?

  init?(kind: String, props: inout Object) {
    switch kind {
    case "text": keys = ["content"]
    case "progress-bar": keys = ["value", "max", "indeterminate", "state", "label", "detail"]
    case "checkbox", "switch": keys = ["checked"]
    case "slider", "stepper", "select", "radio-group", "segmented", "tabs": keys = ["value"]
    default: return nil
    }
    var dynamic: Object = [:]
    for key in keys { dynamic[key] = props.removeValue(forKey: key) }
    values = dynamic
  }
}

struct Node: Identifiable {
  let id, kind: String
  let parent: String?
  let children: [String]
  let styleProps: Object
  let baseRecord: Object
  let live: LiveProperties?
  let classes: Set<String>
  let phoneSpacing: Bool

  var props: Object {
    guard let live else { return styleProps }
    return styleProps.merging(live.values) { _, value in value }
  }
  var record: Object {
    guard let live else { return baseRecord }
    var result = baseRecord
    let raw = result["props"] as? Object ?? [:]
    result["props"] = raw.merging(live.values) { _, value in value }
    return result
  }

  // Static changes still need full reconciliation. Preserve the user's
  // selection across those changes, but never across a change of kind.
  func reconcileValues(from next: Node) -> Bool {
    guard kind == next.kind, let live, let replacement = next.live else { return false }
    if self["value"] != next["value"] { live.committed = nil }
    guard (baseRecord as NSDictionary).isEqual(to: next.baseRecord) else {
      replacement.local = live.local
      replacement.committed = live.committed
      return false
    }
    if !(live.values as NSDictionary).isEqual(to: replacement.values) {
      live.values = replacement.values
    }
    return true
  }
  init(
    _ record: Object, phone: Bool = false, windowWidth: Int = 0, containerWidth: Int = 0,
    sharing properties: LiveProperties? = nil
  ) {
    phoneSpacing = phone
    id = record["id"] as! String
    kind = record["kind"] as! String
    parent = record["parent"] as? String
    children = record["children"] as? [String] ?? []
    var values = record["props"] as? Object ?? [:]
    if let properties {
      live = properties
      baseRecord = record
    } else if let properties = LiveProperties(kind: kind, props: &values) {
      live = properties
      var base = record
      // The bridge supplies precomputed step targets for web clients.
      // Native NumberRange calculates them from the current value.
      if kind == "stepper" { base.removeValue(forKey: "steps") }
      base["props"] = values
      baseRecord = base
    } else {
      live = nil
      baseRecord = record
    }
    if let raw = values["class"] as? String, raw.contains(":") || raw.contains("-safe") {
      values["class"] = Self.resolveClasses(
        raw, phone: phone, windowWidth: windowWidth, containerWidth: containerWidth)
    }
    styleProps = values
    classes = Set((values["class"] as? String ?? "").components(separatedBy: " "))
  }
  func property(_ key: String) -> Any? {
    if let live, live.keys.contains(key) { return live.values[key] }
    return styleProps[key]
  }
  subscript(key: String) -> String { property(key) as? String ?? "" }
  func has(_ key: String) -> Bool {
    guard let value = property(key) else { return false }
    return !["0", "false"].contains(value as? String ?? "")
  }
  var initialText: String { property("value") as? String ?? self["default-value"] }
  var hidden: Bool { has("hidden") || classes.contains("hidden") }
  var title: String {
    [self["label"], self["title"], self["content"], self["name"]].first { !$0.isEmpty } ?? ""
  }
  var spokenTitle: String { self["aria-label"].isEmpty ? title : self["aria-label"] }
  var iconChoice: IconChoice? {
    if kind == "button", self["tone"].isEmpty, !["primary", "danger"].contains(self["variant"]) {
      switch self["sign"] {
      case "close": return .symbol("xmark")
      case "add": return .symbol("plus")
      default: break
      }
    }
    return IconChoice.resolve(kind == "icon" ? self["name"] : self["icon"])
  }
  var symbol: String? {
    if case .symbol(let name) = iconChoice { return name }
    return nil
  }
  func number(_ key: String, _ fallback: Double = 0) -> Double {
    guard let value = Double(self[key]), value.isFinite else { return fallback }
    return value
  }
}

final class Channel {
  var sceneScheme: ColorScheme?
  let session = apple_new()
  private let writer = DispatchQueue(label: "org.byo.writer")
  let input = Pipe(), output = Pipe()
  #if os(macOS)
    let process = Process()
  #endif
  deinit {
    try? input.fileHandleForWriting.close()
    #if os(macOS)
      if process.isRunning { process.terminate() }
    #endif
    apple_free(session)
  }
  func exchange(_ data: Data, feed: Bool) -> Data? {
    guard !data.isEmpty else { return nil }
    return data.withUnsafeBytes { raw in
      guard
        let result = apple_exchange(
          session, feed, raw.bindMemory(to: UInt8.self).baseAddress, raw.count)
      else { return nil }
      return Data(bytes: result, count: strlen(result))
    }
  }
  func write(_ data: Data) {
    let handle = input.fileHandleForWriting
    writer.async { try? handle.write(contentsOf: data) }
  }
}

@MainActor
final class Host: ObservableObject {
  let faces = FontFiles()
  var prose: [String: ProseLayout] = [:]
  @Published var measuring: Set<String> = []
  var measured: [String: CGRect] = [:]
  #if os(iOS)
    weak var owner: Library?
  #else
    weak var desktopWindow: NSWindow?
    weak var inheritedWindow: NSWindow?
  #endif
  // A controller need not echo a control's own edit. Retain the local
  // value across view reconstruction until the controller changes it.
  @Published var colorValues: [String: String] = [:]
  @Published var requestedFont: String?
  @Published var requestedColor: String?
  @Published var reveal: [String: ListJump] = [:]
  @Published var widthSteps: [String: Int] = [:]
  @Published var sourceCollapsed: [String: Bool] = [:]
  var pendingSourceSelection: [String: Int] = [:]
  @Published var selections: [String: String] = [:]
  @Published var preview: URL?
  @Published var documentError: String?
  @Published var moreList: String?
  @Published var compactDetails: Set<String> = []
  @Published var wideSplits: [String: Bool] = [:]
  @Published var collapsed = Set<String>()
  @Published var terminal: [String: TerminalFrame] = [:]
  private var pendingCopy: (id: String, version: Int, node: Node)?
  #if targetEnvironment(simulator)
    var testClipboard: String?
    var testScroll: [String: CGSize] = [:]
  #endif
  func copyText(_ text: String, source: Node? = nil) {
    #if targetEnvironment(simulator)
      if testClipboard != nil {
        testClipboard = text
        return
      }
    #endif
    let secret = source?.has("secret") == true || name == "keyring" || name == "passwords"
    NativeClipboard.write(text, secret: secret)
    guard !secret, source?.has("primary") != true, source?.has("remote") != true,
      source?.has("again") != true
    else { return }
    Provider.running["clipboard"]?.offer(text, app: name, types: source?["types"] ?? "text/plain")
  }
  func pasteText() -> String? {
    #if targetEnvironment(simulator)
      if let testClipboard { return testClipboard }
    #endif
    return NativeClipboard.text
  }
  func refreshClipboard() {
    let type = NativeClipboard.containsPNG ? "image/png" : NativeClipboard.currentType
    channel?.write(Data("\u{1b}_B+clipboard host:clipboard types=\"\(type)\"\n\u{1b}\\".utf8))
  }
  var terminalPending = Set<String>()
  private var publishedWindows: [String: String] = [:]
  var webDocuments: [String: WebDocument] = [:]
  var sites: SiteLibrary?
  var browser: Browsing?
  @Published var name = ""
  @Published var issue = ""
  @Published var focused: String?
  @Published var fieldSelections: [String: FieldSelection] = [:]
  @Published var fullScreen = false
  @Published var active = ""
  @Published var captureMode: String?
  @Published var pixelSampler: PixelSampler?
  var panel: Node?
  var gridEvent: ((Object) -> Void)?
  #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
    weak var testCharacterGrid: Host?
  #endif
  var popup: PopupSession?
  #if os(iOS)
    var popupMarkers: [String: NSHashTable<UIView>] = [:]
  #endif
  var popupRects: [String: CGRect] = [:]
  @Published var showActivities = false
  @Published var notices: [Notice] = []
  @Published var showNotices = false
  @Published var showMenu = false
  @Published var overflow = false
  @Published var tabOverview: String?
  @Published var tabSelection: [String: String] = [:]
  @Published var tabOrder: [String: [String]] = [:]
  let nodes = NodeStore()
  var roots: [String] = []
  var directories: [String: FileSession] = [:]
  @Published var signaturePad: SignaturePad?
  let signaturePlaced = PassthroughSubject<(String, Mark), Never>()
  let markupCommands = PassthroughSubject<(String, Object), Never>()
  @Published var pendingScroll: [String: ScrollTarget] = [:]
  var scrollOffsets: [String: CGPoint] = [:]
  var richDrafts: [String: RichDraft] = [:]
  var textSurfaces: [String: NSHashTable<TextSession>] = [:]
  var editors: [String: TextSession] {
    textSurfaces.compactMapValues { table in
      let entries = table.allObjects.filter { $0.view != nil }
      let mounted = entries.filter { $0.view?.window != nil }
      #if os(macOS)
        let active = mounted.first { $0.view?.window?.firstResponder === $0.view }
      #else
        let active = mounted.first { $0.view?.isFirstResponder == true }
      #endif
      return active ?? mounted.first ?? entries.first
    }
  }
  let hardware = HardwareWatch()
  var audioWatch: Task<Void, Never>?
  #if os(iOS)
    var audioTargets = Set<String>()
  #endif
  var players: [String: Playback] = [:]
  var images = Pictures()
  var channel: Channel?
  var files = Grants()
  var openFile: ((URL, String) -> Bool)?
  var launch: ((String) -> Void)?
  #if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
    @Published var probeFrames = false
    var testFrames: [String: CGRect] = [:]
    var testColors: [String: Color] = [:]
    var testRows = NSHashTable<LiveRow>.weakObjects()
  #endif
  var printJob: PrintJob?
  var pendingDialogs: [String: Int] = [:]
  @Published var phone = false {
    didSet {
      if oldValue != phone {
        nodes.resize(phone: phone)
      }
    }
  }
  #if os(macOS)
    // The controller can echo multiple sizes while the native toolbar
    // settles. Acknowledgments may trail the visible frame by several turns.
    var pendingSizes: [String: [CGSize]] = [:]
    var acknowledgedSizes: [String: CGSize] = [:]
    func reportSize(_ size: CGSize, for id: String) {
      var queue = pendingSizes[id] ?? []
      let sent = CGSize(width: floor(size.width), height: floor(size.height))
      if queue.last != sent { queue.append(sent) }
      pendingSizes[id] = Array(queue.suffix(64))
    }
    func receivedSize(_ node: Node) {
      guard let old = nodes[node.id],
        old["width"] != node["width"] || old["height"] != node["height"]
      else { return }
      let size = CGSize(width: node.number("width"), height: node.number("height"))
      if let queue = pendingSizes[node.id], let index = queue.lastIndex(of: size) {
        acknowledgedSizes[node.id] = size
        pendingSizes[node.id] = Array(queue.suffix(from: index + 1))
      } else {
        acknowledgedSizes[node.id] = nil
        pendingSizes[node.id] = nil
      }
    }
  #endif
  var windows: [Node] {
    roots.compactMap { nodes[$0] }.filter { $0.kind == "app-window" && !$0.hidden }
  }
  var window: Node? {
    windows.first { $0.id == active } ?? windows.first { !$0.has("parent") } ?? windows.first
  }
  var menu: Node? {
    guard let active = window else { return nil }
    let owner = nodes[active["parent"]] ?? active
    return roots.compactMap { nodes[$0] }.filter { candidate in
      guard candidate.kind == "menu", !candidate.hidden, !candidate.has("standard") else {
        return false
      }
      if candidate.has("window") {
        return candidate["window"].split(whereSeparator: { $0.isWhitespace }).contains(
          Substring(owner.id))
      }
      return candidate.has("bar")
        || (candidate.has("app-id") && candidate["app-id"] == owner["app-id"])
    }.max { $0.number("priority") < $1.number("priority") }
  }
  var question: AlertSession?
  var activeAlert: Node? {
    roots.reversed().compactMap { nodes[$0] }.first { $0.kind == "alert" && !$0.hidden }
  }
  var modal: Node? { activeAlert ?? modalContent }
  var modalContent: Node? {
    roots.reversed().compactMap { nodes[$0] }.first {
      !$0.hidden && !$0.floatingFont
        && (["font-dialog", "image-picker"].contains($0.kind)
          || ($0.kind == "color-dialog" && $0.has("modal"))
          || ($0.kind == "app-window" && $0.has("parent")))
    }
  }
  var receive: ((Data) -> Void)?
  var forward: ((Data) -> Void)?
  // The same recovery store as the desktop orchestrator. A recovery frame
  // stays in memory and belongs only to this controller.
  func recoveryFrame() -> Data {
    let request = json(["restore": Array(nodes.keys)])
    return channel?.exchange(Data(request.utf8), feed: false) ?? Data()
  }
  #if os(macOS) && !SNAPSHOT
    var recover: ((Data) -> Bool)?
  #endif
  func start(_ app: String, arguments: [String] = [], recovery: Data = Data()) {
    guard let binary = receive == nil ? apps[app] : Optional("byo-" + app.dropFirst(8)),
      name.isEmpty
    else { return }
    name = app
    if app == "web-app" {
      let installed = SiteLibrary()
      guard let id = arguments.first, installed.sites.contains(where: { $0.id == id }) else {
        sites = installed
        return
      }
    }
    if app == "browser" {
      browser = Browsing(arguments: arguments)
      return
    }
    #if os(iOS)
      phone = UIDevice.current.userInterfaceIdiom == .phone

    #endif
    let transport = Channel()
    channel = transport
    let read = transport.output.fileHandleForReading
    #if os(macOS)
      #if SNAPSHOT
        let embedded = binary.isEmpty || ["calculator", "character-map"].contains(app)
      #else
        let embedded = binary.isEmpty || ["calculator", "character-map", "camera"].contains(app)
      #endif
      if !embedded {
        let child = transport.process
        #if SNAPSHOT
          child.executableURL = URL(fileURLWithPath: "target/debug/" + binary)
          child.environment = [
            "HOME": environment["TEST_HOME"]!, "TMPDIR": environment["TEST_HOME"]!,
            "PATH": "/usr/bin:/bin", "SHELL": "/bin/sh", "BYO_CAMERA_PATTERN": "1",
          ]
          child.currentDirectoryURL = URL(fileURLWithPath: environment["TEST_HOME"]!)
          child.arguments = arguments
        #else
          child.executableURL = Bundle.main.url(forAuxiliaryExecutable: binary)
          child.arguments = arguments
        #endif
        if let assets = resources.resourceURL?.appendingPathComponent("Assets") {
          var vars = child.environment ?? environment
          vars["BYO_ASSETS"] = assets.path
          let shared = assets.deletingLastPathComponent().appendingPathComponent("Share")
          vars["XDG_DATA_DIRS"] =
            shared.path + ":" + (vars["XDG_DATA_DIRS"] ?? "/usr/local/share:/usr/share")
          child.environment = vars
        }
        child.standardInput = transport.input
        child.standardOutput = transport.output
        do { try child.run() } catch {
          issue = error.localizedDescription
          return
        }
      }
    #else
      let embedded = true
    #endif
    if embedded {
      let reader = dup(transport.input.fileHandleForReading.fileDescriptor)
      let writer = dup(transport.output.fileHandleForWriting.fileDescriptor)
      try? transport.input.fileHandleForReading.close()
      try? transport.output.fileHandleForWriting.close()
      guard reader >= 0, writer >= 0 else {
        if reader >= 0 { close(reader) }
        if writer >= 0 { close(writer) }
        issue = "Unable to create controller pipes."
        return
      }
      let state = app == "calculator" ? Locale.current.identifier : ""
      let args = json(arguments)
      let thread = Thread { _ = apple_run(app, state, args, reader, writer) }
      thread.stackSize = 16 * 1024 * 1024
      thread.start()
    }
    #if os(macOS) && !SNAPSHOT
      let child = embedded ? nil : transport.process
    #endif
    // Keep ordering and backpressure even when controllers stream images.
    DispatchQueue.global(qos: .userInitiated).async { [weak self] in
      while true {
        let data = read.availableData
        if data.isEmpty { break }
        DispatchQueue.main.sync {
          if let self, self.channel?.output.fileHandleForReading === read {
            self.apply(data)
          }
        }
      }
      // Drain stdout before inspecting the final draft. An exit notification
      // can arrive while the last update is still buffered in the pipe.
      #if os(macOS) && !SNAPSHOT
        child?.waitUntilExit()
      #endif
      DispatchQueue.main.async { [weak self] in
        guard let self, let transport = self.channel, transport.output.fileHandleForReading === read
        else { return }
        SpokenText.shared.disconnect(self)
        NativeClipboard.clients.remove(transport)
        Activities.shared.disconnect(self)
        self.pixelSampler?.stop()
        self.pixelSampler = nil
        Provider.disconnect(transport)
        self.forward = nil
        #if os(macOS) && !SNAPSHOT
          if let child, child.terminationStatus != 0 && self.receive == nil {
            let frame = self.recoveryFrame()
            self.pendingDialogs.removeAll()
            self.channel = nil
            if !frame.isEmpty && self.recover?(frame) == true { return }
            self.issue = "The controller stopped unexpectedly."
            return
          }
        #endif
        if self.window == nil && self.captureMode == nil && self.issue.isEmpty {
          self.issue = "The controller closed."
        }
      }
    }
    if receive != nil { return }
    if !recovery.isEmpty { transport.write(recovery) }
    if forward == nil { Provider.connect(self) }
    transport.write(
      Data(
        "\u{1b}_B+capture-tool host:capture pixels +clipboard host:clipboard types=\"\(NativeClipboard.currentType)\" +icons icons:all version=1 theme=Apple +appearance host:look color-scheme=auto +key-bindings host:keys style=mac\n\u{1b}\\"
          .utf8))
    NativeClipboard.clients.add(transport)
    NativeAppearance.shared.attach(transport)
    SpokenText.shared.attach(transport)
    if launch == nil { publishApplications() }
    if ["commands", "launcher"].contains(app) {
      transport.write(Data("\u{1b}_B!activate 0 key\n\u{1b}\\".utf8))
    }
    observeDisplays()
  }

  var displayObserver: AnyCancellable?
  var publishedDisplays: [String: String] = [:]
  var shellSize: CGSize?

  func apply(_ data: Data) {
    if let receive {
      receive(data)
      return
    }
    applyLocal(data)
  }

  func applyLocal(_ data: Data) {
    guard let reply = channel?.exchange(data, feed: true),
      let batches = try? JSONSerialization.jsonObject(with: reply) as? [Object]
    else {
      issue = "Unable to read controller data."
      channel = nil
      return
    }
    var dirty = false
    for batch in batches {
      if let requests = batch["pixelRequests"] as? [[String: String]], let channel {
        if pixelSampler == nil { pixelSampler = PixelSampler(channel) }
        for request in requests { pixelSampler?.request(request) }
      }
      if let kinds = batch["hardware"] as? [String] { hardware.subscribe(kinds, host: self) }
      if let watch = batch["audio"] as? Bool { watchAudio(watch) }
      if let frame = batch["settings"] as? String { Provider.settings(self, frame) }
      if let frame = batch["provider"] as? String { forward?(Data(frame.utf8)) }
      if let error = batch["error"] as? String {
        issue = error
        continue
      }
      if let frame = batch["graphics"] as? String {
        dirty = images.receive(frame) || dirty
        continue
      }
      let removed = batch["removed"] as? [String] ?? []
      let updates = (batch["nodes"] as? [Object] ?? []).compactMap { record -> Node? in
        let next = Node(record, phone: phone)
        if next.live != nil, nodes[next.id]?.reconcileValues(from: next) == true { return nil }
        return next
      }
      // Window and provider roots drive native scene lifecycle. Descendant
      // changes notify their SwiftUI readers through the node store.
      dirty =
        dirty || removed.contains { nodes[$0]?.parent == nil }
        || updates.contains { node in
          node.parent == nil || nodes[node.id].map { $0.parent == nil } == true
            || node.kind == "font" || node.kind == "buffer"
        }
      for id in removed {
        if pendingCopy?.id == id { pendingCopy = nil }
        webDocuments.removeValue(forKey: id)?.web.stopLoading()
        players.removeValue(forKey: id)?.close()
        directories.removeValue(forKey: id)?.close()
        faces.remove(id)
        prose[id] = nil
        if measuring.contains(id) {
          measuring.remove(id)
          measured[id] = nil
        }
        images.buffers[id] = nil
        if reveal[id] != nil { reveal[id] = nil }
        if selections[id] != nil { selections[id] = nil }
        if sourceCollapsed[id] != nil { sourceCollapsed[id] = nil }
        if widthSteps[id] != nil { widthSteps[id] = nil }
        if moreList == id { moreList = nil }
        if compactDetails.contains(id) { compactDetails.remove(id) }
        if wideSplits[id] != nil { wideSplits[id] = nil }
        if collapsed.contains(id) { collapsed.remove(id) }
        pendingSourceSelection[id] = nil
        if requestedFont == id { requestedFont = nil }
        if requestedColor == id { requestedColor = nil }
        if let old = nodes[id], old.isColorControl,
          !nodes.values.contains(where: {
            $0.id != id && $0.isColorControl && $0.colorGroup == old.colorGroup
          })
        {
          colorValues[old.colorGroup] = nil
        }
        if popup?.source.id == id { popup = nil }
        popupRects[id] = nil
        #if os(iOS)
          popupMarkers[id] = nil
        #endif
        #if os(macOS)
          pendingSizes[id] = nil
          acknowledgedSizes[id] = nil
        #endif
        textSurfaces[id] = nil
        richDrafts[id] = nil
        if fieldSelections[id] != nil { fieldSelections[id] = nil }
        pendingDialogs[id] = nil
        if nodes[id]?.kind == "tab-view" {
          if tabOverview == id { tabOverview = nil }
          tabSelection[id] = nil
          tabOrder[id] = nil
        }
        scrollOffsets[id] = nil
        if pendingScroll[id] != nil { pendingScroll[id] = nil }
        if nodes[id]?.kind == "tty" {
          _ = terminalRequest(id, "remove")
          terminal[id] = nil
        }
        if signaturePad?.node.id == id { signaturePad = nil }
        nodes[id] = nil
        #if os(iOS)
          if printJob?.node.id == id { printJob?.cancel() }
        #endif
      }
      roots.removeAll { nodes[$0] == nil }
      for node in updates {
        if node.kind == "font" { faces.load(node) }
        // Defaults initialize one control lifetime. An explicit value takes
        // precedence while present, without changing the local selection.
        if nodes[node.id]?.kind != node.kind {
          switch node.kind {
          case "checkbox", "switch": node.live?.local = String(node.has("default-checked"))
          case "select", "radio-group", "segmented", "tabs":
            node.live?.local = node["default-value"]
          default: break
          }
        }
        #if os(macOS)
          if node.kind == "app-window" { receivedSize(node) }
        #endif
        if node.kind == "app-window", nodes[node.id] == nil, !node.has("parent"), !node.hidden {
          active = node.id
        }
        if nodes[node.id]?["selected"] != node["selected"] {
          if selections[node.id] != nil { selections[node.id] = nil }
          if moreList == node.id { moreList = nil }
        }
        if node.kind == "source-item", nodes[node.id]?.has("collapsed") != node.has("collapsed"),
          sourceCollapsed[node.id] != nil
        {
          sourceCollapsed[node.id] = nil
        }
        if node.kind == "scroll-view" {
          // Scroll properties are applied alongside a layout patch. Removing
          // the properties releases the position without resetting the view.
          let before = nodes[node.id]
          var point = pendingScroll[node.id]?.point ?? scrollOffsets[node.id] ?? .zero
          var changed = false
          for axis in ["scroll-x", "scroll-y"] where before?[axis] != node[axis] {
            guard let value = Double(node[axis]), value.isFinite else { continue }
            let bounded = max(0, min(1e9, value))
            if axis == "scroll-x" { point.x = bounded } else { point.y = bounded }
            changed = true
          }
          if changed { pendingScroll[node.id] = ScrollTarget(point) }
        }
        if node.isColorControl, !node["value"].isEmpty,
          nodes[node.id]?["value"] != node["value"] || nodes[node.id]?.colorGroup != node.colorGroup
        {
          colorValues[node.colorGroup] = node["value"]
        }
        nodes[node.id] = node
        if ["file-browser", "file-view"].contains(node.kind) {
          if let existing = directories[node.id] {
            existing.update(node)
          } else {
            directories[node.id] = FileSession(node, host: self)
          }
        } else {
          directories.removeValue(forKey: node.id)?.close()
        }
        if let media = node.playbackNode {
          let playback = players[node.id] ?? Playback()
          players[node.id] = playback
          playback.update(media, host: self)
        } else if let old = players.removeValue(forKey: node.id) {
          old.close()
        }
        if node.kind == "buffer" { pixels(node) }
        if node.parent == nil {
          if !roots.contains(node.id) { roots.append(node.id) }
        } else {
          roots.removeAll { $0 == node.id }
        }
      }
      Activities.shared.apply(self, removed, updates)
      if batch["announcements"] != nil || !notices.isEmpty {
        reconcileNotices(
          batch["announcements"] as? [String] ?? [], removed: removed, updates: updates)
      }
      if let id = batch["focus"] as? String { focused = id }
      if let id = batch["customize"] as? String { customize = id }
      for op in batch["listMessages"] as? [[String: String]] ?? [] {
        guard let id = op["id"], let value = op["value"] else { continue }
        applyListMessage(id, kind: op["kind"], value: value)
      }
      for answer in batch["dragAnswers"] as? [Object] ?? [] {
        if let id = answer["id"] as? String {
          answerDrop(id, accepted: answer["accepted"] as? Bool == true)
        }
      }
      for message in batch["messages"] as? [Object] ?? [] {
        self.message(message)
      }
      #if !SNAPSHOT
        for node in updates {
          if node.kind == "print-dialog" { printDocument(node) }
          if node.kind == "clipboard", !node.has("primary") {
            pendingCopy = nil
            if let text = node.props["text"] as? String {
              copyText(text, source: node)
            } else if let type = node["types"].split(separator: ",").first(where: {
              $0 == "text/plain" || $0.hasPrefix("text/plain;") || $0 == "image/png"
            }) {
              pendingCopy = (node.id, NativeClipboard.version, node)
              send([
                "event": "paste", "request": true, "id": node.id,
                "props": ["type": String(type), "inline": true],
              ])
            }
          }
          if node.kind == "paste-request", let receiver = nodes["body"] {
            let text = pasteText()
            control(receiver, 10, text ?? "")
          }
        }
        if let copied = batch["copied"] as? [String: String], let pendingCopy,
          pendingCopy.id == copied["id"], pendingCopy.version == NativeClipboard.version
        {
          self.pendingCopy = nil
          if let text = copied["text"] {
            copyText(text, source: pendingCopy.node)
          } else if let encoded = copied["png"], let data = Data(base64Encoded: encoded) {
            NativeClipboard.writePNG(data, except: channel)
            let node = pendingCopy.node
            if !node.has("secret") && !node.has("remote") && !node.has("again") {
              Provider.running["clipboard"]?.offer(
                encoded, app: name, types: node["types"], png: true)
            }
          }
        }
        for task in batch["services"] as? [Object] ?? [] { service(task) }
      #endif
      #if !SNAPSHOT
        for node in updates where node.kind == "share" { share(node) }
      #endif
    }
    if dirty {
      synchronizePanel()
      synchronizePopup()
      objectWillChange.send()
    }
  }
  @Published var customize: String?
  func send(_ object: Object) {
    if let gridEvent {
      gridEvent(object)
      return
    }
    guard let data = channel?.exchange(Data(json(object).utf8), feed: false), !data.isEmpty else {
      return
    }
    channel?.write(data)
  }
  func control(_ n: Node, _ code: Int, _ value: String = "") {
    if n.kind == "text-field" && n.has("events") {
      if code == 2 && !n.inputEvents.contains("input") { return }
      if (code == 3 || code == 4) && !n.inputEvents.contains("change") { return }
    }
    guard let h = n.baseRecord["handle"] as? Int else { return }
    if ["slider", "stepper"].contains(n.kind), code == 3, let amount = Double(value),
      amount.isFinite, let current = nodes[n.id], current.kind == n.kind,
      current.live?.committed != amount
    {
      current.live?.committed = amount
    }
    send(["handle": h, "code": code, "value": value])
  }
  func event(_ n: Node, _ kind: String, _ props: Object = [:]) {
    if n.kind == "text-field", ["input", "change", "blur", "focus"].contains(kind),
      !n.inputEvents.contains(kind)
    {
      return
    }
    guard !n.has("disabled"), nodes[n.id] != nil else { return }
    send(["event": kind, "id": n.id, "props": props])
  }
  func children(_ n: Node) -> [Node] {
    children(n, restrictedTo: nil)
  }
  func children(_ n: Node, restrictedTo paths: Set<String>?) -> [Node] {
    n.children.compactMap { id in
      paths?.contains(id) == false ? nil : nodes[id]
    }.map(responsive).filter { child in
      #if os(iOS)
        if child.kind == "text-field", child["purpose"] == "search", child.id == search?.id {
          return false
        }
      #endif
      if n.kind == "toolbar" { return isShown(child) }
      if child.kind == "toolbar" {
        if child.id == titleBar?.id { return false }
        if child.classes.contains("desktop:hidden")
          && child.children.allSatisfy({ nodes[$0]?.has("flexible") == true })
        {
          return false
        }
      }
      return visible(child)
    }
  }
}

let catalog =
  resources.object(forInfoDictionaryKey: "Applications") as? [String: [String: String]] ?? [:]

let applicationsByTitle = apps.keys.sorted {
  let order = applicationTitle($0).localizedStandardCompare(applicationTitle($1))
  return order == .orderedSame ? $0 < $1 : order == .orderedAscending
}

func applicationTitle(_ key: String) -> String {
  if let name = catalog[key]?["Name"], !name.isEmpty { return name }
  return key.replacingOccurrences(of: "-", with: " ").capitalized
}

extension Host {
  func publishApplications(_ running: [String: Host] = [:], active: String = "") {
    func quote(_ value: String) -> String {
      let escaped = value.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(
        of: "\"", with: "\\\"")
      return "\"" + escaped + "\""
    }
    guard let channel else { return }
    var snapshot = ["opener apps:opener": ""]

    // Embedded controllers share one process. Attribute its resource
    // usage once, without assigning the same PID to every logical app.
    if !running.isEmpty {
      snapshot["application apps:byo-native"] =
        " name=\"BYO/OS\" app-id=org.byo.Native hidden running"
      snapshot["process host:app-byo-native"] = " pid=\(ProcessInfo.processInfo.processIdentifier)"
    }
    for key in catalog.keys.sorted() {
      let entry = catalog[key]!
      let id = entry["StartupWMClass"] ?? ""
      let appId = quote(id.isEmpty ? key : id)
      let title = quote(applicationTitle(key))
      let window = "host:window-" + key
      let state = running[key] == nil ? "" : " running windows=\(window)"
      snapshot["application apps:\(key)"] =
        " name=\(title) app-id=\(appId) icon=sf:\(entry["Symbol"] ?? "app") categories=\(quote((entry["Categories"] ?? "").replacingOccurrences(of:";",with:" "))) comment=\(quote(entry["Comment"] ?? ""))\(state)"
      guard let session = running[key] else { continue }
      #if os(macOS)
        if let child = session.channel?.process, child.isRunning {
          snapshot["process host:app-\(key)"] = " pid=\(child.processIdentifier)"
        }
      #endif
      // Only the application name is public. Document titles and URLs
      // stay inside the originating session.
      let focus = key == active ? " active" : ""
      snapshot["window-info host:info-\(key)"] =
        " window=\(window) screen=host:main app-id=\(appId) title=\(title)\(focus)"
    }
    var body = ""
    for key in publishedWindows.keys where snapshot[key] == nil { body += "-\(key)\n" }
    for key in snapshot.keys.sorted() where publishedWindows[key] != snapshot[key] {
      body += "+\(key)\(snapshot[key]!)\n"
    }
    guard !body.isEmpty else { return }
    publishedWindows = snapshot
    channel.write(Data("\u{1b}_B\(body)\u{1b}\\".utf8))
  }
}
