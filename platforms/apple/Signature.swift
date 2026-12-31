import SwiftUI

#if os(iOS)
  import PencilKit
#endif

// Keep strokes independent of the presentation size and of the device scale.
// These are the portable picker's signature pad dimensions in points.
@MainActor final class SignaturePad: ObservableObject, Identifiable {
  let id = UUID()
  static let size = CGSize(width: 328, height: 140)
  let node: Node
  let point: CGPoint?
  let pageWidth: CGFloat
  #if targetEnvironment(simulator)
    weak var paper: PKCanvasView?
  #elseif os(macOS) && !SNAPSHOT
    weak var paper: NSView?
  #endif
  @Published var strokes: [[CGPoint]] = []
  @Published var error = false
  @Published var revision = 0
  init(node: Node, point: CGPoint?, pageWidth: CGFloat) {
    self.node = node
    self.point = point
    self.pageWidth = pageWidth
  }
  func clear() {
    strokes = []
    revision += 1
  }
  static func normalize(_ p: CGPoint, in bounds: CGRect) -> CGPoint {
    CGPoint(
      x: min(size.width, max(0, (p.x - bounds.minX) * size.width / max(1, bounds.width))),
      y: min(size.height, max(0, (p.y - bounds.minY) * size.height / max(1, bounds.height))))
  }
}

extension Host {
  // New Signature replaces the saved drawing only. A tap with the signature
  // tool places it immediately, asking for a drawing first if necessary.
  func requestSignature(_ node: Node, at point: CGPoint? = nil, pageWidth: CGFloat = 0) {
    guard signaturePad == nil, nodes[node.id]?.kind == "annotation-view", !node.has("read-only")
    else { return }
    let pad = SignaturePad(node: node, point: point, pageWidth: pageWidth)
    if point == nil || !applySignature(pad, save: false) { signaturePad = pad }
  }
  func finishSignature(_ pad: SignaturePad) {
    guard signaturePad === pad, !pad.strokes.isEmpty else { return }
    if applySignature(pad, save: true) { signaturePad = nil } else { pad.error = true }
  }
  private func applySignature(_ pad: SignaturePad, save: Bool) -> Bool {
    guard let live = nodes[pad.node.id], live["path"] == pad.node["path"],
      live["page"] == pad.node["page"],
      !live.has("read-only")
    else { return false }
    var options: Object = [:]
    if let point = pad.point {
      options["at"] = [point.x, point.y]
      options["width"] = pad.pageWidth
    }
    if save { options["strokes"] = pad.strokes.map { $0.map { [$0.x, $0.y] } } }
    let input = Data(json(["signature": options]).utf8)
    guard let result = channel?.exchange(input, feed: false), !result.isEmpty else { return false }
    if pad.point != nil {
      guard let mark = readMarks(String(decoding: result, as: UTF8.self))?.first,
        mark.kind == "signature"
      else { return false }
      signaturePlaced.send((live.id, mark))
    }
    return true
  }
}

#if os(iOS)
  final class SignatureCanvas: PKCanvasView {
    private var paperSize = CGSize.zero
    override func layoutSubviews() {
      super.layoutSubviews()
      let previous = paperSize
      let current = bounds.size
      guard current.width > 1, current.height > 1, previous != current else { return }
      paperSize = current
      guard previous.width > 1, previous.height > 1, !drawing.strokes.isEmpty else { return }
      // PencilKit stores stroke locations in canvas points. Keep the same
      // placement on the pad when the sheet rotates or resizes.
      drawing = drawing.transformed(
        using: CGAffineTransform(
          scaleX: current.width / previous.width, y: current.height / previous.height))
    }
  }
  private struct SignaturePaper: UIViewRepresentable {
    @ObservedObject var pad: SignaturePad
    final class Coordinator: NSObject, PKCanvasViewDelegate {
      let pad: SignaturePad
      var revision: Int
      init(_ pad: SignaturePad) {
        self.pad = pad
        revision = pad.revision
      }
      func canvasViewDrawingDidChange(_ canvasView: PKCanvasView) {
        guard !canvasView.bounds.isEmpty else { return }
        pad.strokes = SignaturePaper.sample(canvasView.drawing, in: canvasView.bounds)
      }
    }
    static func sample(_ drawing: PKDrawing, in bounds: CGRect) -> [[CGPoint]] {
      drawing.strokes.compactMap { stroke in
        let points = stroke.path.interpolatedPoints(by: .distance(1.5)).map {
          SignaturePad.normalize($0.location.applying(stroke.transform), in: bounds)
        }
        return points.isEmpty ? nil : points
      }
    }
    func makeCoordinator() -> Coordinator { Coordinator(pad) }
    func makeUIView(context: Context) -> PKCanvasView {
      let paper = SignatureCanvas()
      paper.isScrollEnabled = false
      paper.drawingPolicy = .anyInput
      paper.tool = PKInkingTool(.pen, color: .black, width: 3)
      #if targetEnvironment(simulator)
        pad.paper = paper
      #endif
      paper.delegate = context.coordinator
      paper.backgroundColor = .white
      paper.overrideUserInterfaceStyle = .light
      paper.accessibilityLabel = "Signature"
      return paper
    }
    func updateUIView(_ paper: PKCanvasView, context: Context) {
      if context.coordinator.revision != pad.revision {
        context.coordinator.revision = pad.revision
        paper.drawing = PKDrawing()
      }
    }
  }
#else
  private struct SignaturePaper: NSViewRepresentable {
    @ObservedObject var pad: SignaturePad
    final class Paper: NSView {
      weak var pad: SignaturePad?
      override var isFlipped: Bool { true }
      override func resetCursorRects() { addCursorRect(bounds, cursor: .crosshair) }
      override func mouseDown(with event: NSEvent) {
        pad?.strokes.append([
          SignaturePad.normalize(convert(event.locationInWindow, from: nil), in: bounds)
        ])
        needsDisplay = true
      }
      override func mouseDragged(with event: NSEvent) {
        guard let pad, let last = pad.strokes.last?.last else { return }
        let point = SignaturePad.normalize(convert(event.locationInWindow, from: nil), in: bounds)
        guard hypot(point.x - last.x, point.y - last.y) >= 1 else { return }
        pad.strokes[pad.strokes.count - 1].append(point)
        needsDisplay = true
      }
      override func draw(_ dirtyRect: NSRect) {
        NSColor.white.setFill()
        bounds.fill()
        guard let c = NSGraphicsContext.current?.cgContext, let pad else { return }
        c.scaleBy(
          x: bounds.width / SignaturePad.size.width, y: bounds.height / SignaturePad.size.height)
        c.setLineWidth(3)
        c.setLineJoin(.round)
        c.setLineCap(.round)
        c.setStrokeColor(NSColor.black.cgColor)
        for stroke in pad.strokes {
          guard let start = stroke.first else { continue }
          c.move(to: start)
          for p in stroke { c.addLine(to: p) }
          c.strokePath()
        }
      }
    }
    func makeNSView(context: Context) -> Paper {
      let view = Paper()
      #if !SNAPSHOT
        pad.paper = view
      #endif
      view.pad = pad
      view.setAccessibilityLabel("Signature")
      return view
    }
    func updateNSView(_ paper: Paper, context: Context) { paper.needsDisplay = true }
  }
#endif

struct SignatureSheet: View {
  @EnvironmentObject var host: Host
  @ObservedObject var pad: SignaturePad
  private var cancel: some View {
    Button("Cancel", role: .cancel) { host.signaturePad = nil }.keyboardShortcut(.cancelAction)
  }
  private var done: some View {
    let role: ButtonRole? = {
      if #available(iOS 26, macOS 26, *) { return .confirm }
      return nil
    }()
    return Button("Done", role: role) { host.finishSignature(pad) }
      .keyboardShortcut(.defaultAction).disabled(pad.strokes.isEmpty)
  }
  private var paper: some View {
    SignaturePaper(pad: pad).aspectRatio(328.0 / 140.0, contentMode: .fit)
      .clipShape(RoundedRectangle(cornerRadius: 12))
      .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.quaternary))
  }
  private var clear: some View {
    Button("Clear", systemImage: "eraser") { pad.clear() }.disabled(pad.strokes.isEmpty)
  }
  var body: some View {
    Group {
      #if os(macOS)
        VStack(spacing: 16) {
          Text("New Signature").font(.headline)
          paper
          HStack {
            clear
            Spacer()
            cancel
            done
          }
        }.padding().frame(width: 520)
      #else
        NavigationStack {
          VStack(spacing: 12) {
            paper
            clear
          }.padding().navigationTitle("New Signature").navigationBarTitleDisplayMode(.inline)
            .toolbar {
              ToolbarItem(placement: .cancellationAction) { cancel }
              ToolbarItem(placement: .confirmationAction) { done }
            }
        }.presentationDetents([.medium, .large])
      #endif
    }.interactiveDismissDisabled(!pad.strokes.isEmpty)
      .alert("Couldn’t save the signature", isPresented: $pad.error) {
        Button("OK", role: .cancel) {}
      }
  }
}
