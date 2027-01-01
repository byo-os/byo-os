# Translations

`byo-translations` is an editor for the `.po` and `.pot` files of Gettext, for ours ([`STRINGS.md`](../../libs/strings/STRINGS.md)) and those of others.

```sh
byo-translations assets/locale/de/byo-notes.po
```

It has one window with one file. Opening another one asks first if something isn't saved.

| File | What is in it |
|------|---------------|
| `doc.rs` | The open file: changing it, undo, problems, plural forms, updating and saving |
| `memory.rs` | Translations from other files, and where the glossary is |
| `plurals.rs` | The plural forms of languages |
| `words.rs` | What is said about a text: problems, arguments, the preview, and the notes for a model |
| `tools.rs` | Writing tools and agents |
| `draw.rs`, `settings.rs`, `lib.rs` | The window, the settings (domain `translations`), and events |

Reading, writing, checking and merging is in `byo_strings`.

## Files stay as they are

`byo_strings::original` keeps what was read, and only writes those entries again that were changed. The header gets a new date and who it was when
saving, if it has fields for that, and the name and email from the settings. What isn't used any more (`#~`) isn't shown, but stays in the file.

Each second, it looks whether the file has changed on disk. Without changes of our own, it is read again, otherwise someone is asked.

## The list

What is in the list only changes with the filter, the search or the order, not while someone writes. So a text that was just translated stays there
in “Untranslated” until then.

*With Problems* is for what `checks` finds. Words of the glossary that weren't used are only hints, as there can be good reasons for others.

## Suggestions

`Memory` reads the `.po` files of the same language in the folder that has those of the languages, in a thread: `locale/de/a.po` also gets
`locale/de/b.po`, and `po/de.po` what is next to it in German. Those with at least 60% in common are shown. Only what is exactly the same counts as
done if someone takes it.

The glossary is `glossary/<language>.toml` in one of the folders above the file, as ours are, or a file that someone has chosen for that language
(the key `glossaries`, with `language=path` in each line).

## Writing tools

`?translate assistant:writing` gets one text after the other, or one form of it, with `notes` for what the model has to know: comments and context, which numbers the form is
for, arguments to keep, the style and terms of the glossary, and similar translations. The assistant asks before anything is sent to someone else. The profile `translations` of the
[firewall](../../system/orchestrator/FIREWALL.md) lets this app ask for it.

An answer without all arguments, or with others, is asked for once more, with what was wrong, and left out after that. All others are marked as fuzzy until someone approves them. What someone has written in the
meantime is kept. All of it is one step for undo, and has a `task` with progress.

## Agents

“Hand Over to Agent…” saves the file, and sends `?share apps:byo-agents` with a folder in `paths` and the message as `text`, see
[`AGENTS-APP.md`](../agents/AGENTS-APP.md#from-other-apps). The folder is our repository if the file is in it, so that the agent can use `byo-strings check`, and otherwise that of the file, with
`msgfmt`. Nothing is sent to the agent before someone presses Send.
