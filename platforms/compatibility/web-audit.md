# Web property audit

Use the [property matrix](web-properties.md) to look up an object kind or a class.
The first table counts a property once per kind, regardless of how often apps send it.
The next table ranks gaps by the number of app pages that used them. A missing
piece of window metadata can rank higher than a broken button.

## What to fix first

| Area | Evidence from the WASIX suite | Next behavior to check |
| --- | --- | --- |
| Window sizing and safe areas | 49 apps send minimum dimensions. 45 send a bar height. 47 use `rounded-concentric`. | Resize Config Editor across the sidebar breakpoint. Check toolbar clearance, nested corners, bottom insets and the last row at phone widths. Keep the page usable when desktop minimums exceed the viewport. |
| Navigation and toolbar overflow | 33 apps send `navigation-view.collapsible`. 32 send `toolbar-item.always`. Compact tabs and shared toolbar titles have their own regression test. | Shrink a toolbar with a text field, pinned items and groups. Every action should still be reachable and labelled. Check the Back button after changing width. |
| Text editing | 28 apps specify `text-field.spelling`. The browser now receives spelling preferences, line wrapping, rows and text styles. | Exercise long lines, soft wrapping, spellcheck, keyboard submission and read-only fields. Test formatting commands separately from property updates. |
| Lists and files | Five apps request list sections. Five supply `file-dialog.accept` for the action label. The file picker derives extensions from `filters`. | Check section headings and selection across virtual ranges. Validate file restrictions with both picker implementations. |
| Service boundaries | Settings, notifications, screen capabilities and process state have separate providers or require a host. | Use the [workflow inventory](flows.md) and [provider catalog](../web/wasix/catalog.py) to distinguish sandbox support from operations requiring a host. |

### Layout and window regression tests

[The layout suite](../web/layout.test.cjs) sends batches directly to the web
renderer. It checks computed geometry, stacking, transform matrices, paint,
controlled and initial scroll positions, nested corner radii, safe insets and
menu placement when resizing. It changes and removes props and checks that
invalid declarations cannot load arbitrary image URLs. Run with Chromium and
Playwright installed as for the WASIX tests.

```sh
python3 platforms/web/build.py tally
node platforms/web/layout.test.cjs
```

The browser clamps window minimums to the available host pane. An overlay
reserves the requested bar height on desktop. Phones rely on actual safe
insets supplied by the guest. Browser shadows, clip paths and 3D transforms
approximate compositor effects. The layout checks do not verify a native
window manager, PBR materials, arbitrary transforms of clipped ancestors,
or the compositor’s pixel output.

### Classes and controls

[The class suite](../web/classes.test.cjs) checks what classes come to, in which order they count, their variants, that nothing
of an app gets into a stylesheet as it is, and what lists, tables, tabs, sliders, fields and menus tell the app.

### Text and field regression tests

Run `node platforms/web/text.test.cjs` after building both tally and the
WASIX host. The test covers label typography, overlapping Unicode ranges,
carets, marks, event delivery, removing styles, preserving an edit during a
patch, password spelling defaults, Tab, Enter, Shift+Enter, placeholders
and growing multiline fields. Runtime bridge tests check the callback handles
and event subscriptions separately.

Spelling and keyboard hints use the browser's language and input facilities.
A keyboard can ignore a hint. Automatic textarea growth uses CSS
`field-sizing: content`. On engines without that property the textarea keeps
the requested row count. Styled runs implement a subset of the compositor
classes. The browser may shape text differently at run boundaries. Font
objects still depend on access to a file granted to the app.

### Navigation sizing

`platforms/web/navigation.test.cjs` checks the divider with the keyboard and
pointer, including right-side placement, limits, reset, fixed content width,
disabled resizing, remembered app widths, collapse and a phone breakpoint.
Widths use local storage. A drag past the collapse threshold closes the
sidebar on release. The browser has no animated collapse preview.

### Compact tabs and shared headings

`platforms/web/compact.test.cjs` checks which source lists become tabs at the
bottom, their badges and counts, More and the way back from it, layouts that
the app controls with `panes`, nested views that share a toolbar, and that the
toolbar fits its buttons again when the heading changes. Run it after building
tally, like the layout suite.

The `navigation-tabs` setting that overrides `compact` on the desktop isn't
read in the browser.

### Toolbars and popups

`platforms/web/toolbars.test.cjs` exercises priority overflow, pinned items,
grouped actions, keyboard focus, popup positioning and customization. Named
toolbars store visibility and order in browser storage. Test embedded fields
separately because they have no equivalent command in the More menu.
Window placement and menu gestures still need desktop parity checks.

### File dialogs

The [service suite](../web/services.test.cjs) checks parent blocking,
cancellation, modeless behavior, directory grants, preferred filters and
the custom action label separately. See [browser service limits](../web/SERVICES.md).
The desktop manual also documents `modeless` outside its property tables.
This pass adds it to the inventory alongside the original audit entries.

### Notes regression

The missing popup surface and spacing came from class tokens. The browser now
styles `bg-raised`, `shadow-lg` and `gap-buttons`. The list toggles also needed
the `.format` message, selection state, and rich input carrying paragraph and
span data. A scan of `text-field.rich` alone would have missed this.

The [browser test](../web/wasix/test.cjs) types a note, continues a bullet list,
toggles numbering on and off, selects text, checks the popup background and
button gap, applies a link and checks the restored document after reload.
This covers a single editing workflow. Other input methods, nested lists,
rich clipboard exchange and the full text daemon protocol remain outside
that check.

## Reading the evidence

- **Mapped** means there is a specific implementation path. **Partial** includes
  narrower values, browser approximations, shared CSS rules and app-specific support.
- **Gap** means no applicable implementation was identified, including reads
  without an effect. For example, the renderer copies `tab-view.variant` into
  a data attribute without applying the requested tab style. **Review** flags
  reads that have no classification yet. **Service** keeps host objects separate.
- Source inputs include compositor props (excluding skipped fields), inherited
  layer geometry, manual property tables, supplements from prose and daemon code,
  and simple inline Rust property arrays. The CSV includes additional literal
  emitters and readers, even when their object kind is unknown. The browser
  source column gives an entry point for investigation.
- The optional [instrumentation](../web/wasix/audit.cjs) records keys and class
  tokens on the way into the renderer. Reads are observed through JS property
  access. Rust can consume properties earlier. Screenshot uses a browser capture
  page and does not supply a render tree. Only use synthetic test fixtures.
- A class counts as handled if [the translator](../web/classes.ts) makes a rule of it in Chromium.
  `node platforms/web/classes.test.cjs --write` lists those without one in [web-classes.txt](web-classes.txt), and the
  test fails if that list is wrong. Some of them, such as empty skins, do nothing on the desktop, either.
  An inherited default can already provide the intended result. A selector
  can also miss an element because of its parent, theme, state or viewport.
  Desktop class candidates include literal match arms, utility prefixes and skins.
- The protocol is open-ended. Constructed keys, runtime-generated classes,
  helpers, unvisited branches and future third-party kinds can escape discovery.
  Literal scans can include ordinary strings or message keys. The matrix does
  not measure every value, patch, removal, event, request, slot or visual result.
  Treat it as a work list. A launch pass cannot establish property parity.

## Reproduce

From the repository root, use Python 3.11 or newer. The checked-in snapshot
allows review without a browser or Rust build.

```sh
python3 -m unittest discover -s platforms/compatibility
python3 platforms/compatibility/web_properties.py --check
python3 platforms/compatibility/web_properties.py --csv /tmp/web-audit.csv
```

To refresh browser observations, follow the [WASIX build and test instructions](../web/wasix/README.md)
for all apps with Chromium installed. Run the instrumented suite and import
its output only after it passes.

```sh
BYO_WEB_TRACE=/tmp/byo-web-trace.json node platforms/web/wasix/test.cjs --all &&
python3 platforms/compatibility/web_properties.py --trace /tmp/byo-web-trace.json --write
```

Review changes to [the snapshot](web-trace.json) and the matrix together.
Update `TABLES` and `EXTRA` for contract changes, and `HANDLERS` for reviewed
implementations in [the generator](web_properties.py). Add a browser assertion
for the behavior before closing a gap. Run with `--write` to refresh the matrix.
The stale report check compares source discovery and the saved observations.
It cannot detect a removed handler if its manual classification stays unchanged.
