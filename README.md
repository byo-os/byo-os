# BYO/OS

A terminal-protocol-based desktop environment. All communication happens via ECMA-48 APC escape sequences over stdin/stdout.

## Requirements

- [rustup](https://rustup.rs) — the toolchain version is pinned in `rust-toolchain.toml`
  and installed automatically on first build
- On Linux, development files of a few libraries. On Debian and Ubuntu:
  `pkg-config libx11-dev libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev
  libfontconfig1-dev`
- For X11 apps, `xwayland`
- `assets/fonts/fetch.sh` gets fonts for emoji and for scripts such as Chinese or Arabic
  (70 MB). Without it, they depend on the fonts of the system

## Building

```sh
cargo check --workspace    # type-check all crates
cargo test --workspace     # run all tests
cargo build --workspace    # build all crates
```

## Structure

```
libs/byo              core protocol library (scanner, emitter, types)
libs/runtime          portable single-app runtime and optional flex layout
platforms/apple       Native SwiftUI, AppKit and UIKit host for macOS, iPhone and iPad
platforms/native      C interface for embedding a Rust app
platforms/gtk         optional GTK4 host
platforms/qt          optional Qt Quick host
platforms/web         browser host and standalone WebAssembly examples
system/compositor     Bevy/wgpu GPU renderer
system/orchestrator   process manager + APC router
services/controls     controls daemon (button, slider, checkbox)
services/text         text daemon (text-field)
services/windows      window daemon (app-window)
services/keyboard     on-screen keyboard, for phones
services/wayland      Wayland and X11 apps
system/boot           starts it as the whole screen, for a custom distribution
examples/ime          simple input methods and an on-screen keyboard, in Python
```

## Running

```sh
./update.sh    # get the newest code, fonts and icons
./build.sh     # build everything
./run.sh       # start the desktop
```

`./build.sh --release` makes faster programs, which take longer to build. Always build everything: programs of different
versions don't fit together, and windows look broken then. `./build.sh --helpers` also builds the helper of Remote Apps for other systems.

On Linux, it says which `WAYLAND_DISPLAY` and `DISPLAY` existing apps have to be started with.
See [`services/wayland/WAYLAND.md`](services/wayland/WAYLAND.md).

### One app per screen

After building, run `./run.sh --web byo-calculator` to have the main app fill the
BYO screen. Dialogs stay separate. See [screen modes](services/DEVICES.md) for
the per-display setting.

### Standalone apps

Tally, Calculator, [Trail Guide](platforms/NAVIGATION.md) and the
[control gallery](examples/gallery) run on
[GTK4](platforms/gtk), [Qt Quick](platforms/qt) and in a [browser](platforms/web)
without starting the desktop. Follow the linked toolkit setup first.
Each command below builds an independent download under `target/`.

```sh
python3 platforms/bundle.py gtk
python3 platforms/bundle.py qt
npm ci --prefix platforms/web
python3 platforms/web/build.py trails
python3 platforms/web/build.py gallery
python3 platforms/web/build.py filepad
```

The native Linux archives include the [runtime](libs/runtime), four
executables, toolkit instructions and checksums. They dynamically link to
the system toolkit. The HTML file includes its own WebAssembly and works
offline. To embed an app in another UI toolkit, see the [C interface](platforms/native).
For macOS and iOS, see the [Apple host](platforms/apple) for build instructions and current limitations.

The gallery compares the same print settings on all three hosts and the
BYO desktop. [Filepad](platforms/web/SERVICES.md) exercises browser file
access. See the [app inventory](platforms/compatibility) for the workflows
and platform dependencies being tracked.

### On a Mac

It runs in a window. Install Xcode's command line tools (`xcode-select --install`) and rustup, and use the three scripts above.

Videos and music need mpv: `brew install mpv`. The browser needs the engine of Ladybird, which `services/webview/engine/fetch.sh`
downloads (84 MB, about 250 MB on the disk, for macOS 14.4 or newer on Apple silicon).

`RUST_LOG=byo_compositor=debug` (or `byo_controls`, `byo_orchestrator`) shows every object and event.

These need Linux: Wayland and X11 apps, the lock and login screens, and sound, networks, Bluetooth and the
battery in the panel. macOS takes some keys before we get them, such as ⌘Tab, ⌘Space and ⌃⌘Q.

## License

BYO/OS is licensed under either of the [MIT license](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), as you
prefer. Anything that you contribute is licensed in the same way, unless you say otherwise.

What it is made of has licenses of its own, such as the fonts in [`assets/fonts`](assets/fonts) and what is in
[`third_party`](third_party). The app Licenses shows all of them.
