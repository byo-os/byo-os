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

## The engine

It is a separate download of about 100 MB, which the browser offers if it isn't there, or `engine/fetch.sh` does. It is a
release of Ladybird as it is, with a checksum that is in the script. The browser looks for it in

1. `$BYO_LADYBIRD`
2. `~/.local/share/byo/ladybird-<version>`
3. `/usr/lib/byo/ladybird-<version>` and `/usr/local/lib/byo/ladybird-<version>`
4. `/opt/ladybird`, where its own packages are

and only takes the version that it knows, as the messages change with each.

### Another version

The messages are in `engine/<version>.schema`, made from the sources of Ladybird:

```
python3 -I apps/browser/engine/schema.py <sources of Ladybird> <version> > apps/browser/engine/<version>.schema
```

Then change the version in `src/hub.rs` and `engine/fetch.sh`, with the checksums from
[releases.json](https://download.ladybird.org/releases.json), and run the tests: they check that all messages that we use are
still there and have the same fields.

## What is where

| File          | What it does                                                                      |
|---------------|-----------------------------------------------------------------------------------|
| `wire.rs`     | Reads and writes messages, as the schema says                                     |
| `hub.rs`      | Starts the engine, and talks to it                                                |
| `frames.rs`   | Turns the memory that pages are drawn to into `buffer` objects                    |
| `keys.rs`     | Keys, pointers and wheels, as the engine wants them                               |
| `browser.rs`  | Windows, tabs, and what happens in them                                           |
| `draw.rs`     | What they look like                                                               |
| `address.rs`  | What is an address and what isn't, and which website it belongs to                |
| `places.rs`   | History, bookmarks and open tabs, in `~/.local/share/byo-os/browser/*.jsonl`       |
| `asks.rs`     | What pages ask for, such as `confirm()` and the camera                            |

The engine keeps cookies and what websites store, in `ladybird` next to those files. Private windows have neither.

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
