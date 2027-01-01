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
- `assets/fonts/fetch-tuned.sh` gets [letters in whole pixels](https://github.com/byo-os/tuned-fonts) for small text on screens with
  few colors (22 MB), which the tests of the compositor need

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
services/keyboard     on-screen keyboard, for phones
services/controllers  gamepads and joysticks, real ones and on the screen
services/wayland      Wayland and X11 apps
system/boot           starts it as the whole screen, for a custom distribution
distro                discs and packages for Ubuntu and others, with our desktop
platforms             our apps on their own, on Linux, macOS, Windows, iOS, Android and the web
examples/ime          simple input methods and an on-screen keyboard, in Python
```

## Running

```sh
./update.sh    # get the newest code, fonts and icons
./build.sh     # build everything
./run.sh       # start the desktop
```

Without a GPU, everything is drawn by the processor, which happens by itself on Linux. `./run.sh --software=plain` is faster, and `--eink`
is for e-ink, see [SOFTWARE.md](system/compositor/SOFTWARE.md).

`./try-devices.sh` opens two desktops with homes of their own and a server on this computer, to try accounts, devices and families.

`./build.sh --release` makes faster programs, which take longer to build. Always build everything: programs of different
versions don't fit together, and windows look broken then. `./build.sh --helpers` also builds the helper of Remote Apps for other systems.

On Linux, it says which `WAYLAND_DISPLAY` and `DISPLAY` existing apps have to be started with.
See [`services/wayland/WAYLAND.md`](services/wayland/WAYLAND.md).

### As a system of its own

`distro/build.sh` makes a disc to try and install, also on a Mac. It needs Docker or Podman. See [`distro/README.md`](distro/README.md).

### On a Mac

It runs in a window. Install Xcode's command line tools (`xcode-select --install`) and rustup, and use the three scripts above.

Videos and music need mpv: `brew install mpv`. The browser needs the engine of Ladybird, which `services/webview/engine/fetch.sh`
downloads (84 MB, about 250 MB on the disk, for macOS 14.4 or newer on Apple silicon).

`RUST_LOG=byo_compositor=debug` (or `byo_controls`, `byo_orchestrator`) shows every object and event.
`RUST_LOG=byo_messages=trace` shows all that programs say to each other, also what is typed.

These need Linux: Wayland and X11 apps, the lock and login screens, and sound, networks, Bluetooth and the
battery in the panel. macOS takes some keys before we get them, such as ⌘Tab, ⌘Space and ⌃⌘Q.

## Apps on other platforms

Our apps can also run without the desktop, with their own look or that of the platform:

```sh
cargo run -p byo-native -- run gtk notes
```

See [`platforms/PLATFORMS.md`](platforms/PLATFORMS.md) and [`platforms/tool/TOOL.md`](platforms/tool/TOOL.md).

## Website

[`website`](website/README.md) has the pages about BYO/OS, and the manuals for everyone and for developers.

## License

BYO/OS is licensed under either of the [MIT license](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), as you
prefer. Anything that you contribute is licensed in the same way, unless you say otherwise.

What it is made of has licenses of its own, such as the fonts in [`assets/fonts`](assets/fonts) and what is in
[`third_party`](third_party). The app Licenses shows all of them.
