# Fonts

`byo-fonts` knows which fonts there are, and installs and removes those of the user. It has one object, which takes
all requests:

```
+font-library fonts:all version=6f1c0a9d2b7e4f35 folder="/home/ana/.local/share/fonts"
```

`version` is another one whenever fonts were added, removed or changed, by whomever. Whoever shows a list asks again
then, and the compositor looks for the fonts of the system again. The object is there once all fonts have been read,
which takes a moment after logging in.

It also has the [panel](#choosing-one) with which people choose a font.

Any program can use a font by its name, with `font-family`. The requests are only needed to list and change them. See
[`TEXT.md`](../../system/compositor/TEXT.md#fonts) for that, and for showing a file that isn't installed.

## Which there are

```
?fonts 0 fonts:all category=monospace
.fonts 0 count=2 total=2 version=6f1c0a9d2b7e4f35 text="family\tstyles\tweights\t…\nFira Code\t5\t300-700\t…"
```

| Prop | |
|---|---|
| `text` | what someone has typed. The best is the first then, otherwise they are sorted by name |
| `category` | one or more of those below |
| `script` | a code of ISO 15924, such as `Cyrl` |
| `from` | `byo` for ours, `system` or `user` |
| `limit`, `offset` | how many at most: 1000 without this, and never more than 10,000. `total` is how many there are |

Lists are tables. The first line has the names of the columns, the others have one item each, with tabs between the
cells. Look for columns by name, as there can be more of them later. A table is in `text`, or if it has more than
16 KB, in a file with the name `path`, as for the clipboard. Open it at once, as only the last 16 are kept.

| Column | |
|---|---|
| `family` | the name for `font-family` |
| `styles` | how many there are |
| `weights` | such as `400`, or `100-900` |
| `axes` | those of a variable font: `opsz wght` |
| `category` | `sans-serif`, `serif`, `monospace`, `handwriting`, `display`, `symbols` or `emoji` |
| `flags` | `italic`, `variable`, `color`, `disabled` |
| `scripts` | what it can write, such as `Latn Grek Cyrl`. Chinese is `Hans` and `Hant`, Japanese `Jpan` and Korean `Kore` |
| `from` | `byo`, `system` or `user` |
| `added` | when, in seconds since 1970 |
| `path`, `index` | the file of the style that shows best what it looks like, and which one in that file |

Most fonts say what category they are, in one of three places. For others, we look at the letter H: whether it has
feet, and whether it leans to a side.

## About one

`?font` with a `family`, or with the `path` of any file and maybe an `index`, whether it is installed or not:

| Prop | |
|---|---|
| `family`, `category`, `scripts`, `from`, `index` | as above |
| `file` | where the first style is |
| `installed`, `disabled`, `color` | flags. `installed` means that there are the same styles already |
| `glyphs` | how many there are |
| `version`, `designer`, `designer-url`, `maker`, `maker-url`, `copyright`, `license`, `license-url`, `description`, `sample` | what the font says, if it does |
| `axes` | a table with `tag`, `name`, `min`, `max`, `default` and `flags`, which can be `hidden` |
| `text` or `path` | the styles, in a table with `family`, `name`, `weight`, `stretch`, `style`, `variations`, `path`, `index` and `flags` |

Styles of a variable font are those that it has names for. `variations` is for `font-variation-settings`.

`?glyphs`, with the same props, lists the characters: `code`, such as `00E9`, and `name`. Glyphs that no character
stands for, such as ligatures, aren't listed, as text can't have them on their own.

## Choosing one

```
+font-well letters label="Font" family="Fira Code" size=14
!change 0 letters family="Inter" size=14 weight=700 italic style="Bold Italic"

+font-dialog fonts parent=w title="Font of the text" family="Inter"
!close 0 fonts
```

| Type | |
|---|---|
| `font-well` | A control with the name of a family, in that font, and the size. A click on it opens the panel. With `variant=bubble`, it is for toolbars, and with `solid` for those on top of pictures |
| `font-dialog` | The panel, for apps that open it from a menu or a button of their own |
| `font-view` | The same as a view in an app, 276 px wide. With a height in `class`, the lists get what is left |

They have a field to search, categories, the families in their own fonts, their styles, sizes and a line to read. Only the fonts that
one sees are loaded.

Each app has one panel, as with [colors](../pickers/PICKERS.md#the-panel). It stays open while people work in the app, in
front of its window. Another well that is clicked takes it over, and another click on the same one closes it. If a `font-dialog` loses it,
or someone closes it, there is `!close`, and the app destroys the object.

| Prop | |
|---|---|
| `family` | Empty is the font of the system, and `monospace` its font with letters of the same width. If the app says nothing new, what people choose stays |
| `size` | 14 without it |
| `weight`, `italic`, `stretch` | The style. `weight` and `stretch` are numbers, 400 and 100 without it, and `italic` is a flag |
| `category` | Only fonts of these, such as `monospace`. If it is only that, an empty `family` is the monospaced font of the system |
| `sizes` | The usual ones, as in `"10 12 14"`. Others can be typed anyway |
| `parts` | What there is besides the families, of `search`, `style`, `size` and `preview`. Without it, everything |
| `label`, `disabled`, `class` | of a `font-well`. `label` is the title of the panel, too |
| `title`, `parent` | of a `font-dialog`. Without a `parent`, it is the window of the app that was used last |
| `modal` | A flag for a `font-dialog`: it is a sheet of the `parent` with the buttons “Choose” and “Cancel”. Only `!select` counts then. It has to be there from the beginning |

`!input` comes while someone types a size, `!change` with everything else. Both have the `family`, the `size`, and `weight`, `italic` and
`stretch` if it isn't 100, but not what isn't in `parts`. `style` is what the font calls that. If a family doesn't have the
style that was chosen before, it is the closest one.

On other platforms, the panel and the sheet can be [those of the platform](../pickers/PICKERS.md#those-of-the-platform). If `parts` has only one of `style` and `size`, or `category` has others than `monospace`, they are ours.

`.open` and `.focus` are for a `font-well`, and `.focus` for a `font-view`.

In a [settings window](../../libs/kit/src/settings.rs), `Control::Font` is a row with a `font-well`.

The families that people have used last and where the panel was are the same in all apps, and are in
`$XDG_DATA_HOME/byo-os/fonts/chosen.txt`.

## Changing them

| Request | |
|---|---|
| `?install paths="/a.ttf\n/b.otf"` | Copies files into the folder of the user. Answers with `count`, the names of the `families`, and `errors`, with one line for each file that didn't work. If it takes long, there is a [`task`](../DESKTOP.md#tasks) |
| `?remove family=Lato` | Moves its files to the trash |
| `?restore family=Lato` | Brings them back from there, if it was removed since the service has started |
| `?disable family=Lato`, `?enable family=Lato` | Nobody finds a font that is disabled |

If nothing works, the answer has an `error` for people. Only fonts of the user can be removed and disabled. Apps can't
do any of this, except for those with the profile `fonts`, such as [Font Book](../../apps/font-book).

The folder is `~/.local/share/fonts`, or `~/Library/Fonts` on a Mac, so that all other programs have the same fonts.
Those that are disabled are in `~/.local/share/byo-os/fonts/disabled` until they are enabled again, so other
programs don't find them, either.

Fonts of [components](../COMPONENTS.md), such as the one for a theme, are in `~/.local/share/byo/fonts`, or in `/usr/share/byo/fonts` if the system comes with them. They count as ours here, and are removed
where all components are.

Formats are TrueType and OpenType, also with several fonts in one file. Those for websites (WOFF) are refused, as
other programs couldn't use them.

Fonts are made by anyone, and have been used to break into computers. All sizes in them are checked before anything is
read, with limits for each part, and a file is only installed if all fonts in it can be read, and nothing is missing.
What is broken in some other way can still be a problem for other programs.
