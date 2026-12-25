# BYO/OS

A terminal-protocol-based desktop environment. All communication happens via ECMA-48 APC escape sequences over stdin/stdout.

## Requirements

- [rustup](https://rustup.rs) — the toolchain version is pinned in `rust-toolchain.toml`
  and installed automatically on first build
- On Linux, development files of a few libraries. On Debian and Ubuntu:
  `pkg-config libx11-dev libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev
  libfontconfig1-dev`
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
system/boot           starts it as the whole screen, for a custom distribution
examples/ime          input methods and an on-screen keyboard
```
