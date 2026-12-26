# The browser

`byo-browser` shows websites. The engine is that of [Ladybird](https://ladybird.org), which is independent of Google, Apple
and Mozilla. Ladybird has a program without any windows, `ladybird-hub`, that starts all others: one per website, one for the
network, one for pictures and so on, each in a sandbox. Its own windows are only one of those that can talk to it. We are
another, so nothing of it is built here.

```
byo-browser  <--- socket --->  ladybird-hub  <--->  WebContent, RequestServer, ImageDecoder …
     |                                                   |
  protocol                                         shared memory
     |                                                   |
orchestrator --- +buffer path=/proc/… ---> compositor <--+
```

Ladybird is still an **early version**. Many websites work, some don't, and it has seen less attacks than others.

The picture is that of Linux. What differs on macOS is [below](#on-macos).

## The engine

It is a separate download of about 100 MB, which the browser offers if it isn't there, or `engine/fetch.sh` does, on Linux
and macOS. It is a release of Ladybird as it is, with a checksum that is in the script. The browser looks for it in

1. `$BYO_LADYBIRD`
2. `~/.local/share/byo/ladybird-<version>`
3. `/usr/lib/byo/ladybird-<version>` and `/usr/local/lib/byo/ladybird-<version>`
4. `/opt/ladybird`, where its own packages are, or `/Applications` on macOS

and only takes the version that it knows, as the messages change with each.

In these folders, the hub is `libexec/ladybird-hub`, or `Ladybird.app/Contents/MacOS/ladybird-hub` on macOS.

### Getting it on a Mac

```
sh apps/browser/engine/fetch.sh
```

It needs Apple silicon and macOS 14.4 or newer, but nothing from Homebrew, and nothing is built. The script downloads the
disk image of Ladybird's own release (84 MB), and copies `Ladybird.app` out of it (250 MB) to
`~/.local/share/byo/ladybird-<version>`. If you have the same version in `/Applications`, that is used, but it updates itself
if you let it, and then another version is there that we can't talk to.

To build it instead, for example to look for an error in it, get the source archive of the same version from
[releases.json](https://download.ladybird.org/releases.json), and follow its `Documentation/BuildInstructionsLadybird.md`. That
takes long and needs Xcode 26. Then set `BYO_LADYBIRD` to `Build/release/bin` in it, where `Ladybird.app` is.

### Another version

The messages are in `engine/<version>.schema`, made from the sources of Ladybird:

```
python3 -I apps/browser/engine/schema.py <sources of Ladybird> <version> > apps/browser/engine/<version>.schema
```

Then change the version in `src/hub.rs` and `engine/fetch.sh`, with the checksums for Linux and macOS from
[releases.json](https://download.ladybird.org/releases.json), and run the tests: they check that all messages that we use are
still there and have the same fields.

## What is where

| File          | What it does                                                                      |
|---------------|-----------------------------------------------------------------------------------|
| `wire.rs`     | Reads and writes messages, as the schema says                                     |
| `hub.rs`      | Starts the engine, and talks to it                                                |
| `platform.rs` | What depends on the system, with a file for each in `platform/`                   |
| `frames.rs`   | Turns the memory that pages are drawn to into `buffer` objects                    |
| `keys.rs`     | Keys, pointers and wheels, as the engine wants them                               |
| `browser.rs`  | Windows, tabs, and what happens in them                                           |
| `draw.rs`     | What they look like                                                               |
| `address.rs`  | What is an address and what isn't, and which website it belongs to                |
| `places.rs`   | History, bookmarks and open tabs, in `~/.local/share/byo-os/browser/*.jsonl`       |
| `asks.rs`     | What pages ask for, such as `confirm()` and the camera                            |

The engine keeps cookies and what websites store, in `ladybird` next to those files. Private windows have neither.

## On macOS

The messages are the same, but nearly everything around them is not. All of that is in `src/platform/`.

- **The connection** isn't a socket. Ladybird's processes only talk over Mach ports there, and there is no option for something
  else. We register a name (`bootstrap_register`), start the hub with `--ui-mach-server=<name>`, and it asks there for its two
  ports. Only the process that we have started gets them. Each message is a Mach message then, with files as "file ports".
  Once nobody has a right to send any more, the other side has ended, and the kernel says so.
- **Pages** are drawn into an `IOSurface`, also with `--force-cpu-painting`. The message only has a port for it, and nothing that
  has a name, so the compositor can't open it. We copy what is new in it to shared memory with a name (`byo::memory::Shared`) for
  each frame. There is one copy for each surface, and the engine gets a surface back when the compositor has read its copy.
- **Icons and mouse pointers** are in POSIX shared memory without a name, which can be mapped, but not read like a file. They
  are copied, too.
- **Keys**: the engine expects those of a Mac there, so ⌘ stays ⌘. With `style=pc`, Control becomes ⌘ for it instead.

`src/platform/message.rs` has the layout of the messages, and is also tested on Linux. If a page stays white, look at what the
browser writes to stderr: "the hub: …" is about the connection, "a picture can't be shared" about the copies.

## How it fits in

- **Keys** go to the page first, and to the menus if it doesn't want them, except for a few like ⌘T, ⌘W and ⌘L that no page can
  keep. With `key-bindings style=mac`, ⌘ does what Control does elsewhere.
- **Text** comes as `textinput` and `composition`, so input methods work. Pages answer `?text-context`, but not for passwords.
- **Passwords** are those of `byo-passwords`. *Edit › Type a password…* offers what is saved for the website, and only types into a
  field for passwords of the same website, also if the page has changed in the meantime. Nothing is filled in by itself. The
  engine doesn't say in which frame a field is, though: on a page that shows another website in a frame, such as an ad, look at
  where the focus is first.
- **The clipboard** can only be read by a page if the engine allows it.
- **Downloads** are `task` objects, with a `notification` at the end. The browser stays until they are done.
- **Videos and music** are a `media-player`, and keep the screen on.
- **What the addresses are** that someone types isn't sent to anyone before Enter. Suggestions of the search engine can be turned on
  in *Options*.

The settings are in the domain `browser`: `search`, `suggest`, `block-popups` and `scripts`.

## What is missing

Extensions, passkeys, printing, picture-in-picture, translation, asking for the location, checking the spelling in pages,
dropping files on them, and tabs that can be put in another order.
