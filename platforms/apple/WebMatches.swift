import WebKit

extension WKWebView {
  // WKFindResult exposes only success. Inspect WebKit's existing selection in
  // the isolated client world, without moving it or exposing page text to BYO.
  // Report a position only when the rendered text agrees with the selected
  // DOM range. Frames, form fields and complex layouts can lack such a range.
  @MainActor func selectedMatch(for query: String) async -> [String: String] {
    let count = #"""
      const root = document.body, selection = getSelection();
      if (!root || selection.rangeCount !== 1 || selection.isCollapsed) return null;
      const range = selection.getRangeAt(0);
      if (!root.contains(range.commonAncestorContainer)) return null;
      const fold = s => s.normalize('NFC').toLowerCase().replace(/\s+/g, ' ');
      const needle = fold(query);
      if (!needle || fold(selection.toString()) !== needle) return null;
      const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      const probe = document.createRange();
      let before = '', after = '', nodes = 0, seen = false, ended = false;
      for (let text = walk.nextNode(); text; text = walk.nextNode()) {
        if (++nodes > 20000 || text.length + before.length + after.length > 2000000) return null;
        if (!text.length) continue;
        probe.selectNodeContents(text);
        if (!probe.getClientRects().length || getComputedStyle(text.parentElement).visibility !== 'visible') continue;
        if (text === range.startContainer) {
          before += text.data.slice(0, range.startOffset);
          seen = true;
        } else if (!seen) before += text.data;
        if (text === range.endContainer) {
          after = text.data.slice(range.endOffset);
          ended = true;
        } else if (ended) after += text.data;
      }
      if (!seen || !ended) return null;
      const matches = s => {
        let n = 0, i = 0;
        while ((i = s.indexOf(needle, i)) !== -1) { n++; i += needle.length; }
        return n;
      };
      const at = matches(fold(before)), total = matches(fold(root.innerText));
      return at + 1 + matches(fold(after)) === total ? [at, total] : null;
      """#
    guard !query.isEmpty,
      let result = try? await callAsyncJavaScript(
        count, arguments: ["query": query], in: nil,
        contentWorld: .defaultClient) as? [Int],
      result.count == 2, result[0] >= 0, result[1] > result[0]
    else { return [:] }
    return ["at": String(result[0]), "total": String(result[1])]
  }
}
