import AVFoundation
import Foundation

// Access is requested only when the camera controller opens a selected
// device. Capture and waits run on the controller's worker, never on main.
private final class CameraStream: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  let session = AVCaptureSession()
  let condition = NSCondition()
  var latest: CVPixelBuffer?
  let queue = DispatchQueue(label: "org.byo.camera.frames")
  let lifecycle = DispatchQueue(label: "org.byo.camera.session")
  var closed = false

  func captureOutput(
    _ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    guard let frame = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
    condition.lock()
    latest = frame
    condition.signal()
    condition.unlock()
  }
  func setRunning(_ active: Bool) {
    lifecycle.async {
      if self.closed { return }
      if active { self.session.startRunning() } else { self.session.stopRunning() }
    }
  }
  func close() {
    lifecycle.sync {
      closed = true
      session.stopRunning()
    }
  }
  func read(
    _ bytes: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ width: UnsafeMutablePointer<Int>,
    _ height: UnsafeMutablePointer<Int>
  ) -> Int {
    condition.lock()
    if latest == nil { _ = condition.wait(until: Date(timeIntervalSinceNow: 0.2)) }
    let frame = latest
    latest = nil
    condition.unlock()
    guard let frame else { return 0 }
    let w = CVPixelBufferGetWidth(frame)
    let h = CVPixelBufferGetHeight(frame)
    guard w > 0, h > 0, w <= 4096, h <= 4096, w * h * 3 / 2 <= capacity,
      CVPixelBufferGetPlaneCount(frame) == 2,
      CVPixelBufferLockBaseAddress(frame, .readOnly) == kCVReturnSuccess
    else { return -1 }
    defer { CVPixelBufferUnlockBaseAddress(frame, .readOnly) }
    var destination = bytes
    for plane in 0...1 {
      let stride = CVPixelBufferGetBytesPerRowOfPlane(frame, plane)
      let rows = plane == 0 ? h : h / 2
      guard let base = CVPixelBufferGetBaseAddressOfPlane(frame, plane), stride >= w,
        CVPixelBufferGetHeightOfPlane(frame, plane) >= rows
      else { return -1 }
      for row in 0..<rows {
        memcpy(destination, base.advanced(by: row * stride), w)
        destination = destination.advanced(by: w)
      }
    }
    width.pointee = w
    height.pointee = h
    return w * h * 3 / 2
  }
}

private let cameraLock = NSLock()
private weak var currentStream: CameraStream?
private var activeCamera = false
func cameraVisibility(_ visible: Bool) {
  cameraLock.lock()
  activeCamera = visible
  currentStream?.setRunning(visible)
  cameraLock.unlock()
}

@_cdecl("apple_cameras")
func cameras(_ out: UnsafeMutablePointer<CChar>, _ capacity: Int) -> Int {
  let devices = AVCaptureDevice.DiscoverySession(
    deviceTypes: [.builtInWideAngleCamera, .external], mediaType: .video, position: .unspecified
  ).devices
  let list = devices.map {
    ["id": $0.uniqueID, "name": $0.localizedName, "position": String($0.position.rawValue)]
  }
  let data = Array(json(list).utf8)
  guard data.count <= capacity else { return 0 }
  data.withUnsafeBytes { raw in _ = memcpy(out, raw.baseAddress!, raw.count) }
  return data.count
}

@_cdecl("apple_camera_open")
func openCamera(_ identifier: UnsafePointer<CChar>, _ width: Int, _ height: Int)
  -> UnsafeMutableRawPointer?
{
  guard let device = AVCaptureDevice(uniqueID: String(cString: identifier)) else { return nil }
  if AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined {
    let signal = DispatchSemaphore(value: 0)
    AVCaptureDevice.requestAccess(for: .video) { _ in signal.signal() }
    signal.wait()
  }
  guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
    let input = try? AVCaptureDeviceInput(device: device)
  else { return nil }
  let stream = CameraStream()
  let session = stream.session
  guard session.canAddInput(input) else { return nil }
  session.addInput(input)
  let largest = max(width, height)
  let preset: AVCaptureSession.Preset =
    largest >= 1920 ? .hd1920x1080 : largest >= 1280 ? .hd1280x720 : .vga640x480
  if session.canSetSessionPreset(preset) { session.sessionPreset = preset }
  let output = AVCaptureVideoDataOutput()
  output.alwaysDiscardsLateVideoFrames = true
  guard session.canAddOutput(output) else { return nil }
  session.addOutput(output)
  output.videoSettings = [
    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
  ]
  output.setSampleBufferDelegate(stream, queue: stream.queue)
  #if os(iOS)
    if let connection = output.connection(with: .video),
      connection.isVideoRotationAngleSupported(90)
    {
      connection.videoRotationAngle = 90
    }
  #endif
  cameraLock.lock()
  currentStream = stream
  if activeCamera { stream.setRunning(true) }
  cameraLock.unlock()
  return Unmanaged.passRetained(stream).toOpaque()
}

@_cdecl("apple_camera_read")
func readCamera(
  _ stream: UnsafeMutableRawPointer, _ bytes: UnsafeMutablePointer<UInt8>, _ capacity: Int,
  _ width: UnsafeMutablePointer<Int>, _ height: UnsafeMutablePointer<Int>
) -> Int {
  Unmanaged<CameraStream>.fromOpaque(stream).takeUnretainedValue().read(
    bytes, capacity, width, height)
}

@_cdecl("apple_camera_close")
func closeCamera(_ stream: UnsafeMutableRawPointer) {
  Unmanaged<CameraStream>.fromOpaque(stream).takeRetainedValue().close()
}
