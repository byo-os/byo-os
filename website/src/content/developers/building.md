---
title: Building BYO/OS
description: Get the source, build it, and run it in a window.
---
## What you need

- [rustup](https://rustup.rs). The right version of Rust installs itself on the first build.
- On Debian and Ubuntu:

```sh
sudo apt install pkg-config libx11-dev libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev libfontconfig1-dev xwayland
```

- On a Mac: `xcode-select --install`

## Build and run

```sh
git clone https://github.com/byo-os/byo-os
cd byo-os
./update.sh     # the newest code, fonts and icons
./build.sh      # everything
./run.sh        # the desktop, in a window
```

Always build everything. Programs of different versions don’t fit together. `./build.sh --release` takes longer, and makes everything much faster.

| | |
|---|---|
| `./run.sh --phone` | with the size of a phone |
| `./run.sh --phone-and-desktop` | both, in two windows |
| `./run.sh --software` | without a GPU |
| `./run.sh --eink` | as on paper |
| `./run.sh ./my-app` | with one app besides the usual services |

## Look inside

```sh
RUST_LOG=byo_compositor=debug ./run.sh      # every object and event
RUST_LOG=byo_messages=trace ./run.sh        # all that programs say to each other
```

The second one also logs what is typed.

## Tests

```sh
cargo test --workspace
./clippy.sh -D warnings
cargo fmt --check --all
```

The tests of the compositor need `assets/fonts/fetch-tuned.sh` once.

## Where things are

| Folder | |
|---|---|
| `system` | the orchestrator and the compositor. Nothing works without these |
| `services` | daemons. Each makes something better, and the desktop starts without them |
| `apps` | what people open |
| `libs` | shared code |
| `platforms` | [BYO Native](/developers/native/) |
| `distro` | [discs and packages](/developers/distribution/) |

`AGENTS.md` in the root has all conventions, and a file next to each part says how it works and why.

## Contribute

Open an [issue](https://github.com/byo-os/byo-os/issues) before you begin something large. What you contribute is under both of our licenses, MIT and Apache 2.0, unless you say otherwise.
