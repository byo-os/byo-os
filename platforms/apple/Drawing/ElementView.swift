// One view for each element, exactly where the engine has put it

import SwiftUI

struct Place: LayoutValueKey {
  static let defaultValue: CGRect = .zero
}

/// Puts everything where it says that it belongs, and never asks how large it wants to be.
struct Exactly: Layout {
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    proposal.replacingUnspecifiedDimensions(by: .zero)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    for view in subviews {
      let rect: CGRect = view[Place.self]
      let origin = CGPoint(x: bounds.minX + rect.minX, y: bounds.minY + rect.minY)
      view.place(at: origin, anchor: .topLeading, proposal: ProposedViewSize(rect.size))
    }
  }
}

/// All that is in a window
struct RootView: View {
  let item: Item

  var body: some View {
    Exactly { ElementView(item: item) }
      .ignoresSafeArea()
      // The engine has turned everything around already, if that is needed.
      .environment(\.layoutDirection, .leftToRight)
  }
}

/// An element in something of the platform. Where that is in the window doesn't matter here.
struct IslandView: View {
  let item: Item?

  var body: some View {
    ZStack(alignment: .topLeading) {
      if let item = item { ElementView(item: item) }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .ignoresSafeArea()
    .environment(\.layoutDirection, .leftToRight)
  }
}

struct ElementView: View {
  let item: Item

  var body: some View {
    let size: CGSize = item.rect.size
    ZStack(alignment: .topLeading) {
      LookView(item: item)
      ChildrenView(item: item)
      if case .box(let look) = item.look, !look.outlines.isEmpty {
        OutlineView(outlines: look.outlines, radii: item.form.radii)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
      }
    }
    .frame(width: size.width, height: size.height, alignment: .topLeading)
    .modifier(Faded(opacity: item.form.opacity))
    .transformEffect(item.form.matrix(size))
    .modifier(Spoken(item: item))
    .layoutValue(key: Place.self, value: item.rect)
  }
}

/// All of it together, so that what is below something doesn't show through
struct Faded: ViewModifier {
  let opacity: Double

  func body(content: Content) -> some View {
    if opacity < 1 {
      content.compositingGroup().opacity(opacity)
    } else {
      content
    }
  }
}

/// What it is itself. That neither pointers nor screen readers see it is only about this, and not about what is in it.
struct LookView: View {
  let item: Item

  var body: some View {
    let isInert: Bool = item.form.isInert
    switch item.look {
    case .nothing:
      EmptyView()
    case .box(let look):
      if !item.isBackOfSidebar {
        BoxView(look: look, radii: item.form.radii)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
      }
    case .text(let text):
      TextView(text: text, isHidden: isInert).allowsHitTesting(false)
    case .widget(let widget) where widget.isContainer:
      ContainerView(item: item, widget: widget).allowsHitTesting(!isInert)
    case .widget(let widget):
      WidgetView(item: item, widget: widget)
        .allowsHitTesting(!isInert)
        .modifier(Hidden(isHidden: isInert))
    }
  }
}

struct ChildrenView: View {
  let item: Item

  var body: some View {
    if item.form.clipsX || item.form.clipsY {
      children.clipShape(Clip(form: item.form, border: border))
    } else if !item.loose.isEmpty {
      children
    }
  }

  private var children: some View {
    Exactly {
      ForEach(item.loose) { (child: Item) in ElementView(item: child) }
    }
    .modifier(GlassTogether(isOn: item.look.widget?.name == "toolbar"))
  }

  private var border: Four {
    if case .box(let look) = item.look { return look.border }
    return Four()
  }
}
