# Embedding a BYO app from C

Use [byo.h](byo.h) to link a Rust app into a host that can call C.
The host owns the event loop, widgets and platform navigation. The library
owns the app, command tree, control handles and logical history.
The ABI is experimental. Build the header and library from the same revision.

## Run the example on Linux

```sh
sh platforms/native/check.sh
cargo build --locked --release -p byo-native --example trails_native
```

The check compiles [a C client](check.c) twice, once per linkage mode.
The release command produces `libtrails_native.a` and `libtrails_native.so`
in `target/release/examples`. Both include the Trail Guide and runtime.
The library has no Qt or GTK dependency. See [the app factory](examples/trails_native.rs)
to export your own constructor. Link one app library per binary and call its
factory once per independent session.

## Host lifecycle

1. Call `byo_app_new` on the UI thread. Copy the UTF-8 JSON returned by
   `byo_native_batch` before the next call. It contains the initial tree.
2. For each batch, check for `error`, remove IDs in `removed`, and store
   each record in `nodes` by `id`. Records replace the prior record for
   that ID. Order is unspecified. Once all records are available, use
   `parent` and the ordered `children` to link widgets. Each record has
   `kind`, `props` and an optional numeric `handle`. Treat strings as data.
3. Send user events to `byo_native_control` with the handle and action
   from the header. Send a length in UTF-8 bytes for edits, changes,
   submission and navigation. For press, close and Back pass NULL and 0.
   Ignore an empty reply. Apply a nonempty reply as a delta. Avoid
   callbacks during reconciliation. Do not mix handles between sessions.
4. After validating an incoming URL's origin, pass its app-relative path
   and query to `byo_native_link`. Apply the returned delta with the
   [same navigation rules](../NAVIGATION.md). If launching at a link,
   consume the initial batch and the link delta before presenting widgets.
   For an interactive Back gesture, use `byo_native_drag` after an edge
   start. Send one BYO_BACK on release if the decision is BYO_COMMIT.
5. A null result is fatal. Stop dispatching and release a live session with
   `byo_native_free` exactly once. Treat a batch with an error as an app
   protocol failure. Do not use or free borrowed strings after release.

[Qt Quick](../qt/src/host.cpp) uses the same interface with Rust owning
the session for the lifetime of the GUI loop. A Swift, JNI or Windows
adapter would still need native widgets, event delivery and lifecycle
integration. Those toolchains have not been validated here.

## Additional control payloads

The C actions in `byo.h` and the browser use the same numeric codes.
Keydown and keyup take JSON `[key,code,modifiers]` with Ctrl, Shift, Alt,
Meta in bits 0–3. Configure takes `[width,height,phone]` with integer
logical sizes and a boolean. Range takes `[first,last]` inclusive.
Select and open take a decimal row index. Context takes
`[itemId,clientX,clientY]`. Paste takes plain UTF-8 up to 64 KiB.
Blur and done carry no data. Each adapter chooses which controls it renders.
