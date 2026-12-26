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
system/compositor     Bevy/wgpu GPU renderer
system/orchestrator   process manager + APC router
services/controls     controls daemon (button, slider, checkbox)
services/text         text daemon (text-field)
services/windows      window daemon (app-window)
services/wayland      Wayland and X11 apps
system/boot           starts it as the whole screen, for a custom distribution
examples/ime          input methods and an on-screen keyboard
```

## Running

```sh
cargo run -p byo-orchestrator    # compositor and daemons, as in system/orchestrator/config
```

On Linux, it says which `WAYLAND_DISPLAY` and `DISPLAY` existing apps have to be started with.
See [`services/wayland/WAYLAND.md`](services/wayland/WAYLAND.md).

### On a Mac

It runs in a window. Install Xcode's command line tools (`xcode-select --install`) and rustup, and then:

```sh
assets/fonts/fetch.sh                                   # optional, fonts for other scripts
assets/nudge/fetch.sh && assets/nudge/fetch.sh --user   # optional, emoji and icons
cargo build --workspace
mkdir -p target/share/applications                      # so that the launcher finds our apps
cp apps/*/*.desktop apps/launcher/entries/*.desktop target/share/applications/
target/debug/byo-licenses-collect                       # who made what, for the app Licenses
PATH="$PWD/target/debug:$PATH" XDG_DATA_DIRS="$PWD/target/share" cargo run -p byo-orchestrator
```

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
