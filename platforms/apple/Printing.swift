import PDFKit
import SwiftUI

// A print-dialog owns a snapshot. The controller may remove its temporary
// files as soon as it receives the result. Never stage a backup key on disk.
struct PrintSource: Sendable {
  let data: Data
  let title: String
  let pages: Int
  let current: Int?

  init?(path: String, paths: String, title: String, page: Int?) {
    let bytes: Data
    let name: String
    if !paths.isEmpty {
      let urls = paths.split(separator: "\n").map { URL(fileURLWithPath: String($0)) }
      guard let first = urls.first, let result = Self.images(urls) else { return nil }
      bytes = result
      name = first.lastPathComponent
    } else {
      guard !path.isEmpty, let result = try? Data(contentsOf: URL(fileURLWithPath: path)) else {
        return nil
      }
      bytes = result
      name = (path as NSString).lastPathComponent
    }
    guard let pdf = PDFDocument(data: bytes), !pdf.isLocked, pdf.allowsPrinting, pdf.pageCount > 0
    else { return nil }
    self.title = title.isEmpty ? name : title
    data = bytes
    pages = pdf.pageCount
    current = page.flatMap { (1...pdf.pageCount).contains($0) ? $0 : nil }
  }

  private static func images(_ files: [URL]) -> Data? {
    let output = NSMutableData()
    guard let sink = CGDataConsumer(data: output),
      let context = CGContext(consumer: sink, mediaBox: nil, nil)
    else { return nil }
    for url in files {
      let ok = autoreleasepool { () -> Bool in
        guard let source = PageImage.read(url, 1, 8192), source.type.hasPrefix("image/") else {
          return false
        }
        let image = source.image
        var rect = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        context.beginPage(mediaBox: &rect)
        context.draw(image, in: rect)
        context.endPage()
        return true
      }
      if !ok {
        context.closePDF()
        return nil
      }
    }
    context.closePDF()
    return output as Data
  }

  func document(currentOnly: Bool) -> Data? {
    guard currentOnly else { return data }
    guard let current, let pdf = PDFDocument(data: data), let page = pdf.page(at: current - 1)
    else { return nil }
    let selected = PDFDocument()
    selected.insert(page, at: 0)
    return selected.dataRepresentation()
  }

  #if os(macOS)
    @MainActor func operation(currentOnly: Bool) -> NSPrintOperation? {
      guard let bytes = document(currentOnly: currentOnly), let pdf = PDFDocument(data: bytes),
        let info = NSPrintInfo.shared.copy() as? NSPrintInfo,
        let operation = pdf.printOperation(
          for: info, scalingMode: .pageScaleToFit, autoRotate: true)
      else { return nil }
      operation.jobTitle = title
      operation.showsPrintPanel = true
      return operation
    }
  #endif
}

extension Host {
  func printDocument(_ node: Node) {
    guard printJob == nil else {
      if printJob?.node.id != node.id { event(node, "close") }
      return
    }
    let job = PrintJob(self, node)
    printJob = job
    job.prepare()
  }
}

@MainActor final class PrintJob: NSObject {
  weak var host: Host?
  let node: Node
  private(set) var source: PrintSource?
  #if os(macOS)
    private(set) var choice: NSAlert?
  #else
    private(set) var choice: UIAlertController?
    #if targetEnvironment(simulator)
      private(set) var submitted: (data: Data, title: String)?
    #endif
    private static weak var activePrinter: PrintJob?
  #endif

  init(_ host: Host, _ node: Node) {
    self.host = host
    self.node = node
  }

  func prepare() {
    let path = node["path"]
    let paths = node["paths"]
    let title = node.title
    let page = Int(node["page"])
    Task { [weak self] in
      let source = await Task.detached(priority: .userInitiated) {
        PrintSource(path: path, paths: paths, title: title, page: page)
      }.value
      guard let self, let host, host.printJob === self else { return }
      guard let source, host.nodes[node.id]?.kind == "print-dialog" else {
        finish(false)
        return
      }
      self.source = source
      if let page = source.current, source.pages > 1 {
        ask(source.title, page)
      } else {
        present(currentOnly: false)
      }
    }
  }

  func finish(_ completed: Bool, printer: String? = nil, copies: Int? = nil) {
    guard let host, host.printJob === self else { return }
    host.printJob = nil
    #if os(iOS)
      if Self.activePrinter === self {
        Self.activePrinter = nil
        UIPrintInteractionController.shared.printingItem = nil
      }
    #endif
    var props: Object = [:]
    if let printer { props["printer"] = printer }
    if let copies { props["copies"] = String(copies) }
    guard host.nodes[node.id] != nil else { return }
    host.event(node, completed ? "print" : "close", props)
  }

  private func ask(_ title: String, _ page: Int) {
    #if os(macOS)
      guard let window = host?.desktopWindow else {
        finish(false)
        return
      }
      let alert = NSAlert()
      alert.messageText = title
      alert.addButton(withTitle: "Print All Pages…")
      alert.addButton(withTitle: "Print Page \(page)…")
      alert.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
      choice = alert
      alert.beginSheetModal(for: window) { [weak self] result in
        self?.choice = nil
        switch result {
        case .alertFirstButtonReturn: self?.present(currentOnly: false)
        case .alertSecondButtonReturn: self?.present(currentOnly: true)
        default: self?.finish(false)
        }
      }
    #else
      guard let presenter = host?.presenter() else {
        finish(false)
        return
      }
      let alert = UIAlertController(title: title, message: nil, preferredStyle: .actionSheet)
      for (name, current) in [("Print All Pages…", false), ("Print Page \(page)…", true)] {
        alert.addAction(
          UIAlertAction(title: name, style: .default) { [weak self] _ in
            self?.select(currentOnly: current)
          })
      }
      alert.addAction(
        UIAlertAction(title: "Cancel", style: .cancel) { [weak self] _ in self?.finish(false) })
      if let pop = alert.popoverPresentationController {
        pop.sourceView = presenter.view
        pop.sourceRect = anchor(presenter.view)
      }
      choice = alert
      presenter.present(alert, animated: true)
    #endif
  }

  #if os(iOS)
    private func anchor(_ view: UIView) -> CGRect {
      CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1)
    }
    func cancel() {
      choice?.dismiss(animated: false)
      if Self.activePrinter === self {
        UIPrintInteractionController.shared.dismiss(animated: false)
      }
      finish(false)
    }

    func select(currentOnly: Bool) {
      let alert = choice
      choice = nil
      let show = { [weak self] in self?.present(currentOnly: currentOnly) }
      if let transition = alert?.transitionCoordinator, alert?.isBeingDismissed == true {
        transition.animate(alongsideTransition: nil) { _ in show() }
      } else if let alert, alert.presentingViewController != nil {
        alert.dismiss(animated: true) { show() }
      } else {
        show()
      }
    }
  #endif

  private func present(currentOnly: Bool) {
    guard let host, host.printJob === self, let source, host.nodes[node.id]?.kind == "print-dialog"
    else {
      finish(false)
      return
    }
    #if os(macOS)
      guard let window = host.desktopWindow,
        let operation = source.operation(currentOnly: currentOnly)
      else {
        finish(false)
        return
      }
      operation.runModal(
        for: window, delegate: self, didRun: #selector(printed(_:success:context:)),
        contextInfo: nil)
    #else
      guard Self.activePrinter == nil, let view = host.presenter()?.view,
        let data = source.document(currentOnly: currentOnly),
        UIPrintInteractionController.canPrint(data)
      else {
        finish(false)
        return
      }
      Self.activePrinter = self
      let printer = UIPrintInteractionController.shared
      let info = UIPrintInfo(dictionary: nil)
      info.jobName = source.title
      printer.printInfo = info
      printer.printingItem = data
      let done: UIPrintInteractionController.CompletionHandler = {
        [weak self] controller, completed, error in
        if let error { self?.host?.issue = error.localizedDescription }
        self?.finish(completed, printer: controller.printInfo?.printerID)
      }
      let shown =
        view.traitCollection.userInterfaceIdiom == .pad
        ? printer.present(from: anchor(view), in: view, animated: true, completionHandler: done)
        : printer.present(animated: true, completionHandler: done)
      #if targetEnvironment(simulator)
        if shown { submitted = (data, info.jobName) }
      #endif
      if !shown { finish(false) }
    #endif
  }

  #if os(macOS)
    @objc private func printed(
      _ operation: NSPrintOperation, success: Bool, context: UnsafeMutableRawPointer?
    ) {
      let info = operation.printInfo
      finish(
        success, printer: info.printer.name,
        copies: (info.dictionary()[NSPrintInfo.AttributeKey.copies] as? NSNumber)?.intValue)
    }
  #endif
}
