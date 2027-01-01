# Characters

`byo-characters` knows all characters that Unicode has, and has a view of them for everyone. It also has a small one
itself, which appears where someone types. The app with everything there is to know about each is `byo-character-map`.

## The view

```
+character-view chars category=arrows class="flex-1 min-h-0"
```

It is a grid in which people can select, search and scroll. Characters that can't be seen, such as spaces and control
characters, have a frame with their short name or code. Combining marks are on a dotted circle.

| Prop | Meaning |
|---|---|
| `category` | the ID of one, `emoji-smileys` by default, see below |
| `text` | something to search for. If it isn't empty, `category` doesn't matter |
| `sideways` | the IDs of categories, separated by commas, which are next to each other then, and scroll to the side as on phones. `a+b` has two of them under one title. `!navigate` says which one is at the left, and `.navigate` scrolls there |
| `size` | of a cell in pixels, from 24 to 160, 48 by default |
| `picks` | one click is enough for `!open`, and the character counts as used, for a panel or keyboard to choose from |
| `can-share` | the menu of a character has “Share…”, and the app gets `!share` |
| `class`, `width`, `height`, `autofocus` | as on views. The class is `w-full h-full` by default |

`category` and `text` only count when they change, so people stay where they have gone since.

| Event | Meaning |
|---|---|
| `!navigate` | other characters are shown: the `category`, its `name`, how many there are as `count`, and `found` if they are from a search |
| `!select` | one is selected: its `code`, `text` and `name` |
| `!open` | the same, double-clicked or with Enter, or with a tap on a phone |
| `!share` | someone wants to share one, with its `text`. The app makes the [`share`](../share/SHARE.md) object |

`code` has the code points in hexadecimal, with dashes between them if there are several, such as `1F44B-1F3FD`. `text`
is empty for halves of pairs (U+D800 to U+DFFF), which can't be written.

| Message | Meaning |
|---|---|
| `.navigate` | shows a `category`, or what fits `text`, wherever people have gone |
| `.reveal` | selects one, by its `text` or `code`. If it isn't there, it goes to its block or group |
| `.focus` | gives the focus of a `seat` to the grid |

Ctrl+C copies what is selected, and it can be dragged somewhere. The menu of the right button also has favorites, the
color of the skin for emoji of people, and shows what is around a character in its block.

## Searching

It finds characters by

- code points: `U+2192`, `2192`, `0x2192`, `&#8594;` or `\u2192`
- themselves: pasted text shows each character that is in it
- the beginnings of words in their names, the names they had before, and keywords: `right arrow`, `euro`, `lol`

What is used most comes first. There are at most 800.

## Asking

The object `characters:characters` is for all that isn't about a view. Its `version` changes when an answer to
`?character` could be another one, because someone has a new favorite or another color of the skin.

| Request | Answer |
|---|---|
| `?categories` | `ids`, `labels`, `groups` and `glyphs` (a character that stands for it), one per line |
| `?character` with `text` or `code` | everything about it, or `error=not-found` |

The answer to `?character` has these, unless there is nothing to say:

| Prop | Example |
|---|---|
| `code`, `text`, `name` | `2192`, `→`, `Rightwards arrow` |
| `shown` | what to draw for it. With the flag `invisible`, that is only a label |
| `points`, `decimal` | `U+2192`, `8594` |
| `utf-8`, `utf-16` | `E2 86 92`, `2192` |
| `html`, `escape` | `&rarr;`, `\u{2192}` |
| `block`, `block-category` | `Arrows`, `block-2190` |
| `script`, `category` | `Greek`, `Lowercase letter (Ll)` |
| `names`, `words` | other names and keywords, one per line |
| `group-category`, `version` | of emoji: `emoji-people`, and since which version of emoji it is there |
| `tones` | the codes with each color of the skin, the usual one first |
| `related`, `related-shown` | the codes of similar ones, and what to draw for them |
| `favorite` | a flag |

| Message | Meaning |
|---|---|
| `.copy` | puts `text` into the clipboard of the `seat`. `of` is the character that it is about, if it is something else, such as its name |
| `.favor` | makes `text` a favorite, or not any more with `off` |
| `.pick` | opens the small window [where someone types](#where-someone-types), or closes it, for the `seat`. The menu Edit does this |
| `.tone` | the color of the skin for all emoji: `value` from 1 to 5, or 0 for none |

## Categories

- `recent` and `favorites`
- `emoji-smileys`, `emoji-people`, `emoji-nature`, `emoji-food`, `emoji-travel`, `emoji-activities`, `emoji-objects`,
  `emoji-signs` and `emoji-flags`
- `symbols` with the most common ones, and then `arrows`, `math`, `currency`, `punctuation` and others
- `script-…` for writing systems, such as `script-greek`
- `block-…` for each block, with its first code point, such as `block-2190`

## Where someone types

⌃⌘Space opens the small one at the caret, and closes it again. Unless keys are as on a Mac, Super+. does so, too.

| Key | |
|---|---|
| letters | search |
| arrows, Page Up, Page Down | choose |
| Enter | inserts it and closes. With Shift, it stays open. So does a click with Shift |
| Tab | the next category |
| Escape | closes |

The field of the app keeps its focus, because the view has `focus-over`, and gets the character with `.text`, as from
an input method. To know which field that is, the daemon makes an `ime` when the shortcut is pressed. It lets all keys
pass, and is gone when the picker closes, so nothing goes through it at other times. If no field says that it takes
text within 0.4 seconds, or if it is one for a password, nothing appears.

`?text-context` and `?measure` say where the caret is. That is asked again twice a second, so the picker goes to
another line with it. It is a [`floating-panel`](../windows/WINDOWS.md#floating-panels). Once someone has moved it, it stays open there, and
inserts characters into whichever field has the focus.

## Files

`$XDG_DATA_HOME/byo-os/characters/used.txt` has what was used lately, favorites and the color of the skin.

The data is built in, from Unicode 17 and the annotations of CLDR, both of which have the
[Unicode License](data/LICENSE.txt). `data/make.py --fetch FOLDER` downloads them into a folder and makes the files in
`data` again.
