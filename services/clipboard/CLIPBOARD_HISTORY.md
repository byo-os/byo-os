# What was copied before

`byo-clipboard` keeps what was copied when its program ends (see
[`CLIPBOARD.md`](../../system/compositor/CLIPBOARD.md)), and also a history of it: text, also with styles, links, colors,
pictures and lists of files. It has a panel to choose from, and the app `byo-clipboard-history` shows all of it in a
window.

## The panel

⌃⌘V opens it where someone types, or ⊞V if the keyboard isn't used as on a Mac. If nothing with text has the focus, it is
in the middle of the screen. The icon in the menu bar opens it there. It has the focus itself, and whoever had it before
doesn't notice, thanks to `focus-over`. It is a [`floating-panel`](../windows/WINDOWS.md#floating-panels). A press next to it closes it, unless
someone has moved it.

| Key | What it does |
|---|---|
| typing | finds what has all these words in it, or is from an app of that name |
| ↑ ↓ Page Up, Page Down | choose |
| Enter, or a double click | pastes it |
| Shift+Enter | pastes only the text of it |
| Ctrl+1 to Ctrl+9 | pastes one of the first |
| Ctrl+C | copies it without pasting, if nothing is in the search field |
| Ctrl+P | pins it, so it stays at the top and is never too old |
| Ctrl+Delete, or Ctrl+Backspace without a search | forgets it |
| Ctrl+, | the settings |
| Escape | closes the panel |

⌘ works as well as Ctrl. To paste, it is put on the clipboard, and then a `keyboard` of ours presses ⌘V or Ctrl+V, or
Ctrl+Shift+V if a terminal is in front, as that is what all programs know. Without the setting `paste`, it is only on the
clipboard.

## What is kept

The history gets the types of a `clipboard` that are worth it: files, a color, plain text, HTML and RTF, or a picture if
there is nothing else. If the same thing is copied again, it comes to the front.

Which app it is from is known for our own ones. Others copy through `byo-wayland` or the text daemon, so it is the app of
the active window then, which can be wrong if a program copies something in the background. What was copied outside, where BYO/OS
runs in a window of another system, is from that system.

These are never kept:

- what has the flag `secret`, which the text daemon sets for password fields, and all from `byo-passwords`
- what has one of the types by which programs say so: `x-kde-passwordManagerHint`, `org.nspasteboard.ConcealedType`,
  `org.nspasteboard.TransientType` and the like
- what was copied in a well-known password manager, or an app in the setting `ignore`
- the `primary` selection
- anything while it is paused, or before the settings are known

It is only in memory, unless `save` is on. Then each thing is a file in `$XDG_DATA_HOME/byo-os/clipboard`, which only the
user can read, but which isn't encrypted. Turning `save` off deletes these files. Turning `history` off also forgets what
is in memory.

## Settings

In the domain `clipboard`. Ctrl+, shows them.

| Key | Default | Meaning |
|---|---|---|
| `history` | `true` | whether anything is kept |
| `paused` | `false` | whether nothing new is kept for now |
| `count` | `200` | how many, without those that are pinned |
| `days` | `7` | how old they get, 0 for no limit |
| `largest` | `16` | megabytes for one thing. What is larger isn't kept |
| `total` | `64` | megabytes for all |
| `pictures` | `true` | whether pictures are kept |
| `save` | `false` | whether it is on the disk, too |
| `paste` | `true` | whether what is chosen is pasted at once |
| `shortcut` | | the keys that open the panel, such as `Meta+Shift+V`. The usual ones if it is empty |
| `share-with-host` | `true` | whether the clipboard is the same as that of the system that BYO/OS runs in a window of. The compositor does that, see [`CLIPBOARD.md`](../../system/compositor/CLIPBOARD.md#outside) |
| `ignore` | | the `app-id` of apps to leave out, with spaces between them |

## For the app

There is an object `+clipboard-history history version=12 count=34`, with the flags `paused` and `off`. The `version`
changes whenever something in it does. Only programs with the profile `clipboard-history` may see it or ask it, as it is
about as private as what someone types.

| Request | Answer |
|---|---|
| `?entries text="two words" kind=link` | `count`, and `ids`, `kinds`, `titles`, `apps`, `icons`, `times`, `sizes`, `pinned` and `rich`, with one line for each |
| `?entry id=5` | its `text`, with `cut` if there is more, and for pictures the `width` and `height`, and a smaller PNG: `picture` in base64, or a file at `picture-path`. With `inline`, it is never a file |
| `?entry id=5 whole` | all of it: its `type`, and a file at `path` that is there for ten seconds. For what isn't a picture, that is its text |

`kind` is `text`, `link`, `color`, `picture` or `files`.

| Message | Meaning |
|---|---|
| `.copy id=5 seat=…` | puts it on the clipboard again, with `plain` only its text |
| `.pin id=5` | pins it, or not any more with `off` |
| `.remove id=5` | forgets it |
| `.clear` | forgets all that isn't pinned, with `all` also that |
