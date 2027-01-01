// A window: all of the screen, or a sheet if it is a dialog about another one

import SwiftUI
import UIKit

@MainActor final class Pane: UIViewController, UIAdaptivePresentationControllerDelegate {
  let id: NodeID
  let stage: Stage
  private let item: Item
  private weak var session: Session?
  private var state: WindowState
  private let content: UIHostingController<RootView>
  private var keyboard: CGFloat = 0
  private var lastSize: CGSize = .zero
  private var lastCover: [Double] = [0, 0, 0, 0]

  init(state: WindowState, item: Item, session: Session) {
    id = state.id
    self.state = state
    self.item = item
    self.session = session
    stage = Stage(id: state.id, item: item, session: session)
    content = UIHostingController(rootView: RootView(item: item))
    super.init(nibName: nil, bundle: nil)
    let isSheet: Bool = state.parent != nil && state.isModal
    let isPad: Bool = UIDevice.current.userInterfaceIdiom == .pad
    modalPresentationStyle = isSheet ? (isPad ? .formSheet : .pageSheet) : .fullScreen
    if isSheet {
      // The app decides whether it goes.
      isModalInPresentation = true
      presentationController?.delegate = self
    }
    apply(state)
    NotificationCenter.default.addObserver(
      self, selector: #selector(keyboardMoves(_:)),
      name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("it isn't in a file") }

  func apply(_ new: WindowState) {
    state = new
    title = new.title
    preferredContentSize = new.wanted
    guard modalPresentationStyle != .fullScreen, let sheet = sheetPresentationController else {
      return
    }
    let height: CGFloat = new.wanted.height
    sheet.detents = [
      UISheetPresentationController.Detent.custom { context in
        min(height, context.maximumDetentValue)
      }
    ]
  }

  var hasContent: Bool { !item.children.isEmpty && viewIfLoaded?.window != nil }

  override func loadView() { view = stage }

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    // The engine knows how large everything is, and what is covered.
    content.sizingOptions = []
    content.safeAreaRegions = []
    addChild(content)
    content.view.backgroundColor = .clear
    content.view.frame = view.bounds
    content.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    view.addSubview(content.view)
    content.didMove(toParent: self)
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    let size: CGSize = view.bounds.size
    guard size != lastSize, size.width > 0, size.height > 0 else { return }
    lastSize = size
    let scale: CGFloat = max(traitCollection.displayScale, 1)
    session?.send(Input.resize(id, size, scale: scale))
    tellCover()
    session?.update()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    tellCover()
  }

  @objc private func keyboardMoves(_ note: Notification) {
    guard let place = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect,
      let window = viewIfLoaded?.window
    else { return }
    let own: CGRect = view.convert(window.screen.coordinateSpace.convert(place, to: window), from: window)
    // One that floats doesn't cover the end.
    let isAtEnd: Bool = own.maxY >= view.bounds.maxY - 1
    keyboard = isAtEnd ? max(0, view.bounds.maxY - own.minY) : 0
    tellCover()
  }

  /// After each frame
  func settle() {
    let containers: [Item] = session.map { Array($0.containers.values) } ?? []
    for item in containers where item.root.id == id {
      item.findBar(in: view.bounds.size)
      (item.keeper as? EdgeBarView)?.update()
    }
    tellCover()
  }

  /// How high the tabs at the bottom are, as pages go on below them
  private var tabs: CGFloat {
    let all: [Item] = session?.containers.values.filter { $0.look.widget?.name == "tab-bar" } ?? []
    let heights: [CGFloat] = all.filter { $0.root.id == id && !$0.isOnAwayPage && $0.place.height > 0 }
      .map { view.bounds.height - $0.place.minY }
    return heights.max() ?? 0
  }

  /// The status bar, the bars at the bottom and the keyboard
  private func tellCover() {
    let safe: UIEdgeInsets = view.safeAreaInsets
    let bottom: CGFloat = max(safe.bottom, keyboard, tabs)
    stage.coveredBottom = bottom
    let area: [Double] = [
      Double(safe.top), Double(safe.right), Double(bottom), Double(safe.left),
    ]
    guard area != lastCover else { return }
    lastCover = area
    session?.send(Input.covered(id, area: area, corners: [0, 0, 0, 0]))
  }

  func presentationControllerDidAttemptToDismiss(_ controller: UIPresentationController) {
    session?.send(Input.close(id))
  }

  func picture() -> Data? {
    let renderer = UIGraphicsImageRenderer(bounds: view.bounds)
    return renderer.pngData { (_: UIGraphicsImageRendererContext) in
      _ = view.drawHierarchy(in: view.bounds, afterScreenUpdates: true)
    }
  }
}
