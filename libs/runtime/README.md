# BYO runtime

This crate hosts the object tree of one app before daemon expansion. A platform
can see a button's label, type and ID, make its own button, and deliver a BYO
press to the app. The host owns the event loop, widget handles and transport.

Run the [headless counter](examples/counter.rs) from the workspace root.

```sh
cargo run -p byo-runtime --features layout --example counter
cargo test -p byo-runtime --all-features
cargo check -p byo-runtime --target wasm32-unknown-unknown
```

The counter measures two widgets, places them, simulates a press and checks
that only the label changed. The WebAssembly check requires the corresponding
rustup target. It checks portability of the core without a browser or DOM.

## Writing a host

1. Keep one `Runtime` per app. Pass typed command batches to `apply` directly.
   For a byte stream, keep a `Frames` decoder per stream and apply each
   successful batch in order. It only reads BYO APC payloads. Graphics and
   terminal bytes are ignored.
2. Reconcile `Changes` against `tree()`. Keep widget handles by ID, replace
   widgets whose kind changed, and use the final child lists to place them.
   A move can leave a child alive when its old parent disappears. Detach
   surviving children before disposing of old handles. Change lists are
   unordered and represent the final state of each batch.
3. Use the platform's layout engine, or enable the optional `layout` feature.
   Call `layout::compute` with the root ID, content size and a leaf measurement
   callback. Apply parent-relative boxes. Recompute on resize and when
   measurements change, even if the app sent no commands.
4. Call `event` from the platform callback. Deliver the command directly
   to the app or serialize with `Emitter::frame` and `Emitter::commands`.
   Queue callbacks until reconciliation finishes to avoid reentrant updates.

## Host bridge

Enable `bridge` to use [Bridge](src/bridge.rs) from a native or browser
adapter. It emits JSON records with ordered children and stable numeric
callback handles. Dispatch `Action` values with `control` and feed the
app response back into `apply`. Check the returned batch for an error
before changing widgets. Use `Runtime::try_apply` when processing
untrusted input without the bridge. See the [navigation contract](../../platforms/NAVIGATION.md)
for public and private stacks and one-shot operations.

## Embedding kit pages

Build `byo-kit` with default features disabled for its lightweight page,
menu, device and output modules. `SharedOut::capture()` supplies the app's
usual output writer and a drain callback. After each synchronous app call,
feed the drained bytes through `Frames` and apply the resulting commands
together. See [Calculator](../../apps/calculator/src/app.rs).

The runtime validates declared keyboard and pointer events, menu and
choice actions, list ranges, selection and context targets before returning
events. A host requests inclusive list ranges and supplies the current
viewport on configure. The bridge carries focus and toolbar customization
requests alongside the node delta. Storage, clipboard and share integration
belong to the individual host.

## Current scope

The runtime uses the named-object semantics of `byo::tree::ObjectTree`.
Anonymous objects are skipped. The host must handle service requests and
other non-tree commands separately. See the [browser](../../platforms/web),
[GTK](../../platforms/gtk) and [Qt Quick](../../platforms/qt) hosts.
There is no window system, service
emulation, native renderer, DOM binding or animation engine here yet.

The optional Taffy adapter supports rows, columns, alignment, flex growth,
hidden views, full sizing, numeric spacing in four-pixel units and bracketed
pixel sizes. Absolute children can use percentage or pixel positions and
dimensions.
Other classes are ignored. A nested layer participates in layout like a view.
Effects and plane composition belong to the renderer.

Each batch compares the tree with a retained snapshot. Layout rebuilds one
window per call. These simple passes favor correctness for small examples.
Large lists will need profiling and incremental invalidation.
