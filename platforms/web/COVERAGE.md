# Standalone browser coverage

For the worker-based [WASIX host](wasix/README.md), see the
[per-app workflows](../compatibility/flows.md) and [provider limits](wasix/catalog.py).

See the [property audit](../compatibility/web-audit.md) for gaps, class tokens and evidence by kind.

The [inventory](../compatibility/apps.md) lists 47 daemon object kinds used
by one or more of 60 crates. Each has a browser implementation for at least
one operation, including a linked Rust service for Character Map. The table
describes the subset available to an embedded app. A single operation
doesn't establish parity for a kind or an app.

| Objects | Available in a standalone bundle | Limits |
| --- | --- | --- |
| `app-window`, `window-sample`, `document-title` | Window content, dialogs, inert theme samples and file titles with edits | No desktop window manager, file dragging or system title menu |
| `button`, `button-group`, `toolbar`, `toolbar-item`, `toolbar-space` | Press, disabled state, grouped arrow navigation, flexible space, priority overflow and saved toolbar order and visibility | Embedded fields have no More command. Menu gestures and preview styling are partial |
| `text-field` | Plain, multiline, password, initial value, read-only, row sizing, tabs, wrapping and keyboard hints | No rich-text daemon, external editing commands or multi-seat state |
| `icon`, `file-icon` | [Nudge catalogues](README.md#icon-directory), ordered fallbacks, emoji, MIME and filename lookup, inline icon requests | No OS registry, app tiles or content sniffing |
| `scroll-view`, `navigation-view` | Offsets, scroll and resize events, resizable sidebars, saved widths, collapse and toggle, compact tabs, shared toolbar titles, history and gestures | No pull-to-refresh or `navigation-tabs` setting |
| `alert` | Buttons, field, checkbox, Enter and Escape | No trusted input or seat routing |
| `select`, `segmented`, `radio-group`, `stepper`, `checkbox`, `switch`, `slider` | Choices, numeric stepping, checked state and input events | Browser layout, keyboard and focus conventions |
| `form-group`, `form-row` | Headings, labels, notes, footer, stacked and disabled rows | No movable rows |
| `progress-bar`, `share-bar` | Progress, colored parts, legend, selection and deselection | Browser palette and sizes |
| `source-list`, `source-item` | Sidebar selections, headings, collapse, details, badges and actions | No drag targets or full slot layout |
| `list-view`, `grid-view`, `list-item` | Virtual ranges, responsive columns, one or several selected items, sorting by headings, opening, keyboard navigation and reveal | No sections, dragging or swipe actions |
| `tab-view`, `tab` | Active and ordered documents, pinned and edited tabs, keyboard switching, close and new events | No drag reorder, detachment or overview |
| `color-well`, `color-dialog`, `font-dialog` | RGB, optional opacity, browser font families, size, style and preview | No system font enumeration or desktop picker panels |
| `file-dialog`, `file-view`, `file-browser` | Open, save and read-only folder grants, list and grid browsing, filtering and selection | [Grant limits](SERVICES.md), no host paths, watchers or file management |
| `thumbnail`, `file-preview`, `media-view` | Local raster images, literal text, native audio/video, playback props, state and position | Browser codecs, no PDF engine or remote streams |
| `image-picker`, `annotation-view`, `print-dialog` | Crop and resize, pen strokes, undo, redo, flattened image export and image print preview | Single-page pen data, no PDF editing or print confirmation |
| `web-view` | Offline HTML text and structural elements | No scripts, external resources, links, styling or URL navigation |
| `character-view` | Linked Unicode database, categories, search, details, selection and favorites | Opt-in [embedded service](../../services/characters/src/embedded.rs) with one named view per instance |
| `share` | Web Share text or clipboard fallback on opted-in mounts | No desktop providers or file sharing |

## Evidence

- [Browser checks](test.cjs) run the example bundles and exercise additional
  controls with synthetic DOM batches. [Bridge tests](../../libs/runtime/src/bridge.rs)
  separately check numeric callbacks against parsed BYO commands.
- [Icon checks](icons.test.cjs) use the WASM resolver, an intercepted asset host, theme changes and inline PNG export.
- [Gallery checks](gallery.test.cjs) exercise controls under each bundled palette.
- [File checks](services.test.cjs) run Filepad with a real file input and
  download. They use mock file and directory handles, generated PNG and WAV
  fixtures, a real canvas export and a mock print call.
- [Character Map checks](characters.test.cjs) run the desktop controller in
  WASM with an in-process service, browser storage and a mock clipboard.
  [Calculator](test.cjs) also uses a mock clipboard and sharing.

In these embedded bundles, only Calculator and Character Map have checks for their named app
[workflows](../compatibility/flows.md). The other app crates still need
entry points, service integrations and acceptance checks. Unsupported
requests receive errors. A browser cannot run arbitrary host commands,
inspect physical disks or supply authenticated account services on its own.
