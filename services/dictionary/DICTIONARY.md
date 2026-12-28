# Dictionaries

`byo-dictionary` looks up words: definitions, synonyms, antonyms, examples and translations. It only reads files on this
computer, and asks nobody else, so nobody hears what someone looks up. The app is `byo-lexicon` (“Dictionary”).

## Asking

The object is `dictionary:all`, of type `dictionary`. Its `version` is another one whenever other dictionaries count, and `count` says
how many do. In Rust, `byo_kit::dictionary` reads and draws what comes back.

| Request | |
|---|---|
| `?define` with `text` | `count`, and `articles` with what each dictionary says. If there is nothing, `near` has words that may have been meant, one per line |
| `?words` with `text` and `count` | `words` that start with it, one per line, up to 500 |
| `?dictionaries` | `all`: one line for each that is installed, with its ID, name, languages, license, website, size, whether it is one of the user, and whether it is on |
| `?remove` with `id` | deletes one of the user, or says why not in `error` |

| Message | |
|---|---|
| `.look-up` with `text` and `seat` | shows the small panel, next to the character `index` of the object `at`, or at `x`, `y` and `height` on the screen, or else in the middle |
| `.arrange` with `ids` | their order, one per line |
| `.use` with `id` | words are looked up in it, or not any more with `off` |
| `.look-again` | something has been installed |

Everyone may look up words. `?remove`, `.arrange` and `.use` are for the profile `dictionaries`, which only the app has.

`articles` has one line for each thing, with tabs between the fields. The first says what it is: `dictionary` (ID and name), `word` (and how it is
pronounced), `class` (such as `noun`), `sense` (what it means), `note`, `example`, or how other words relate to it: `synonyms`, `antonyms`,
`similar`, `broader`, `narrower`, `related` and `see-also`.

A word is found however it is written, with large or small letters and with or without accents, and English ones also by their
forms: `mice` is `mouse`.

## Where someone types

The menu of text fields has “Look Up “word””, for what is selected or the word at the caret, unless it is a password. ⌃⌘D does the
same in everything that answers `?text-context`. If there is no text, it opens the app.

The panel is a [`floating-panel`](../windows/WINDOWS.md#floating-panels). It shows the first meanings of each dictionary. Its words can be pressed. Enter opens the app, and Escape or a press next to
it closes it. Once someone has moved it, it stays, and shows the next word that they look up in the menu. For the moment in which it finds out what is selected, the daemon has an `ime`, as `byo-characters` does. That is gone before anything
is shown, so it doesn't see what is typed.

## Which dictionaries there are

| Where | What |
|---|---|
| `~/.local/share/byo/lexicon/<id>` | one folder for each dictionary of the user |
| `dictd/*.index`, `mythes/th_*.dat` and `wordnet` in `/usr/share`, `/usr/local/share`, `/opt/homebrew/share` and others in `XDG_DATA_DIRS` | packages of the system |

These formats work:

- **WordNet**: `index.noun`, `data.noun` and so on
- **dictd**: an `.index` with a `.dict` or `.dict.dz`. All of [FreeDict](https://freedict.org) have it.
- **MyThes**: a `.dat` in UTF-8 or Latin-1. It is the format of LibreOffice's thesauri.

A folder can have an `about.toml` with `name`, `from`, `to` (languages such as `en`), `license` and `website`. To add one by hand, put it there and
open the app again, or send `.look-again`.

The files stay on the disk. Only what is needed to find words is in memory, from the first question until ten minutes after the last.

## Downloads

Those that the app offers are in [`services/components/list/lexicon.toml`](../components/list/lexicon.toml), and
[`lexicon.sh`](../components/scripts/lexicon.sh) gets them. See [`COMPONENTS.md`](../COMPONENTS.md). They are separate works with licenses of their own, and aren't a part of BYO/OS. Settings can also remove those that people have copied into the folder
themselves, see [`installed-items`](../COMPONENTS.md#what-isnt-in-the-list).

| What | License |
|---|---|
| [Open English WordNet](https://en-word.net) 2025 | CC BY 4.0 |
| Thesauri of [LibreOffice](https://github.com/LibreOffice/dictionaries), at one commit | different ones, such as LGPL 2.1 |
| [FreeDict](https://freedict.org), of which some are made of Wiktionary | CC BY-SA 4.0 or GPL |

To add another one, add it to the list, with its size and SHA-256. Its ID has to be the name of its folder. Those whose license isn't clear, such as
the Czech and Polish thesauri, aren't in it, nor is Japanese – English, whose words are written in a way that isn't easy to look up.

## Settings

In the domain `dictionary`: `order` and `off`, both lists of IDs.
