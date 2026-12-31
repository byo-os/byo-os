#if (os(macOS) && !SNAPSHOT) || targetEnvironment(simulator)
  import SwiftUI

  @MainActor extension Library {
    func checkNumbers() async -> String? {
      func wait(_ condition: () -> Bool) async -> Bool {
        for _ in 0..<500 {
          if condition() { return true }
          try? await Task.sleep(for: .milliseconds(50))
        }
        return false
      }

      if let issue = Host.checkObservation() { return issue }
      let host = Host()
      host.name = "numeric-controls"
      host.probeFrames = true
      host.channel = Channel()
      func feed(_ value: String) {
        host.apply(Data("\u{1b}_B\(value)\n\u{1b}\\".utf8))
      }
      feed(
        """
        +app-window w title="Export" {
         +view stack class="w-full flex-col p-5 gap-5" {
           +progress-bar current class="w-full" label="Rendering" value=0.5 detail="50%"
           +progress-bar queued class="w-full" label="Uploading" value=3 max=8 detail="3 of 8 GB" state=paused
           +progress-bar failed class="w-full" label="Backup" value=0.72 state=error detail="Offline"
           +progress-bar waiting class="w-full" label="Preparing files"
           +slider volume class="w-full" label="Balance" min=-10 max=10 from=0 value=4 step=2 mark=1
           +view duration class="w-full flex-row items-center justify-between" {
             +text caption content="Duration" class="max-2xl:text-left"
             +stepper length value=120.5 min=0 step=0.5 unit=" s"
           }
           +checkbox group checked=mixed label="Include attachments"
           +form-row notify label="Notify when finished" class="w-full" {
             +switch local default-checked
           }
           +segmented format class="w-full" default-value=original options="small=Smaller file size\\noriginal=Original quality\\nhigh=Maximum compatibility"
           +view actions class="w-full flex-row items-center justify-between" {
             +button close sign=close label=Close aria-label="Close inspector" variant=ghost
             +button add sign=add label=Add variant=ghost
           }
         }
        }
        """)
      guard let root = host.nodes["stack"], let volume = host.nodes["volume"],
        let length = host.nodes["length"],
        host.nodes["current"]?.progressFraction == 0.5,
        host.nodes["queued"]?.progressFraction == 0.375,
        host.nodes["waiting"] != nil, host.nodes["waiting"]?.progressFraction == nil
      else { return "numeric tree " + host.issue }
      guard host.nodes["close"]?.symbol == "xmark",
        host.nodes["close"]?.spokenTitle == "Close inspector",
        host.nodes["add"]?.symbol == "plus"
      else { return "action symbols" }
      let scale = NumberRange(volume)
      let time = NumberRange(length)
      guard scale.ticks.count == 12, scale.origin == 0, scale.drag(1.2) == 1,
        scale.moved(0, by: 1) == 1, scale.moved(1, by: 1) == 4, scale.drag(-5.6) == -6,
        time.initial == 120.5, time.moved(time.initial, by: 1) == 121, time.moved(0, by: -1) == 0
      else { return "range" }
      #if os(macOS)
        let window = NSWindow(
          contentRect: NSRect(x: 0, y: 0, width: 480, height: 600), styleMask: [.titled],
          backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let surface = NSHostingView(
          rootView: Box(node: root).environmentObject(host).padding(20)
            .transaction { transaction in
              transaction.disablesAnimations = true
              transaction.animation = nil
            })
        surface.sizingOptions = []
        window.contentView = surface
        window.setContentSize(NSSize(width: 480, height: 600))
        window.orderFront(nil)
        defer { window.close() }
      #else
        current = host
      #endif
      guard
        await wait({
          (host.testFrames["length"]?.height ?? 0) > 0
            && (host.testFrames["volume"]?.width ?? 0) > 200
            && (host.testFrames["current"]?.width ?? 0) > 200
        }),
        let first = host.testFrames["current"], first.width > 200, first.height > 12,
        let second = host.testFrames["queued"], second.minY >= first.maxY,
        let bar = host.testFrames["volume"], bar.width > 200
      else { return "numeric layout \(host.testFrames)" }
      guard let caption = host.nodes["caption"], let width = host.testFrames["caption"]?.width
      else {
        return "missing caption"
      }
      #if os(macOS)
        func findSwitch(_ view: NSView) -> NSSwitch? {
          if let control = view as? NSSwitch { return control }
          for child in view.subviews {
            if let control = findSwitch(child) { return control }
          }
          return nil
        }
        guard let nativeSwitch = findSwitch(surface), nativeSwitch.state == .on else {
          return "initial AppKit switch"
        }
      #endif
      var broadcasts = 0
      let observation = host.objectWillChange.sink { broadcasts += 1 }
      feed("@text caption content=Time")
      guard broadcasts == 0, caption.title == "Time",
        await wait({ (host.testFrames["caption"]?.width ?? width) < width - 5 })
      else {
        return "local text update " + String(broadcasts) + " "
          + String(describing: host.testFrames["caption"])
      }
      guard let stepWidth = host.testFrames["length"]?.width, let progress = host.nodes["current"],
        let toggle = host.nodes["local"], let choice = host.nodes["format"]
      else { return "control frames" }
      host.control(volume, 3, "6")
      guard volume.live?.committed == 6 else { return "slider commit" }
      feed(
        "@stepper length value=1 @slider volume value=8 @progress-bar current value=0.75 detail=75% @switch local checked=false @segmented format value=high"
      )
      guard volume.live?.committed == nil, NumberRange(volume).initial == 8,
        progress.progressFraction == 0.75, progress["detail"] == "75%",
        !host.checkBinding(toggle).wrappedValue, host.choiceBinding(choice).wrappedValue == "high",
        await wait({ (host.testFrames["length"]?.width ?? stepWidth) < stepWidth - 5 })
      else {
        return "control update " + String(describing: host.testFrames["length"]) + " " + host.issue
      }
      try? await Task.sleep(for: .milliseconds(450))
      do {
        #if os(macOS)
          guard nativeSwitch.state == .off else { return "stale AppKit switch" }
          if let path = environment["BYO_CHECK_CAPTURE"], !path.isEmpty,
            let data = try windowImage(window, background: .windowBackgroundColor).representation(
              using: .png, properties: [:])
          {
            try data.write(to: URL(fileURLWithPath: path))
          }
        #else
          if environment["BYO_CAPTURE_PREVIEW"] == "1" {
            let signal = FileManager.default.temporaryDirectory.appendingPathComponent(
              "byo-check.txt")
            try "preview".write(to: signal, atomically: true, encoding: .utf8)
            guard await wait({ FileManager.default.fileExists(atPath: signal.path + ".captured") })
            else { return "numeric capture" }
          }

        #endif
      } catch { return "numeric capture \(error)" }

      feed(
        "@stepper length value=120.5 @slider volume value=4 @progress-bar current value=0.5 detail=50% @switch local ~checked @segmented format ~value"
      )
      guard host.checkBinding(toggle).wrappedValue,
        host.choiceBinding(choice).wrappedValue == "original",
        await wait({ host.testFrames["length"]?.width == stepWidth }), broadcasts == 0
      else { return "control restoration " + String(broadcasts) }
      #if os(macOS)
        guard await wait({ nativeSwitch.state == .on }) else { return "AppKit switch restoration" }
      #endif
      feed("@text caption class=w-4")
      guard await wait({ host.testFrames["caption"]?.width == 16 }), broadcasts == 0 else {
        return "localized style update " + String(broadcasts) + " "
          + String(describing: host.testFrames["caption"])
      }
      feed("@text caption ~class")
      observation.cancel()
      feed("@text caption content=Duration")
      guard await wait({ host.testFrames["caption"]?.width == width }) else {
        return "caption layout"
      }
      guard let group = host.nodes["group"], group.mixedCheck,
        !host.checkBinding(group).wrappedValue, let local = host.nodes["local"],
        host.checkBinding(local).wrappedValue, let wire = host.channel
      else { return "initial toggles" }
      host.checkBinding(group).wrappedValue = true
      host.checkBinding(local).wrappedValue = false
      let file = wire.input.fileHandleForReading
      var messages = ""
      guard
        await wait({
          var fd = pollfd(fd: file.fileDescriptor, events: Int16(POLLIN), revents: 0)
          if poll(&fd, 1, 0) > 0 { messages += String(decoding: file.availableData, as: UTF8.self) }
          return messages.contains("!change") && messages.contains("group checked=true")
            && messages.contains("local checked=false")
        })
      else { return "toggle events " + messages }
      feed("@switch local class=shrink-0")
      guard let updated = host.nodes["local"], !host.checkBinding(updated).wrappedValue,
        !host.checkBinding(group).wrappedValue
      else { return "toggle ownership" }
      feed("@checkbox group checked=true")
      guard let checked = host.nodes["group"], !checked.mixedCheck,
        host.checkBinding(checked).wrappedValue
      else { return "group acknowledgement" }
      feed("-switch local")
      guard host.nodes["local"] == nil else { return "toggle lifetime" }
      guard let format = host.nodes["format"], host.choiceBinding(format).wrappedValue == "original"
      else { return "initial format" }
      host.choiceBinding(format).wrappedValue = "high"
      feed("@segmented format default-value=small")
      guard let patched = host.nodes["format"], host.choiceBinding(patched).wrappedValue == "high"
      else { return "local format" }
      feed(
        #"+tabs pages options="1=First\n0=Second" value=0 +select quality options="small=Small\nlarge=Large" default-value=large +radio-group mode options="x=X\ny=Y" default-value=y"#
      )
      guard let pages = host.nodes["pages"], let quality = host.nodes["quality"],
        let mode = host.nodes["mode"],
        host.choiceBinding(pages).wrappedValue == "0",
        host.choiceBinding(quality).wrappedValue == "large",
        host.choiceBinding(mode).wrappedValue == "y"
      else { return "choice defaults" }
      host.choiceBinding(pages).wrappedValue = "1"
      host.choiceBinding(quality).wrappedValue = "small"
      host.choiceBinding(mode).wrappedValue = "x"
      guard host.choiceBinding(pages).wrappedValue == "0",
        host.choiceBinding(quality).wrappedValue == "small",
        host.choiceBinding(mode).wrappedValue == "x"
      else { return "choice ownership" }
      feed(#"@segmented format options="small=Small\noriginal=Original" -select quality"#)
      guard let reduced = host.nodes["format"], host.choiceBinding(reduced).wrappedValue == "small",
        host.nodes["quality"] == nil
      else { return "option removal" }
      feed("@progress-bar waiting value=0")
      guard host.nodes["waiting"]?.progressFraction == 0 else { return "known zero" }
      feed("@progress-bar waiting value=12 max=8")
      guard host.nodes["waiting"]?.progressFraction == 1 else { return "clamped progress" }
      feed("@progress-bar waiting ~value")
      guard host.nodes["waiting"]?.progressFraction == nil else { return "unknown progress" }
      return nil
    }
  }
#endif
