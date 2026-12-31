import SwiftUI

// These previews own their magnification. A page with an explicit detail
// request is instead positioned and zoomed by its enclosing controller.
struct PreviewContent {
  let image: CGImage
  let turn: Double
  let checks: Bool
  let changed: (Bool) -> Void
  var radians: CGFloat { turn * .pi / 180 }
  func fitted(in space: CGSize) -> CGSize {
    let w = CGFloat(image.width)
    let h = CGFloat(image.height)
    let x = abs(cos(radians))
    let y = abs(sin(radians))
    let width = w * x + h * y
    let height = h * x + w * y
    let scale = min(space.width / width, space.height / height)
    return CGSize(width: width * scale, height: height * scale)
  }
}
#if os(iOS)
  struct PreviewZoom: UIViewRepresentable {
    let content: PreviewContent
    func makeUIView(context: Context) -> PreviewScroll { PreviewScroll() }
    func updateUIView(_ view: PreviewScroll, context: Context) { view.configure(content) }
  }
  final class PreviewScroll: UIScrollView, UIScrollViewDelegate {
    private let canvas = UIView()
    private let picture = UIImageView()
    private let checks = UIView()
    private let pattern = UIView()
    private var page: PreviewContent?
    private var viewport = CGSize.zero
    private var adjusting = false
    private var active = false

    init() {
      super.init(frame: .zero)
      delegate = self
      contentInsetAdjustmentBehavior = .never
      minimumZoomScale = 1
      maximumZoomScale = 6
      showsHorizontalScrollIndicator = false
      showsVerticalScrollIndicator = false
      delaysContentTouches = false
      panGestureRecognizer.isEnabled = false
      checks.backgroundColor = .secondarySystemBackground
      pattern.backgroundColor = UIColor(
        patternImage: UIImage(cgImage: PreviewChecks.tile, scale: 1, orientation: .up))
      checks.addSubview(pattern)
      checks.isUserInteractionEnabled = false
      addSubview(checks)
      addSubview(canvas)
      canvas.addSubview(picture)
      let tap = UITapGestureRecognizer(target: self, action: #selector(doubleTap(_:)))
      tap.numberOfTapsRequired = 2
      addGestureRecognizer(tap)
    }
    required init?(coder: NSCoder) { nil }
    func configure(_ next: PreviewContent) {
      let rotation = page?.turn != next.turn
      if page?.image !== next.image { picture.image = UIImage(cgImage: next.image) }
      page = next
      checks.isHidden = !next.checks
      if rotation { viewport = .zero }
      setNeedsLayout()
    }
    override func layoutSubviews() {
      super.layoutSubviews()
      guard !adjusting, let page, !bounds.isEmpty else { return }
      if viewport != bounds.size {
        adjusting = true
        let previous = zoomScale
        let unit = CGPoint(
          x: bounds.midX / max(1, canvas.frame.width), y: bounds.midY / max(1, canvas.frame.height))
        viewport = bounds.size
        zoomScale = 1
        let size = page.fitted(in: viewport)
        canvas.frame = CGRect(origin: .zero, size: size)
        picture.transform = .identity
        picture.frame =
          canvas.bounds.applying(CGAffineTransform(rotationAngle: -page.radians)).standardized
        picture.center = CGPoint(x: size.width / 2, y: size.height / 2)
        picture.transform = CGAffineTransform(rotationAngle: page.radians)
        contentSize = size
        zoomScale = previous
        centerCanvas()
        let deltaX = canvas.frame.width - viewport.width
        let deltaY = canvas.frame.height - viewport.height
        contentOffset = CGPoint(
          x: deltaX > 0
            ? min(deltaX, max(0, unit.x * canvas.frame.width - viewport.width / 2)) : deltaX / 2,
          y: deltaY > 0
            ? min(deltaY, max(0, unit.y * canvas.frame.height - viewport.height / 2)) : deltaY / 2)
        adjusting = false
      }
      centerCanvas()
    }
    private func centerCanvas() {
      let x = max(0, (bounds.width - canvas.frame.width) / 2)
      let y = max(0, (bounds.height - canvas.frame.height) / 2)
      let next = UIEdgeInsets(top: y, left: x, bottom: y, right: x)
      if contentInset != next { contentInset = next }
      // The pattern sits behind the scaled canvas so its squares stay eight points.
      checks.frame = canvas.frame
      pattern.frame = checks.bounds
    }
    func viewForZooming(in scrollView: UIScrollView) -> UIView? { canvas }
    func scrollViewDidZoom(_ scrollView: UIScrollView) {
      guard !adjusting else { return }
      centerCanvas()
      let next = zoomScale > 1.001
      if next != active {
        active = next
        panGestureRecognizer.isEnabled = active
        page?.changed(next)
      }
    }
    @objc private func doubleTap(_ tap: UITapGestureRecognizer) {
      toggle(at: tap.location(in: canvas), animated: !UIAccessibility.isReduceMotionEnabled)
    }
    func toggle(at point: CGPoint, animated: Bool) {
      if zoomScale > 1.001 {
        setZoomScale(1, animated: animated)
      } else {
        let size = CGSize(width: bounds.width / 2.5, height: bounds.height / 2.5)
        zoom(
          to: CGRect(
            x: point.x - size.width / 2, y: point.y - size.height / 2, width: size.width,
            height: size.height), animated: animated)
      }
    }
  }
#else
  struct PreviewZoom: NSViewRepresentable {
    let content: PreviewContent
    func makeNSView(context: Context) -> PreviewScroll { PreviewScroll() }
    func updateNSView(_ view: PreviewScroll, context: Context) { view.configure(content) }
  }
  private final class PreviewClip: NSClipView {
    override func constrainBoundsRect(_ proposed: NSRect) -> NSRect {
      var rect = super.constrainBoundsRect(proposed)
      if let size = documentView?.frame.size {
        if size.width < rect.width { rect.origin.x = (size.width - rect.width) / 2 }
        if size.height < rect.height { rect.origin.y = (size.height - rect.height) / 2 }
      }
      return rect
    }
  }
  private final class PreviewCanvas: NSView {
    var page: PreviewContent?
    private var last: NSPoint?
    override func draw(_ dirtyRect: NSRect) {
      guard let page, let context = NSGraphicsContext.current?.cgContext else { return }
      if page.checks {
        NSColor.controlBackgroundColor.setFill()
        dirtyRect.fill()
        let edge = 16 / (enclosingScrollView?.magnification ?? 1)
        context.draw(
          PreviewChecks.tile, in: CGRect(x: 0, y: 0, width: edge, height: edge), byTiling: true)
      }
      context.saveGState()
      context.translateBy(x: bounds.midX, y: bounds.midY)
      context.rotate(by: -page.radians)
      let rect = CGRect(
        x: -bounds.midX, y: -bounds.midY, width: bounds.width, height: bounds.height)
      context.interpolationQuality = .high
      context.draw(page.image, in: rect.applying(CGAffineTransform(rotationAngle: page.radians)))
      context.restoreGState()
    }
    override func mouseDown(with event: NSEvent) {
      guard let scroll = enclosingScrollView as? PreviewScroll else { return }
      if event.clickCount == 2 {
        scroll.toggle(at: convert(event.locationInWindow, from: nil))
        return
      }
      if scroll.magnification > 1.001 {
        last = event.locationInWindow
      } else {
        super.mouseDown(with: event)
      }
    }
    override func mouseDragged(with event: NSEvent) {
      guard let last, let scroll = enclosingScrollView else {
        super.mouseDragged(with: event)
        return
      }
      let p = event.locationInWindow
      let origin = scroll.contentView.bounds.origin
      scroll.contentView.scroll(
        to: CGPoint(
          x: origin.x + (last.x - p.x) / scroll.magnification,
          y: origin.y + (last.y - p.y) / scroll.magnification))
      self.last = p
    }
    override func mouseUp(with event: NSEvent) { last = nil }
  }
  final class PreviewScroll: NSScrollView {
    private let canvas = PreviewCanvas()
    private var viewport = CGSize.zero
    private var active = false
    init() {
      super.init(frame: .zero)
      contentView = PreviewClip()
      drawsBackground = false
      automaticallyAdjustsContentInsets = false
      documentView = canvas
      allowsMagnification = true
      minMagnification = 1
      maxMagnification = 6
      NotificationCenter.default.addObserver(
        self, selector: #selector(moved), name: NSView.boundsDidChangeNotification,
        object: contentView)
      contentView.postsBoundsChangedNotifications = true
    }
    required init?(coder: NSCoder) { nil }
    func configure(_ next: PreviewContent) {
      if canvas.page?.turn != next.turn { viewport = .zero }
      canvas.page = next
      canvas.needsDisplay = true
      needsLayout = true
    }
    override func layout() {
      super.layout()
      guard let page = canvas.page, !bounds.isEmpty, viewport != bounds.size else { return }
      viewport = bounds.size
      canvas.setFrameSize(page.fitted(in: viewport))
      contentView.scroll(
        to: CGPoint(
          x: (canvas.bounds.width - contentView.bounds.width) / 2,
          y: (canvas.bounds.height - contentView.bounds.height) / 2))
    }
    @objc private func moved() {
      let next = magnification > 1.001
      if next != active {
        active = next
        canvas.page?.changed(next)
      }
      if canvas.page?.checks == true { canvas.needsDisplay = true }
    }
    func toggle(at point: CGPoint) {
      setMagnification(magnification > 1.001 ? 1 : 2.5, centeredAt: point)
      moved()
    }
  }
#endif

struct ZoomActivity: PreferenceKey {
  static let defaultValue = false
  static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}

struct MagnifiablePage: View {
  let page: PageImage
  let url: URL
  let number: Int
  let turn: Double
  let checks: Bool
  @State private var zoomed = false
  @State private var sharp: CGImage?
  var body: some View {
    PreviewZoom(
      content: PreviewContent(image: sharp ?? page.image, turn: turn, checks: checks) { value in
        zoomed = value
      }
    )
    .preference(key: ZoomActivity.self, value: zoomed)
    .task(id: zoomed) {
      guard zoomed, sharp == nil else { return }
      if page.sizes.indices.contains(number - 1), page.type != "application/pdf" {
        let size = page.sizes[number - 1]
        if max(size.width, size.height) <= CGFloat(max(page.image.width, page.image.height)) {
          return
        }
      }
      let result = await Task.detached(priority: .userInitiated) {
        PageImage.read(url, number, 3200)?.image
      }.value
      if !Task.isCancelled { sharp = result }
    }
  }
}
