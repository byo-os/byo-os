# Web property audit

Use the [property matrix](web-properties.md) to look up an object kind or a class.
The first table counts a property once per kind, regardless of how often apps send it.
The next table ranks gaps by the number of app pages that used them. A missing
piece of window metadata can rank higher than a broken button.

## What to fix first

| Area | Evidence from the WASIX suite | Next behavior to check |
| --- | --- | --- |
| Window sizing and safe areas | 49 apps send minimum dimensions. 45 send a bar height. 47 use `rounded-concentric`. | Resize Config Editor across the sidebar breakpoint. Check toolbar clearance, nested corners, bottom insets and the last row at phone widths. Keep the page usable when desktop minimums exceed the viewport. |
| Navigation and toolbar overflow | 33 apps send `navigation-view.collapsible`. 32 send `toolbar-item.always`. The browser supports some manual visibility preferences but lacks the desktop priority algorithm. | Shrink a toolbar with a text field, pinned items and groups. Every action should still be reachable and labelled. Check the Back button after changing width. |
| Text editing | 28 apps specify `text-field.spelling`. The adapter leaves browser defaults in effect. Field-level `wrap`, `rows` and `text-class` also need handling. | Exercise long lines, soft wrapping, spellcheck, keyboard submission and read-only fields. Test formatting commands separately from property updates. |
| Lists and files | Five apps request list sections. Five supply `file-dialog.accept`. The file picker derives extensions from `filters`. | Check section headings and selection across virtual ranges. Validate file restrictions with both picker implementations. |
| Service boundaries | Settings, notifications, screen capabilities and process state have separate providers or require a host. | Use the [workflow inventory](flows.md) and [provider catalog](../web/wasix/catalog.py) to distinguish sandbox support from operations requiring a host. |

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
- Class matches include CSS selectors and the numeric grammar in `geometry`.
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
