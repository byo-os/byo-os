# BYO Web

Use the [WASIX host](wasix/README.md) to run application binaries in browser
workers with stdin, stdout, threads and a private filesystem. The examples
below embed a controller in a single HTML file.

## Embedded examples

Tally is a Rust counter running in WebAssembly. The browser renders semantic
HTML and uses CSS flex layout. Build from the workspace root with Python 3.11 or newer
and the repository's Rust toolchain, Node.js and npm.

```sh
rustup target add wasm32-unknown-unknown
npm ci --prefix platforms/web
python3 platforms/web/build.py
python3 platforms/web/build.py calculator
python3 platforms/web/build.py trails
python3 platforms/web/build.py compact
python3 platforms/web/build.py gallery
python3 platforms/web/build.py filepad
python3 platforms/web/build.py characters
```

Open `target/trails.html`, `target/calculator.html` or `target/tally.html` in a browser that permits local scripts, or serve
that file over HTTP. By default it contains the WASM, compiled TypeScript,
core icons and CSS and needs no network connection. Each build runs the
local TypeScript compiler with [strict checking](tsconfig.json) before
bundling. Run `npm run typecheck --prefix platforms/web` to check just the host.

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
- [The DOM host](dom.ts) reads the batch synchronously from WASM memory,
  updates elements by ID and links their children. Clicks and keyboard
  activations call the control export. Rust checks the handle and
  dispatches the corresponding BYO event. The module entry point runs once per mount.

The [host types](types.ts) describe the WASM exports, records and callback
tuples. A press or edit runs synchronously through `control` and `byo.commit`.
The host copies bytes before the next WASM call. Browser services start
during the event, when a user gesture may still be required, and send
their results on a later turn using action 40 and a one-use ticket.
The embedded build runs on the UI thread. Long CPU work needs a Worker
adapter. Rust [does not implement thread spawning on this target](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html).

## Icon directory

The [icon service](icons.ts) resolves names as they appear. It shares
[name lookup and tinting](../../services/icons/src/lib.rs), MIME types
and theme aliases with the desktop. A small [licensed set](icons/LICENSE)
covers the standalone controls and example apps. To serve the full Nudge
sets locally, run these commands from the repository root after setup.

```sh
assets/nudge/fetch.sh
python3 platforms/web/icons.py target/web-icons
python3 platforms/web/build.py characters --icon-base ./web-icons
python3 -m http.server 8000 --directory target --bind 127.0.0.1
```

Open [Character Map](http://127.0.0.1:8000/characters.html). The first step
downloads the pinned upstream archives and can be skipped if Nudge is
already installed in the checkout. The exporter resolves symlinks, shares
identical images by hash and writes per-theme indexes and licenses. Use
`python3 platforms/web/icons.py --refresh-core` when updating bundled icons.

For a hosted deployment, publish the exported directory on a static
host such as GitHub Pages. Pass its URL to `--icon-base` or set
`data-icon-base` on the mount before startup. Cross-origin hosting requires
CORS for the indexes and images. Relative paths resolve against the page.
Use HTTP(S) for the directory. The bundle never downloads the archives.
An app cannot supply a URL through an icon name or file path.

The first lookup outside the core set loads the corresponding index,
then only the requested images. Failed lookups advance to the next name,
including explicit `emoji:` text, then to the object's child content.
Paper uses monochrome symbols in the current text color and flat file
icons. Other bundled palettes use Nudge. See [icon requests](SERVICES.md#icons)
for the standalone protocol boundary.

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

## Character Map

Open `target/characters.html`, search for `U+2192` or `snowman`, and
choose Copy. Add a favorite and reload the page. This bundle links the
[desktop controller](../../apps/character-map/src/lib.rs) and the
[Unicode service](../../services/characters/src/embedded.rs) into WASM.
The service expands its grid into ordinary BYO objects. The browser stores
recent characters and favorites under the app ID when storage is available.

## Host coverage

See [browser coverage](COVERAGE.md) for the supported operations, tests
and remaining gaps for every daemon object used in the app inventory.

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
npm run typecheck --prefix platforms/web
cargo test -p byo-icons -p byo-web -p byo-runtime -p byo-character-map -p byo-characters --all-features
node platforms/web/test.cjs
node platforms/web/gallery.test.cjs
node platforms/web/services.test.cjs
node platforms/web/characters.test.cjs
node platforms/web/icons.test.cjs
```

The browser checks require all seven generated HTML files, Node.js and Playwright with
Chromium. Set `CHROMIUM` to use an installed browser. The test loads the
HTML offline at phone and desktop widths and also exercises DOM moves,
replacement and literal text handling.
