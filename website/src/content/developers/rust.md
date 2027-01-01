---
title: In Rust
description: The byo and byo-kit crates, which our own apps are written with.
---
Everything in BYO/OS is written in Rust, so it has the most help. There are two crates:

| Crate | |
|---|---|
| `byo` | The protocol: reading, writing, and macros that check commands when you compile |
| `byo-kit` | What apps have in common: pages, sheets, menus, alerts, sidebars, settings, files, formats |

They aren’t on crates.io yet, so get them from the repository:

```toml
[dependencies]
byo = { git = "https://github.com/byo-os/byo-os" }
byo-kit = { git = "https://github.com/byo-os/byo-os" }
```

## The macro

`byo!` takes the protocol nearly as it is. A mistake in it is an error of the compiler, and values in `{ }` are escaped for you.

```rust
use byo::byo;

struct Track {
    id: &'static str,
    title: &'static str,
}

fn main() {
    let tracks = [
        Track { id: "one", title: "First Song" },
        Track { id: "two", title: "Second \"Song\"" },
    ];
    let playing = Some("one");

    byo! {
        +view list class="flex flex-col gap-1 p-4" {
            for track in &tracks {
                +view {track.id} class="px-3 py-2 rounded-item" {
                    if playing == Some(track.id) {
                        +text _ content="Playing" class="text-accent text-xs"
                    }
                    +text _ content={track.title} class="text-fg"
                }
            }
        }
    };
}
```

`for`, `if` and `if let` work as in Rust. `_` is for objects that you never mention again.

| Macro | |
|---|---|
| `byo!` | writes a batch to stdout |
| `byo_write!` | writes commands to an `Emitter`, such as for several at once |
| `byo_str!` | a string that is made when you compile |
| `byo_commands!`, `byo_vec!` | commands as values |
| `byo_assert_eq!` | for tests: compares what an app has written by what it means |

## The kit

`byo-kit` has the parts that a real app needs, so that it behaves like the others. Some of its modules:

| Module | |
|---|---|
| `menus` | the menus of an app from a table, with shortcuts |
| `page`, `split` | pages, sheets, and a sidebar that is a page on phones |
| `alert`, `dialog` | questions, and buttons in the right places |
| `files`, `folders`, `trash`, `undo` | files, replaced as a whole or not at all |
| `formats`, `dates` | “3 items”, “1.5 MB”, “Yesterday”, and the region of the person |
| `web` | HTTPS, only from hosts that may be asked |

[`apps/calculator`](https://github.com/byo-os/byo-os/tree/main/apps/calculator) and [`apps/color-meter`](https://github.com/byo-os/byo-os/tree/main/apps/color-meter) are small enough to read in one go.

## Programs as threads

If `main` only calls `byo::pipes::main("my-app", my_app::run)`, the same app also runs as a thread, which is what phones and browsers need. See [BYO Native](/developers/native/).
