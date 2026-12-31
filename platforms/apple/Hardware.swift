import Combine
import Network
import SwiftUI

#if os(macOS)
  import IOKit.ps
#endif

// Share the system observers across all interested controllers. The last
// cancellation stops monitoring even when a controller exits without unobserving.
@MainActor private enum Hardware {
  static let links = Deferred {
    let monitor = NWPathMonitor()
    let updates = CurrentValueSubject<[Object], Never>([])
    monitor.pathUpdateHandler = { path in
      let links: [Object] = path.availableInterfaces.compactMap { interface in
        guard path.status == .satisfied, path.usesInterfaceType(interface.type) else { return nil }
        let kind: String
        switch interface.type {
        case .wifi: kind = "wifi"
        case .wiredEthernet: kind = "wired"
        default: return nil
        }
        return [
          "name": interface.name, "kind": kind, "index": interface.index,
          "metered": path.isExpensive,
        ]
      }
      updates.send(links)
    }
    monitor.start(queue: .main)
    return updates.handleEvents(receiveCancel: { monitor.cancel() })
  }.multicast { CurrentValueSubject<[Object], Never>([]) }.autoconnect()

  #if os(iOS)
    static let power = Deferred {
      let device = UIDevice.current
      let wasEnabled = device.isBatteryMonitoringEnabled
      device.isBatteryMonitoringEnabled = true
      let center = NotificationCenter.default
      return center.publisher(for: UIDevice.batteryLevelDidChangeNotification)
        .merge(with: center.publisher(for: UIDevice.batteryStateDidChangeNotification))
        .map { _ in () }.prepend(())
        .handleEvents(receiveCancel: { device.isBatteryMonitoringEnabled = wasEnabled })
    }.share()
    static func battery() -> Object? {
      let device = UIDevice.current
      let charge = device.batteryLevel
      guard charge >= 0 else { return nil }
      let state: String
      switch device.batteryState {
      case .charging: state = "charging"
      case .unplugged: state = "discharging"
      case .full: state = "full"
      default: return nil
      }
      return ["level": Int((charge * 100).rounded()), "state": state]
    }
  #else
    static let power = Timer.publish(every: 30, tolerance: 3, on: .main, in: .common).autoconnect()
      .map { _ in () }
    static func battery() -> Object? {
      guard let snapshot = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
        let sources = IOPSCopyPowerSourcesList(snapshot)?.takeRetainedValue() as? [CFTypeRef]
      else { return nil }
      for source in sources {
        guard
          let item = IOPSGetPowerSourceDescription(snapshot, source)?.takeUnretainedValue()
            as? Object,
          item[kIOPSTypeKey] as? String == kIOPSInternalBatteryType,
          item[kIOPSIsPresentKey] as? Bool != false,
          let current = item[kIOPSCurrentCapacityKey] as? Int,
          let max = item[kIOPSMaxCapacityKey] as? Int, max > 0
        else { continue }
        let charging = item[kIOPSIsChargingKey] as? Bool == true
        let plugged = item[kIOPSPowerSourceStateKey] as? String == kIOPSACPowerValue
        let full = item[kIOPSIsChargedKey] as? Bool == true || current >= max
        let state = charging ? "charging" : !plugged ? "discharging" : full ? "full" : "holding"
        var result: Object = [
          "level": Int((100 * Double(current) / Double(max)).rounded()), "state": state,
        ]
        if charging || !plugged,
          let minutes = item[charging ? kIOPSTimeToFullChargeKey : kIOPSTimeToEmptyKey] as? Int,
          minutes > 0
        {
          result["left"] = minutes * 60
        }
        return result
      }
      return nil
    }
  #endif
}

@MainActor final class HardwareWatch {
  var tokens = Set<AnyCancellable>()
  var snapshot: Object = [:]
  func subscribe(_ kinds: [String], host: Host) {
    tokens.removeAll()
    snapshot.removeAll()
    if kinds.contains("battery") {
      Hardware.power.sink { [weak self, weak host] _ in
        guard let self else { return }
        snapshot["battery"] = Hardware.battery()
        host?.send(["hardwareSnapshot": snapshot])
      }.store(in: &tokens)
      snapshot["battery"] = Hardware.battery()
    }
    if kinds.contains("network") {
      Hardware.links.sink { [weak self, weak host] links in
        guard let self else { return }
        snapshot["links"] = links
        host?.send(["hardwareSnapshot": snapshot])
      }.store(in: &tokens)
    }
    host.send(["hardwareSnapshot": snapshot])
  }
}
