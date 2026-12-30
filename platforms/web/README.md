# BYO Web

Tally is a Rust counter running in WebAssembly. The browser renders semantic
HTML and uses CSS flex layout. Build from the workspace root with Python 3.11 or newer
and the repository's Rust toolchain.

```sh
rustup target add wasm32-unknown-unknown
python3 platforms/web/build.py
python3 platforms/web/build.py calculator
python3 platforms/web/build.py trails
python3 platforms/web/build.py compact
python3 platforms/web/build.py gallery
python3 platforms/web/build.py filepad
```

Open `target/trails.html`, `target/calculator.html` or `target/tally.html` in a browser that permits local scripts, or serve
that file over HTTP. It contains the WASM, JavaScript and CSS and makes no
network requests. The source HTML is a template.

The default web screen fills the viewport. Append `?screen=desktop` to the
URL to use the compact preview. Press Reset after adding a step to try
the native HTML dialog. Escape asks the app to close it without resetting.

See [navigation](../NAVIGATION.md) for the Trail guide and URL history.

## How the example works

- [Tally](../../examples/tally/mod.rs) owns the count and step. Its start and update
  methods produce ordinary BYO commands.
- [Web](src/lib.rs) applies each batch to a single-app runtime and sends
  changed records and removed IDs as JSON. A record contains the final props
  and ordered children. Interactive controls and dialogs receive numeric callback handles.
- [The DOM host](dom.js) reads the batch synchronously from WASM memory,
  updates elements by ID and links their children. Clicks and keyboard
  activations call the control export. Rust checks the handle and
  dispatches the corresponding BYO event. The module entry point runs once per mount.

## Controls and themes

Open `target/gallery.html` and follow the [comparison steps](../../examples/gallery).
Change the palette while editing the form. The picker updates the mounted
controls in place. GTK and Qt use their own toolkit themes. The BYO desktop
runner uses the controls daemon.

Calculator, Filepad and the gallery opt into [shared styles](controls.css)
with `data-theme="standard"` on the mount. Add `data-theme-picker` to
show the picker, or try `?theme=paper&mode=dark` on any themed page.
Standard and Paper support light, dark and system appearance. The other
bundled desktop themes define a single palette. [The compiler](themes.py)
reads [desktop TOML files](../../assets/themes) at build time and maps colors,
measurements and selected skin rules to CSS variables. Font assets, effects
and the full desktop skin language are outside this subset.

[Filepad](SERVICES.md) uses opt-in file grants. Its fallback opens a file
input and saves a download. Apps using host filesystem paths need to use
the portable file API to work in the browser.

## Calculator

`calculator.html` uses the desktop [controller](../../apps/calculator/src/app.rs),
[page definitions](../../apps/calculator/src/draw.rs) and
[save format](../../apps/calculator/src/saved.rs). The embedded adapter
drains the app's normal BYO frames into the runtime. No calculator logic
or keypad definitions live in JavaScript. The shared stylesheet supplies the
browser theme. Narrow windows use the app's phone layout and History
replaces the keypad. Wider windows show both panes. Append
`?screen=desktop` for the app's preferred window dimensions.

Type `6*7=`, open History, and select a row to reuse or copy it.
Right-click a row for its context menu. In Programmer mode, select HEX,
change the word size and toggle individual bits. The toolbar menu exposes
the desktop menu groups, including View → Customize Toolbar.

The host stores settings, memory, history and toolbar preferences in the
origin's local storage under the app ID. Drafts use session storage.
Storage may be unavailable or scoped differently for local files or private
browsing. Clear site data to remove all saved values. Clipboard and share
integration require the mount to opt in with `data-allow-clipboard`.
Clipboard operations can prompt for text when browser APIs are unavailable.
Sharing falls back to copying text if Web Share is unavailable.

`compact.html` retains the earlier [compact frontend](../../apps/calculator/src/portable.rs)
used by the GTK and Qt examples. It exercises text fields, sliders and dialogs.

## Host coverage

The browser supports windows, dialogs, alerts, layers, views, text, buttons,
text fields, switches, checkboxes, sliders, selects, segmented controls,
radio groups, steppers, progress bars, scroll views, toolbars,
nested menus, popups, adaptive navigation and virtual lists. It implements
the positioning, layout and interaction subset used by these examples.
Filepad uses a [BYO alert](../../services/controls/ALERTS.md) to protect unsaved
edits. Alert buttons, Enter and Escape follow the desktop action rules.
The browser supports one field and a checkbox. Desktop seat routing,
trusted input, alert icons and pull-down dismissal are unavailable.
Scroll views support axis selection, initial and explicit offsets, scroll
and size events. Pull to refresh and scroll requests remain open.
See the [compatibility inventory](../compatibility) for app workflows.
Unknown objects use plain containers. Desktop compositor effects and
arbitrary desktop daemon requests remain outside the browser host.

## Checks

```sh
cargo test -p byo-web -p byo-runtime --all-features
node platforms/web/test.cjs
node platforms/web/gallery.test.cjs
node platforms/web/services.test.cjs
```

The browser checks require all six generated HTML files, Node.js and Playwright with
Chromium. Set `CHROMIUM` to use an installed browser. The test loads the
HTML offline at phone and desktop widths and also exercises DOM moves,
replacement and literal text handling.
