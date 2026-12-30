# BYO Win32

These x64 Windows examples run independently. Open an executable directly,
or pass `--web` for a borderless primary-screen window. Escape dismisses
an owned dialog or exits fullscreen. The host requests per-monitor v2 DPI awareness.

* `gallery-win32.exe` runs the shared print settings example. Try changing
  the document name, copies and paper, then review or reset. No job is sent.
* `calculator-win32.exe` runs the compact Calculator frontend shared with
  GTK and Qt. Enter an expression or use the keypad. The mode menu opens
  Basic, Scientific and Programmer. Display controls grouping and size.
* `tally-win32.exe` exercises step selection and reset confirmation.

* `trails-win32.exe` runs Trail Guide. Try a deep link with two navigators,
  then narrow the window. Back or Alt+Left returns to the trail list.
* `lines-win32.exe` displays a 100,000-line sample log on demand. Select a
  line or press End to animate the position indicator. Open a UTF-8 text
  file and save a copy to exercise the native file dialogs.

## Test the extracted ZIP on Windows

Run these commands in PowerShell in the extracted directory. The checks
open short-lived windows. They need no Rust toolchain or Wine installation.

```powershell
.\check-win32.exe --test-threads=1 --nocapture
.\trails-win32.exe '--route=/ridge?tips=gear'
.\lines-win32.exe
```

The test reports which renderer handled the Lines window and its DPI.
Direct2D can itself use a software renderer. To compare the GDI fallback
set `$env:BYO_WIN32_RENDERER = 'gdi'` in PowerShell before running the
checks again. Use `Remove-Item Env:BYO_WIN32_RENDERER` to restore automatic
selection.

For manual checks, move the gallery and an open review dialog between two
displays with different scaling. Check text, hit targets and the focused
field. In Trail Guide, narrowing the window should keep the packing list
open when you return from Sunset Ridge. In Lines, compare the saved copy
to the original with `Get-FileHash`. The app opens text up to 8 MiB.
The ZIP includes SHA256SUMS for all files.

## Build and test

On Windows with Rust and the MSVC build tools, from the workspace root:

```sh
cargo build --release --locked -p byo-win32 --examples
cargo test --locked -p byo-win32 --lib -- --test-threads=1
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

## Host coverage

* Taffy lays out a temporary projection of navigation panes. The runtime
  retains the hidden routes. The split threshold is 640 logical pixels of
  window content. The command-line route is resolved before first paint.
* Native owner-drawn list boxes request inclusive `first` and `last`
  ranges. Rows display labels and descendant text on one line, with
  single selection and Enter or double-click to open. Arbitrary interactive
  row subtrees and grids are outside this implementation.
* Open and Save As use the system common dialogs, including filters,
  multi-select for open and overwrite confirmation. `host:files` accepts
  read, write and release for selected paths in the current host. Open
  grants allow reads. Save grants allow one write attempt. UTF-8 and
  base64 transfers are synchronous and limited to 8 MiB of file data.
  Folder selection and watching files are unavailable.
* Views and layers with `background-color="#RRGGBB"` paint rectangles
  behind the native controls. Geometry and opacity transitions share the
  longest declared duration and use ease-out interpolation. The host
  respects the Windows client animation preference. GDI approximates
  opacity against the window background. Native controls themselves do
  not participate in these transitions. Blur, masks and arbitrary
  transformed subtrees remain unsupported.
* Switches use checkboxes, segments use push-style radio buttons, and
  toolbar menus use a single level of native popup items. Unsupported
  nodes participate only in layout.
