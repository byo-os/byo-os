# BYO on Qt Quick

The app, BYO runtime and QML document live in one executable. Qt Quick
Controls, layouts and the scene graph handle rendering and input. No BYO
desktop, daemon or external QML source directory is needed. Qt shared
libraries, a platform plugin and the imported QML modules are still required.

## Linux

Tested with Qt 6.8 on Debian. Install a C++17 compiler, binutils, pkg-config,
qt6-base-dev, qt6-declarative-dev and the runtime packages
qml6-module-qtquick, qml6-module-qtquick-window, qml6-module-qtquick-layouts,
qml6-module-qtquick-controls, qml6-module-qtquick-templates and
qml6-module-qtqml-workerscript. Set QT_MOC if moc lives outside the
Qt6Core pkg-config libexecdir. The current build script targets GNU/Linux.

```sh
cargo run -p byo-qt --features qt --example tally-qt
cargo run -p byo-qt --features qt --example calculator-qt
cargo run -p byo-qt --features qt --example trails-qt -- --web
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software cargo test -p byo-qt --features qt
```

Omit `--web` for normal desktop windows. With it, top-level apps open
fullscreen. Dialogs remain separate transient windows. Set
`BYO_REDUCED_MOTION=1` to disable slide effects. Qt chooses its usual
Quick Controls style and rendering backend.

## Embedding

Call `byo_qt::run` once on the main thread with the initial commands,
an event callback returning the next batch and a fullscreen flag.
See [Trail Guide](examples/trails-qt.rs). The Rust bridge sends deltas
to a fixed QML document and maps control handles back to BYO events.
The callback runs synchronously on the GUI thread and must return promptly.
Application strings never become QML source.

The current subset includes windows, dialogs, toolbars, menus, text,
buttons, text fields, checkboxes, sliders, rows, columns and adaptive
[navigation views](../NAVIGATION.md). It supports the layout classes
used by the shared examples. Unknown containers become grids. Full BYO
styling, arbitrary graphics and system deep links are outside this subset.

The test runs Calculator through the real Qt event loop, exercising
text edits and submission, formatting, modal dismissal, sliders, menus
and keypad replacement. To check native input, select a trail, narrow
the window, then drag from the left edge or press Alt+Left.
