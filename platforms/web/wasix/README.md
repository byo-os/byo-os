# Standalone WASIX applications

Build one ordinary Rust executable per app and serve it with a shared browser
host. The [index](catalog.py) distinguishes local features from operations
that require providers. A successful launch only establishes that a guest
started and displayed controls. See the [workflow checks](../../compatibility/flows.md)
for what has been exercised.

## Build and run

From the workspace root, use Python 3.11 or newer, Node.js, npm, rustup
and the repository's Rust toolchain. Install the Wasmer toolchain once.
The tested combination used cargo-wasix 0.1.28, rustc +wasix 1.97.1-dev,
nightly Cargo and the locked @wasmer/sdk 0.19.1.

```sh
rustup target add wasm32-unknown-unknown
rustup toolchain install nightly
cargo install cargo-wasix --version 0.1.28 --locked
cargo wasix download-toolchain
npm ci --prefix platforms/web
python3 platforms/web/wasix/build.py calculator character-map
python3 platforms/web/wasix/serve.py
```

Open [Applications](http://127.0.0.1:8000/). The default build with no
app names exports Calculator. For every app and the full local icon sets,
run the following before starting the server. Skip the fetch if the
pinned Nudge sets are already present.

```sh
assets/nudge/fetch.sh
python3 platforms/web/wasix/build.py --all --bundle-icons
```

The full build also runs the project's license collector against WASIX
Cargo metadata, packages the Markdown guides and themes and generates
a small dictd computing glossary. The collector needs the workspace
dependencies in the Cargo cache. Run `cargo fetch --locked` if it
reports a missing package.

The site is in `target/web-wasix` or under `CARGO_TARGET_DIR`.
Use `--host-only --all --icon-base ./icons` to refresh the host and pages
using existing guests and an already exported icon directory. Each build
rewrites the index and Launcher catalog for the requested set. Old pages
outside that set may remain on disk. Publish from a clean output directory.
Without an icon option the host includes only the core set.
[`--icon-base`](../README.md#icon-directory) also accepts a hosted URL.

## What is ours, and what is the desktop's

Only the app itself, and for some apps the service with their data, are the programs of the desktop. The orchestrator and the
daemons that draw things (controls, text, windows, icons, popups) don't run here. The [shared runtime](../../../libs/runtime) and
the TypeScript in `platforms/web` do their work, as GTK and Qt do on the other hosts. So a control can differ from the desktop until
both are changed, and there is no expansion, routing between programs, or firewall. [Classes](../classes.ts) are the exception:
their rules, colors and skins are read from the source of the compositor when the host is built, and the build fails if that isn't possible.

The [pipe bridge](../examples/pipe.rs) answers `setting` objects for apps without a settings service. What is chosen counts until the page
is left. It also offers an `opener` for links, which open in a new tab after a click, and the text of the browser's `clipboard`.

## How the app runs

* [build.py](build.py) compiles app binaries for `wasm32-wasmer-wasi`.
  [host.ts](host.ts) starts a Wasmer sandbox on workers with a private
  filesystem and guest networking disabled. Guests can block on stdin,
  use threads and run background work independently of the UI thread.
* The app writes the same APC byte stream as on the desktop. The
  [pipe bridge](../examples/pipe.rs) on `wasm32-unknown-unknown` scans
  partial frames, passes BYO commands through the shared Rust runtime
  and forwards direct Kitty graphics uploads to the browser. DOM events
  and service replies go back through ordered stdin writes. Diagnostics
  go to the browser console. The embedded demos keep their synchronous
  entry points.
* When an app needs a bundled service, the same sandbox runs a second
  WASIX process with its own stdin, stdout and frame scanner. The bridge
  qualifies its published IDs with `provider:` and routes requests to the
  owner. Guest files are visible to the service in the same sandbox.
  The browser broker handles file pickers and other page APIs separately.

| Apps | Private service |
| --- | --- |
| Agenda, Reminders | Calendar |
| Contacts | Contacts |
| Preferences, Config Editor | Settings |
| Font Book | Fonts |
| Clipboard History | Clipboard |
| Dictionary (lexicon) | Dictionary |

The services are private to each page. A setting or calendar change in
one app does not update other apps. Services stop when the page closes.
Clipboard History accepts only text you add explicitly. Font Book previews
individual font files. The dictionary includes a small computing glossary.
* [serve.py](serve.py) binds only to loopback. Production hosting needs HTTPS,
  correct JavaScript and WebAssembly MIME types, worker support and the
  following headers for shared memory. Opening a local HTML file directly
  won't work. Cross-origin icon responses need to permit the requesting origin.

```http
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

The site includes the SDK and its license under `sdk/`. Keep the attribution
on the index and review the distribution terms before publishing.

## Data and devices

* The session ends when you leave the page. File pickers copy selected
  data into the sandbox. Download saved files from **Session Files**.
  There is no write-through to the original. A file or imported folder
  is limited to 64 MiB. Folder import skips hidden entries and allows up
  to 1,024 entries and 32 levels.
* [Selected apps](storage.ts) offer **Save App Data in This Browser**.
  This replaces the app's IndexedDB snapshot for this origin. The next
  launch restores it. The snapshot covers the app's private home, excluding
  its cache, up to 16 MiB and 1,024 entries. Session Files are separate.
  Documents an app copies into its own home, including imported books and
  contacts, become part of its saved data.
  Use **Forget Saved Data** to remove the saved copy.
* Camera and Audio Recorder use browser media controls for still PNGs
  and short, trimmable WAV recordings. Screenshot uses the browser's
  surface picker. These require explicit user interaction and permission.
  Color Meter samples an imported image. Disk Utility inspects raw image
  files read-only. Terminal runs [built-ins](../../../apps/terminal/src/shell.rs)
  against its private filesystem.
* There is no remote transport, privileged system access or authenticated
  backend. Browser support varies by API and codec. The [catalog](catalog.py)
  lists boundaries for individual apps.

## Rich text

Notes, Editor and Mail load a local ProseMirror bundle (about 215 KiB minified
before compression). The build includes dependency licenses in `rich.LICENSE.txt`.
[The adapter](rich.ts) translates between BYO character offsets and browser
positions, keeps list markers out of the saved text, and exchanges format
commands and selection state through the runtime. It handles flat paragraphs
and a subset of inline marks. Links are editable metadata and do not navigate.
Plain fields continue to use browser inputs and textareas.

See the [property audit](../../compatibility/web-audit.md) for gaps and trace instructions.

## Verify

Install Playwright and its Chromium browser for the integration suite.
The runner starts an isolated local server and accepts optional app names.
Set `CHROMIUM` to use a particular executable. The Rust routing tests can
also run on the native toolchain.

```sh
npm run typecheck --prefix platforms/web
cargo test --locked -p byo-web --example pipe
npm install --prefix platforms/web --no-save --package-lock=false playwright
platforms/web/node_modules/.bin/playwright install chromium
node platforms/web/wasix/test.cjs --all
```

The [runner](test.cjs) tests every linked app in the current export in
a fresh browser context. With `--all`, it also fails if any app crate is
missing from the index. Build with `--all` first for that check. Each
report entry names the operation in `check` or says `launch` for startup alone.
The build exits unsuccessfully for a failed app and keeps per-app compiler
logs, `build.json` and the browser's `browser.json` in `target/wasix-logs`.
The tests use generated files, a simulated directory picker, test streams,
a mock clipboard and intercepted navigation. They do not contact live
services, record real devices or grant access to a desktop.
