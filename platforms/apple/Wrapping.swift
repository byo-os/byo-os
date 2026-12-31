import SwiftUI

// The text view, its text storage and undo manager stay mounted across
// changes. Only the line fragment width and scroll axes change.
extension DocumentTextView {
  #if os(macOS)
    func setWrapping(_ wraps: Bool) {
      guard let scroll = enclosingScrollView, let container = textContainer,
        container.widthTracksTextView != wraps || isHorizontallyResizable == wraps
      else { return }
      let range = selectedRange()
      scroll.hasHorizontalScroller = !wraps
      scroll.autohidesScrollers = true
      isHorizontallyResizable = !wraps
      let width = max(1, scroll.contentSize.width)
      maxSize = NSSize(
        width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
      container.widthTracksTextView = wraps
      if wraps {
        setFrameSize(NSSize(width: width, height: frame.height))
        container.size.width = max(1, width - 2 * textContainerInset.width)
        scroll.contentView.scroll(to: NSPoint(x: 0, y: scroll.contentView.bounds.minY))
      } else {
        container.size.width = CGFloat.greatestFiniteMagnitude
      }
      sizeToFit()
      if range.location != NSNotFound { scrollRangeToVisible(range) }
    }
  #else
    func setWrapping(_ wraps: Bool) {
      guard wraps == (unwrappedWidth != nil) else { return }
      unwrappedWidth = wraps ? nil : 0
      textContainer.widthTracksTextView = wraps
      showsHorizontalScrollIndicator = !wraps
      if wraps {
        textContainer.size.width = max(
          1, bounds.width - textContainerInset.left - textContainerInset.right)
        contentOffset.x = -adjustedContentInset.left
        contentSize.width = bounds.width
      } else {
        needsWidth = true
        revealAfterLayout = true
      }
      invalidateMatches()
      setNeedsLayout()
    }

    func refreshLineWidth() {
      guard unwrappedWidth != nil else { return }
      needsWidth = true
      setNeedsLayout()
    }

    // Measure only when the backing text changes. UITextView can reset its
    // content width while updating its height or during a scroll.
    func updateHorizontalExtent() {
      guard unwrappedWidth != nil, bounds.width > 0 else { return }
      if needsWidth {
        needsWidth = false
        let extent = textStorage.boundingRect(
          with: CGSize(width: 10_000_000, height: CGFloat.greatestFiniteMagnitude),
          options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
        unwrappedWidth = ceil(
          extent.width + textContainerInset.left + textContainerInset.right + 2
            * textContainer.lineFragmentPadding + 2)
      }
      let width = max(bounds.width, unwrappedWidth ?? 0)
      let available = max(1, width - textContainerInset.left - textContainerInset.right)
      if abs(textContainer.size.width - available) > 0.5 { textContainer.size.width = available }
      if abs(contentSize.width - width) > 0.5 { contentSize.width = width }
      if revealAfterLayout {
        revealAfterLayout = false
        revealCaret()
      }
    }

    func revealCaret() {
      guard unwrappedWidth != nil, let end = selectedTextRange?.end else { return }
      let rect = caretRect(for: end)
      scrollRectToVisible(
        rect.insetBy(
          dx:
            -(textContainer.lineFragmentPadding
            + max(textContainerInset.left, textContainerInset.right)), dy: 0), animated: false)
    }
  #endif
}
