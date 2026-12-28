# Torrents

`byo-torrents` downloads and shares files over BitTorrent. [Transmission](https://transmissionbt.com) does that, a program
that has to be installed. The app is only its window. If it isn't there, the window offers to
[install it](../../services/COMPONENTS.md), with Homebrew or the package manager of the system, which asks for a password. The command is there, too.

## Why Transmission

| | License | Condition | For us |
|---|---|---|---|
| **Transmission** (`transmission-daemon`) | GPL 2 or 3 | several versions in 2026, with fixes for security | in all distributions and Homebrew. Has a documented protocol for all that the window needs: links, DHT, choosing files, limits for speed and ratio, a queue. Nothing to build |
| aria2 | GPL 2 or later | last version from 2023, hardly any changes since | mostly for HTTP. No queue for seeding, and few details about people and pieces |
| rqbit (`librqbit`) | Apache 2 | alive, mostly by one person | a library in Rust, which would be ours to keep up to date. It brings many crates with it, such as an async runtime and an HTTP server, and has fewer limits |
| libtorrent (Rasterbar) | BSD | alive, in qBittorrent and Deluge | the most complete one, but C++ with Boost to build, and a wrapper to write |

BitTorrent means to read data from strangers all the time. So it is worth a lot that this happens in another process,
which distributions update when something is wrong with it. As a separate program, its license doesn't matter for ours.

## Our own instance

Someone may run Transmission for something else, and that one is never touched. Ours has:

- its folder, `$XDG_DATA_HOME/byo-os/torrents/engine`, which nobody else may read
- a free port on `127.0.0.1` for requests, a new one each time, and one for others on the internet that is random, too
- a new password from `/dev/urandom` each time, which is in its `settings.json` and never on a command line
- no scripts, and no folder that it takes torrents from

Its `settings.json` is written anew before each start, in the names of version 4.0 and those of 4.1. The requests are those of
4.0, which 4.1 understands as well. Version 5 may not, so `rpc.rs` has to learn the new ones before.

`engine.rs` runs it in a thread, asks once a second what is going on, or every five if nothing is, and does what the window
wants. If the app crashes, Transmission goes on. The next start finds its port and password in `run.json`, and uses it again.

Debian and Ubuntu start an instance for the whole computer when the package is installed. It has nothing to do with ours, and the
window says how to turn it off.

## What isn't trusted

- **Links.** Any website can open one, so each opens a sheet with what it is, and nothing is loaded before someone says
  yes. A link is taken apart, and Transmission gets a new one with only the hash, the name and trackers with `http`,
  `https` or `udp`.
- **`.torrent` files.** `bencode.rs` has limits for size, depth and count. Links to such files on websites have to be
  downloaded first.
- **Names of files.** None may be absolute, or have `..`, control characters or empty parts. Files with such names aren't
  accepted (`names.rs`). For links, the names are only known once others have sent them. Transmission cleans them, and they
  are checked again then. If one isn't right, the torrent is stopped.
- **Symbolic links.** Nothing below one is moved to the trash.
- **What is shown.** Characters that change the direction of text are replaced, as they can hide what a file is.

## Removing

A torrent is only taken from the list, unless someone wants its files to be gone, too. Then they are moved to the trash, which
Transmission itself can't do. The whole folder is moved if there is nothing else in it, and only the files of the torrent if there is.
If the folder is on another disk, moving it to the trash can fail, which the window says.

## Without a window

Downloads go on when the window is closed. The panel shows them as [tasks](../../services/DESKTOP.md#tasks), where they can
be paused, and a notification says when one is complete. Once none is left and nobody has a notification to read, the app ends.
Sharing goes on the next time it is opened.

## Settings

In the domain `torrents`. Ctrl+, shows them.

| Key | Default | Meaning |
|---|---|---|
| `folder` | that for downloads | where to save, can start with `~` |
| `down`, `up` | `0` | the highest speeds in KB/s, 0 for no limit |
| `ratio` | `2` | how many times as much is shared as was downloaded, 0 for no limit |
| `downloads`, `seeds` | `5`, `10` | how many at once, 0 for no limit. Others wait |
| `open-port` | `true` | whether the router is asked to let others connect (UPnP, NAT-PMP) |
| `find-others` | `true` | DHT, exchange between people, and those in the same network |
| `only-encrypted` | `false` | no connections that aren't encrypted |
| `notify` | `true` | whether a notification says that something is complete |
