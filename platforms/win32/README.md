# BYO Win32

These x64 Windows examples run independently. Open an executable directly,
or pass `--web` for a borderless primary-screen window. Escape dismisses
an owned dialog or exits fullscreen. The examples use system DPI at launch.

* `gallery-win32.exe` runs the shared print settings example. Try changing
  the document name, copies and paper, then review or reset. No job is sent.
* `calculator-win32.exe` runs the compact Calculator frontend shared with
  GTK and Qt. Enter an expression or use the keypad. The mode menu opens
  Basic, Scientific and Programmer. Display controls grouping and size.
* `tally-win32.exe` exercises step selection and reset confirmation.

## Build and test

On Windows with Rust and the MSVC build tools, from the workspace root:

```sh
cargo build --release --locked -p byo-win32 --examples
cargo test --locked -p byo-win32 --lib
```

The example binaries are in `target/release/examples`. The UI test needs an
interactive desktop. It exercises native notifications, validation, Unicode
edits, modal ownership, reset and resize.

On Linux install MinGW-w64 including windres, then run:

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --locked -p byo-win32 --examples --target x86_64-pc-windows-gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
cargo test --locked -p byo-win32 --lib --target x86_64-pc-windows-gnu
wine target/x86_64-pc-windows-gnu/release/examples/gallery-win32.exe
```

Wine needs a display. Set `WINDRES` to override the resource compiler.
Run `python3 platforms/win32/bundle.py` for the GNU x64 ZIP.
The host was exercised with Wine 10. Check appearance, DPI and accessibility
on Windows before distributing a production app.

## Embedding

Call `byo_win32::run(initial_commands, update, fullscreen)` on the UI
thread. The examples embed a Common Controls v6 manifest. Include the
dependency from `app.manifest` in your own executable to enable visual styles.

The host uses the portable runtime for commands and events, Taffy for
layout and GDI for text measurements. Each app window owns a flat set
of native controls. Layout views have no HWND. Control identity follows
the BYO ID and part index. App updates run outside the Win32 callback
to avoid reentering Rust while controls are being refreshed.

This first host covers the example controls. Switches use checkboxes,
segments use push-style radio buttons, and toolbar menus use a single
level of native popup items. Navigation, file services, virtual lists,
compositor effects, per-monitor DPI transitions and accelerated layers
remain open. Unsupported nodes participate only in layout.
