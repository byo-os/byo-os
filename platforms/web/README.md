# BYO Web

Tally is a Rust counter running in WebAssembly. The browser renders semantic
HTML and uses CSS flex layout. Build from the workspace root with Python 3
and the repository's Rust toolchain.

```sh
rustup target add wasm32-unknown-unknown
python3 platforms/web/build.py
```

Open `target/tally.html` in a browser that permits local scripts, or serve
that file over HTTP. It contains the WASM, JavaScript and CSS and makes no
network requests. The source HTML is a template.

The default web screen fills the viewport. Append `?screen=desktop` to the
URL to use the compact preview. Press Reset after adding a step to try
the native HTML dialog. Escape asks the app to close it without resetting.

## How the example works

- [Tally](../../examples/tally/mod.rs) owns the count and step. Its start and update
  methods produce ordinary BYO commands.
- [Web](src/lib.rs) applies each batch to a single-app runtime and sends
  changed records and removed IDs as JSON. A record contains the final props
  and ordered children. Each button gets a numeric handle for callbacks, as does each dialog.
- [The DOM host](dom.js) reads the batch synchronously from WASM memory,
  updates elements by ID and links their children. Clicks and keyboard
  activations call the module's press export. Rust checks the handle and
  dispatches a BYO press event. The module entry point runs once per mount.

This first backend supports app-window, view, layer, text and button.
Unknown objects use plain containers. Layers isolate CSS stacking contexts.
The CSS subset covers the runtime's flex, spacing, sizing and hidden classes.
The example supplies its own visual theme. Text input, system services,
3D effects and launching other processes are outside this example.

## Checks

```sh
cargo test -p byo-web -p byo-runtime --all-features
node platforms/web/test.cjs
```

The second command requires the generated HTML, Node.js and Playwright with
Chromium. Set `CHROMIUM` to use an installed browser. The test loads the
HTML offline at phone and desktop widths and also exercises DOM moves,
replacement and literal text handling.
