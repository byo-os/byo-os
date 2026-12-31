#if os(iOS)
  import AVFAudio
  import Foundation

  // Each successful acquisition belongs to one CPAL worker. A new recording
  // may start before an earlier worker has finished shutting down.
  private enum Microphone {
    struct Route {
      let category: AVAudioSession.Category
      let mode: AVAudioSession.Mode
      let options: AVAudioSession.CategoryOptions

      init(_ session: AVAudioSession) {
        category = session.category
        mode = session.mode
        options = session.categoryOptions
      }
      func restore(_ session: AVAudioSession) {
        try? session.setCategory(category, mode: mode, options: options)
      }
    }

    static let lock = NSLock()
    static var previous: Route?
    static var count = 0
    #if targetEnvironment(simulator)
      static var denied = true
    #endif

    static func acquire() -> Int32 {
      // A controller always calls from its recording thread. Never wait for
      // a permission sheet on the thread that presents it.
      guard !Thread.isMainThread else { return -1 }
      lock.lock()
      defer { lock.unlock() }
      #if targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["BYO_SIMULATOR_TEST"] == "1" {
          if denied {
            denied = false
            return 0
          }
          return 2
        }
      #endif
      if AVAudioApplication.shared.recordPermission == .undetermined {
        let finished = DispatchSemaphore(value: 0)
        AVAudioApplication.requestRecordPermission { _ in finished.signal() }
        finished.wait()
      }
      guard AVAudioApplication.shared.recordPermission == .granted else { return 0 }
      let session = AVAudioSession.sharedInstance()
      if count == 0 {
        let route = Route(session)
        do {
          try session.setCategory(
            .playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP])
          try session.setActive(true)
          guard session.inputNumberOfChannels > 0 else {
            route.restore(session)
            return -1
          }
          previous = route
        } catch {
          route.restore(session)
          return -1
        }
      }
      count += 1
      return 1
    }

    static func release() {
      lock.lock()
      defer { lock.unlock() }
      guard count > 0 else { return }
      count -= 1
      if count == 0 {
        // Other controllers may still be playing through this shared session.
        previous?.restore(AVAudioSession.sharedInstance())
        previous = nil
      }
    }
  }

  @_cdecl("apple_microphone_begin")
  func appleMicrophoneBegin() -> Int32 { Microphone.acquire() }

  @_cdecl("apple_microphone_end")
  func appleMicrophoneEnd() { Microphone.release() }
#endif
