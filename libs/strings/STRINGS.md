# Translations of our programs

What programs say is in their source in English, and the translations are in `assets/locale`:

| | |
|---|---|
| `templates/<program>.pot` | all texts of a program, or of a library. Made by `byo-strings`, never by hand |
| `templates/common.pot` | words for all programs, such as “Cancel”, written by hand. They aren't in other templates |
| `templates/apps.pot` | names of apps and so on, from the `app.toml` files |
| `templates/components.pot`, `widgets.pot` | what components and widgets are called and for, from `services/components/list` and `services/widgets/widgets` |
| `templates/app-menus.pot` | the menu bars that `byo-menus` has for apps of others, from `services/menus/menus` |
| `<language>/<program>.po` | the translations |
| `glossary/<language>.toml` | what things are called, and the style. Read it before translating. A language with a glossary is one that we have |

## In the source

```rust
use byo_kit::{tr, trc, trn};

tr!("Delete “{name}”?", name)                       // a String. Or name = file.name()
trn!("{count} note in {folder}", "{count} notes in {folder}", notes.len(), folder)
trc!("state", "Open")                               // if the same English word means something else elsewhere
tr_later!("noun", "Archive")                        // the same in a constant
// Translators: {app} is the name of an app
tr!("Quit {app}", app)
```

- **Whole sentences.** Never put them together from parts, and never put a word into another text: “Delete {kind}” with “file” or “folder” is wrong in
  most languages. Use one text for each, or `{kind, select, folder {Delete the folder?} other {Delete the file?}}`.
- **What people or other programs have written is an argument**, never a part of the text. It gets what it needs for text in the other direction.
- **`trn!` for whatever has a number with it**, never `if n == 1`. Its number is `{count}`, and it has the separators of the language. Others need `{size, number}`.
- **A constant** can't be translated when the program is built: put `tr_later!("…")` there, and `tr_now!(label)` or `here!().of(label)` where it is shown.
- **A short text needs a context if it could be something else**, as the same text of all programs is translated only once. Most of all, English nouns, verbs and states look the same: a
  button “Archive” does something, and a folder “Archive” is something, so that is `trc!("noun", "Archive")`. The same goes for “Volume” (sound, or shares that were traded) and “Calm” (wind, or a
  mood). What something does is without a context, and what is less common has one. Use those that there are (`git grep 'trc!("'`), such as `noun`, `state`, `size` and `menu`.
- **If a word is only hard to guess**, such as “Ring” for having a device make a sound, a comment `// Translators:` says what it does.
- **Don't compare with a translation**, and make no IDs of it. Keep names for the program in English and lowercase, apart from what is shown.
- **Dates, sizes and numbers** are written by `byo_kit::formats`: `time(&t, "%-d %B %Y at %H:%M")`, `short_date`, `bytes`, `number`, `percent`, `money`. Lists are `formats::list`, and never
  `join(", ")`.
- **Draw again** if `formats::is_new(&commands)`, which is also so for another language. Call `formats::observe(&out)` once at the start.
- Words that someone might search for, in lists that aren't shown, stay in English, and the translated label is searched, too.
- Labels in the middle of another text, such as `archive=Archive` in the options of a menu, go through a macro, too: `format!("archive={}", tr!("Archive"))`. The check finds
  those that don't.
- What only developers see stays as it is: logs, and errors that nobody shows. If `byo-strings unmarked` finds such a text, put `// Not translated` at the end of its
  line or above it.

Tests see English, whatever the language of the computer is. `byo_kit::localized::within("pt-BR", || …)` runs a part of one in another language.

## Seeing what is missing

`byo-settings write region language en-XA` makes up a language: `[Ðéļéţé··]`. What has no accents isn't translated, and what doesn't fit would not fit in German either.
`ar-XB` is the same from right to left.

## The tool

```
byo-strings update               find all texts, and bring templates and translations up to date
byo-strings check [language…]    whether everything is there and without mistakes. CI runs this
byo-strings stats                how much is translated
byo-strings unmarked [program…]  what looks like text, but isn't translated
byo-strings todo <language>      what isn't translated, as lines of JSON
byo-strings take <language>      the same lines with "t" on stdin, to put them into the files
```

After changing texts, run `cargo run -p byo-strings update`. A translation for a text that was changed a bit stays, but is marked as fuzzy, so that
someone looks at it, and isn't used until then. The same text in several programs is only translated once. Translations can also be changed with the app Translations, or any other editor for `.po`
files.

`todo` has `s` (the text), `p` (its plural), `c` (its context), `note` and `in` (the programs). An answer is the same with `t`, which is a list for those with `p`: one for
each form of the language, in the order of `plural_forms` in its glossary.

With `--short`, both have lines with tabs instead: a name for the text, the text, its plural, and a comment after `# `. The answer is the name and the translation, or all forms. Line breaks are `\n`.

As a library, `document` reads and writes files, `original` writes one back so that only what was changed is different, `glossary` reads those of `assets/locale/glossary`, and
`checks` says what is wrong with a translation. The app Translations uses them, too.

`check` finds missing translations, arguments that were lost or are wrong, mistakes in the braces, another number of forms or lines, missing “…”, and spaces at the ends.

## Another language

Write `glossary/<language>.toml`, with all of `glossary/terms.txt`, run `update`, translate `todo`, and add it to `LANGUAGES` in `libs/kit/src/localized/cldr.py`, which makes `cldr.rs`. The settings
offer whatever has a `common.po`.

**Languages are called by their name and script**, never by a country or a people, and have no flags: “Mongolian (Cyrillic)” and “Mongolian (Traditional)”, “Chinese (Simplified)”. Many are written in several
countries, and who reads which script isn't ours to say. In their own language, they are what CLDR has (`language::own_name`), as are names of countries and regions, which are only where
a region is meant, such as for the format of dates. We don't make up any of them.

### Betas

A language in `BETA` of `libs/kit/src/language.rs` isn't finished. That is for those where we can't say that the texts are good, such as `mn-Mong`, Mongolian in its own script. It is different from others in that

- `check` counts what is missing instead of failing. Mistakes in what is there are errors, as always.
- it has “(Beta)” after its name in the settings, which say that it isn't complete and wasn't checked,
- each text that it doesn't have comes from another language, which people can choose, see [`SETTINGS.md`](../../services/settings/SETTINGS.md).

Start with what people see all the time: `common.po`, menus, buttons and settings. It is no beta anymore once `check` counts nothing, and someone who reads the language every day has gone through the glossary and used the
desktop with it. Both are needed.
