# Apps in several languages

`byo-localization` translates what apps say, so that they don't have to do it themselves. An app ships `.po` files, makes a `t` for each text, and
shows that or refers to it. The daemon finds the translation, puts in numbers and names, and takes care of plurals. If someone chooses another
language, everything changes while apps run, and they don't even hear of it.

```
+catalog main path=/usr/share/locale/org.byo.Notes source=en
+t left message="{count} note" plural="{count} notes" arg-count=3
+t ask message="Delete “{name}”?" arg-name="Plan"

+view footer { +text status content=$t(left) class="text-sm" }
+button ok label=$t(ask)
```

`@t left arg-count=4` changes it wherever it is shown.

This is the plan, most of which is there. [What is there](#what-is-there) says which.

## Texts

| Prop of a `t` | |
|---|---|
| `message` | The text in the language of the source, which is also what it is looked up by. Without a translation, it is shown |
| `plural` | The same for other numbers than 1, as in gettext. `arg-count` decides |
| `context` | Tells texts apart that are the same in the source: “Open” as a verb, or what a door is. It is `msgctxt` |
| `comment` | For translators. It is never shown |
| `arg-<name>` | What is put in for `{<name>}` |

A `t` in a `view` is drawn there, as a `text` with its `class`. At the top level, it is only there to be referred to, and nothing is drawn. A `t` must
not be used for what people have written: that isn't in any catalog, and `{` has a meaning in it. Give it as an argument.

### References

`label=$t(left)` is a reference. It has to be written **without quotes**: `label="$t(left)"` is the text `$t(left)`, which someone may have typed.
Programs that write a value have to quote it if it starts with `$t(`. The emitter of `byo` does that by itself, and `Prop::refer` makes references.

The orchestrator puts the text in its place, in what observers get, and in what daemons get with `?expand`. So nobody else has to know about `t`, not
even the controls daemon. If a text changes, those that show it are told, or asked to draw again. For one batch that has both a `t` and a button with it,
nobody sees anything before both are done.

- They only count in props for text, whose name is or ends in `body`, `caption`, `content`, `description`, `detail`, `hint`, `label`, `message`, `note`,
  `placeholder`, `subtitle`, `summary`, `text`, `title` or `tooltip` (`byo::vars::may_be_text`). Otherwise `class=$t(x)` or `background-image=$t(x)` could get
  around what the orchestrator doesn't allow in these, and `path=$t(x)` around what `byo-remote-run` takes out.
- A program can only refer to its own texts. Others are empty.
- Without the daemon, or as long as it hasn't answered, it is `message` with the arguments put in.

### What can be in a message

| | |
|---|---|
| `{name}` | The argument as it is. `{count}` gets the separators of the language: `1.234` |
| `{length, number}` | The same for other numbers: `1.234,5` |
| `{size, bytes}` | “1.5 MB” |
| `{share, percent}` | “50%”, from 0.5 |
| `{count, plural, =0 {nothing} one {# item} other {# items}}` | By the number, with the forms of the language |
| `{who, select, female {…} male {…} other {…}}` | By a word |

That is a part of ICU MessageFormat, so editors for translations know it (the flag is `icu-message-format`). Most messages only need `{name}`, and plurals are easier with
`plural` and `msgstr[0]`. The rest is for what gettext can't do: two numbers in a sentence, or the gender of a person. A translation may use it even if the source doesn't:

```po
msgid "{name} shared {count} photo"
msgid_plural "{name} shared {count} photos"
msgstr[0] "{gender, select, female {{name} compartilhou} other {{name} compartilhou}} {count} foto"
```

A single `'` is an apostrophe, except before `{` and `}`, where it makes that an ordinary character: `'{'`.

**Agreement with a word** that is put in, such as “a new *photo*” or “ein neues *Foto*”, isn't there yet. An argument can be another text, `arg-what=$t(photo)`, and
translators give that attributes, such as its gender, which `select` can ask for. Fluent does this with terms.

### Parts in other styles

`spans` of a `text` are numbers of characters, which are others in each language. So a message will have tags, `Read the <b>license</b>`, and the `t` says what they
look like, with `style-b="font-bold"`. The daemon makes `spans` of them. In references, they are left out.

### Lists

`buttons="delete=Delete\ncancel=Cancel"` of an `alert` and `options` of a `select` have several texts in one prop. For these, a `t` can be made of others:
`+t both list="delete=remove\ncancel=no"` with the IDs of two others, and `buttons=$t(both)`. (Not there yet.)

## Labels in two languages

People who learn a language can have labels in that one, too: “Save 保存”. `second-language` in the domain `appearance` is such a language, such as `ja`, and `none` if there is
none. Without a word about it, the theme decides, as for the displays of Code Amber. `second-language-for` says which labels have it, and how large it is:
`title=lg group=base sidebar=sm menu=none`.

| | |
|---|---|
| `title` | of windows |
| `group` | of groups of settings |
| `label` | of rows in them |
| `sidebar`, `menu` | |
| `button`, `large-button` | the latter are those with `size=lg` and `xl`, where it is below the other |
| `all` | everything. What comes after that counts more |

Sizes are `none`, `xs`, `sm`, `base`, `lg` and `xl`. Whoever draws a label looks it up in our own translations (`byo_kit::localized::second`), from the text in the language of the person.
So apps do nothing for it, and only labels that we have translated have one: what apps from others bring in catalogs of their own, and what people write, stays as it is. Whoever
has the second language as their first one gets English.

## Catalogs

A `catalog` says where the translations of a program are. It counts for all `t` of that program, and there can be several.

| Prop | |
|---|---|
| `path` | A folder with a file for each language: `pt-BR.po`, `pt_BR.po` or `pt.po` |
| `source` | The language that messages are written in, `en` without it |
| `language`, `text` | Instead of `path`: the content of one `.po` file, for programs that are one file |
| `text-<language>` | The same for several languages, such as `text-ja` and `text-pt-BR` |

Put it before the `t` objects in the first batch.

**Common words.** Nobody has to translate “Cancel” again. We have words that are the same in all programs in [`common.pot`](../../assets/locale/templates/common.pot), such as OK, Cancel, Save and Delete, and with the `context` `menu` also `File`, `Edit`, `View` and `Window`. A program just has a `t` of its own with that message, `+t no message=Cancel`. It can't refer to texts of ours, and doesn't have to know which words we have: what
it has in its own catalog comes first. They only count in a language that the program is translated to as well, or if it has no `catalog`. Otherwise, there would be one Japanese button in an English window. The words are those
that people know from their system, so look there before changing one.

 Of `.po` files, `Plural-Forms`, `msgctxt` and plurals count, and entries that are `fuzzy` are left out. We don't read `.mo`, so nothing has
to be built. Files of more than 8 MB aren't read. What is in them comes from others, so reading it must never end the daemon, nor take long: expressions for plurals are
limited in size and depth.

**Which language.** `region` of `settings` has `language`, a list such as `pt-BR en`. It comes from the key `language` in the domain `region`, or else from the
system. For each text, the first of them counts that has it, where `pt-BR` also means `pt`, and the other way around if there is nothing closer. If the language of the source comes first, the search ends there.

`appearance` has `direction=rtl` if the first one is written from right to left.

## Text from right to left

Arabic and Hebrew go from right to left, with numbers and Latin names in them from left to right.

- **In a line**, the compositor does that, with the algorithm of Unicode. What it can't know is what belongs together. So arguments are put between the invisible characters U+2068 and
  U+2069 if their direction could be another one: “Ana (2)” stays in one piece in a Hebrew sentence. Apps don't have to do anything.
- **Paragraphs** begin at the side that their first letter belongs to. That is so without a class for where text is.
- **The layout** has to be mirrored as well: the sidebar at the right, the arrow for “back” to the right, sliders filling from the right. That is
  [a part of its own](#layout-from-right-to-left).

### Layout from right to left

Views with the class `dir-auto`, and all that is inside, go in the direction of the language. It is a class, and not for everyone at once, as what isn't ready for it would look broken.

| Class | |
|---|---|
| `dir-auto` | From right to left if `appearance` says `direction=rtl` |
| `dir-rtl`, `dir-ltr` | Always so. The latter is for what must not be turned around inside of something else: players, maps, code, a calculator |
| `ps-4`, `pe-4`, `ms-4`, `me-4` | Padding and margins at the start and the end |
| `start-0`, `end-0` | Places. As props, they are `start=12` and `end=12`, for those that someone computes |
| `border-s`, `border-e`, `rounded-s`, `rounded-ss` and so on | Borders and corners |
| `text-start`, `text-end` | Text |
| `text-auto` | Text that begins where its own direction does, such as what someone types, also if it isn't in the language of the rest. Without letters, it is as `text-start` |
| `rtl:` and `ltr:` | Only in this direction, such as `rtl:hidden` |

`flex-row` begins at the right there, `items-start` in a `flex-col` is at the right, and text is at the right unless it says something else, also if it is a time or an untranslated word. `pl-4`,
`left-0` and `text-left` stay as they are, as these are often about places that someone has computed. That is what CSS does, too.

Mongolian goes from top to bottom, and `flow-auto` turns an interface for that, see [`VERTICAL.md`](../../system/compositor/VERTICAL.md). That is a beta.

Our programs are turned around: `Page` and `Sheet` of the kit, and everything that daemons show at the top level, have `dir-auto`. Windows of Wayland and X11 apps and programs of others aren't, unless they
say so themselves. The title bar and the buttons of a window are at the other side for all of them. What covers the content is still said in `safe-area` as left and right on the screen, so both fit together.

What computes places should count from where lines begin:

- `start=` and `end=` instead of `left=`, and `translate-start=` instead of `translate-x=`. The names are also those for `transition`.
- `scroll-x` and `.scroll-to x=` count from where the view begins, which is the right.
- Pointers say in `x` how far they are from the left, and keys are what is on them. If the view goes from right to left, they have the flag `rtl`. In Rust, `byo_kit::mirror::event` turns such an event around, so nothing else has to know about it.
- `byo-icons` mirrors symbols that mean a direction, such as `sf:chevron.left` (the list is in `mirrored.rs`), only in views from right to left. What is about a place, such as directions on a map, needs `dir-ltr` around it.

Time lines and buttons for playing, waveforms and the calculator stay from left to right.

What is missing: a caret at the end of Hebrew or Arabic text that ends with Latin letters is drawn at the left edge. The menu that floats on the screen (`menu-bar=vertical`) is still at the left.

Try it with Hebrew first: the script is simple, so only the direction can be wrong. Arabic also needs its letters joined, and lines that are higher.

## Apps on other computers

With [Remote Apps](../remote/REMOTE.md), all daemons are here and only the app is there. So a `t` is translated here, into the language of whoever sees it. Only the catalog is there, and the app doesn't have to do
anything for that: it makes the same `+catalog main path=…`. `byo-remote-run` never passes on its `path`, as that would be a folder of this computer. Instead, it reads the files there over SFTP, and adds them to the object as `text-<language>`
(`catalogs.rs`):

- Only for the languages in `region` here, and those that the app has named in a `?text`. If people choose another language, its file is read then.
- If the app makes the object again, it has the texts at once, and files that have changed are read again.
- Until then, the source is shown. A `?text` waits for the files, so its answer is the right one. If the connection is lost, it is the source, and the files are read with the next connection.
- A file can have 4 MB, and all of a catalog 16 MB. Others are left out.

What comes that way is as untrusted as the rest: a catalog is only text, and can't name files or objects.

A session of its own in [Remote Desktop](../../apps/remote-desktop/REMOTE-DESKTOP.md) has its own daemons, and its own language. As the orchestrator there puts texts in their place before its compositor gets them, nothing has to change, and
viewers don't have to know about `t` (`VERSION` of `byo-remote-objects` stays).

Apps that run [on their own](../../platforms/PLATFORMS.md) have this daemon with them, with the language of the platform.

## What apps can't do with objects

- Names of files, text that is copied, and so on: these are [asked for](#asking-for-a-text).
- `name`, `comment` and actions in `app.toml` need translations of their own, which `byo-native entries` writes into `.desktop` files as `Name[pt_BR]`.
- Times and dates: `byo_kit::formats` has English names of months, and `count`, `ago`, `names` and `left` make English sentences. These need messages, which the kit brings along in a catalog.

## Asking for a text

`?text` gives a text right away, for what isn't shown as an object, such as the name of a new file. It goes to a `catalog` of one's own, without a `t`:

```
?text 0 main message="{count} note" plural="{count} notes" arg-count=3
.text 0 text="3 notas" language=pt-BR
```

| Prop of `?text` | |
|---|---|
| `message`, `plural`, `context`, `arg-<name>` | As those of a `t` |
| `language` | In which language, or several with the best first: `"es-MX es"`. Without it, or with `auto`, it is what people have chosen |
| `fallback` | Languages to try next, such as `"es en"` |

| Prop of `.text` | |
|---|---|
| `text` | The text |
| `language` | What it is in. If nobody has translated it, that is the language of the source |
| `direction` | `rtl` if that is written from right to left |
| `error` | `unknown`: there is no such object. `no-message`: nothing was asked for. `unhandled`: the daemon isn't there, so use the source |

- The answer is true for the moment when it was asked. What is shown should be a `t`, as that changes with the language.
- It is found as for a `t`: in the catalogs of the program, and then in the common words. A program without translations makes an empty `+catalog main` to ask for those.
- The source counts as translated, so nothing in `fallback` after that language is ever used.
- Numbers are written as in the language of the text. Only if it is that of the settings, they follow the settings.
- For several texts, send several requests in one batch. The answers come in the same order.
- `?text 0 left` gives the text of a `t`, and takes the same props: `?text 0 left language=ja`, or with another `arg-count`. What is shown stays as it is.
- Programs can only ask their own objects, as `text` is also what types for someone.
- `?translate` of `byo-assistant` is something else: it has a language model translate any text.

## Programs in Rust

Ours don't use `t` objects, but translate in the process, with `tr!` of `byo_kit`, from the same kind of files. So texts can be put together with the numbers, dates and names that a program has anyway, in any prop, and
in what isn't an object, such as the name of a new file. What a `t` is better at, that texts change without the app doing anything, is little work for a program that draws from its state: it draws
again. Both read `.po` files and messages with the same code, `byo_kit::localized`. See [`STRINGS.md`](../../libs/strings/STRINGS.md).

## Characters that several languages share

Chinese, Japanese and Korean use the same characters of Unicode, but write some of them differently, such as 直, 骨 or 令. Which font shows a text is decided by, in this order:

1. `lang` of the `text` or `text-field`, such as `lang=ja`. Whoever knows the language of a text should say it: a book, a dictionary, a message in a mail.
2. What only one language has, such as kana, hangul or bopomofo
3. The language that someone has chosen, or else that of the system

The fonts are in [`fonts.toml`](../../assets/fonts/fonts.toml) for each language: those of `assets/fonts/fetch.sh`, then those of Linux distributions, macOS and Windows, and others with serifs for text that has some. Hong Kong has
its own forms, and gets those of Taiwan if there is no such font. The language also goes to the font itself, as some have several forms in one file, also for Serbian, Bulgarian, Urdu or Romanian.

## Order of the work

1. ✓ `language` and `direction` in `region`. The daemon, with `.po` files, plurals, arguments, and `t` in views
2. ✓ References in the orchestrator, and `?text`, also without a `t`
3. ✓ An example in Brazilian Portuguese, Japanese, Arabic and Hebrew ([`example`](example/example.sh), in 50 lines of bash)
4. ✓ `tr!` for programs in Rust, and `byo-strings`, which finds texts in source code
5. ✓ All of our apps and daemons
6. ✓ Catalogs of remote apps
7. ✓ Layout from right to left
8. Agreement with words

## What is there

Steps 1 to 7. All of our texts are translated into 25 other languages, and CI checks that nothing is missing. `$t(…)` in `byo!`, the macro in Rust, isn’t there yet: use `Prop::refer`.

[The example](example/example.sh) was tried in all of these languages, which were changed while it ran. What that has shown:

- Plurals, gender, numbers, and Latin names in Arabic and Hebrew sentences are right, and so is the layout with `dir-auto`, also of our buttons. Nothing of an older language stays.
- Chinese characters look different in Japanese. Labels with only such characters, such as 削除, don't say which they are, so `appearance` has the `language`, too.
- The text engine has no dictionary for where Japanese and Chinese words end (it says “No segmentation model” in the log), so lines break between any two characters. That is how it is mostly done in Japanese, but ⌥→ in a text field
  doesn't stop at words.
- If the daemon ends, texts are in the language of the source until it is there again.
- The translations were made by a language model with the words of the glossaries, so people who speak these languages should look at them. `byo-translations` is made for that.
