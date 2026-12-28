# Icons

`byo-icons` draws icons for everyone. Programs say which one they mean, and don't have to know which themes
there are, read files or keep pictures. It is an ordinary client that claims `icon`:

```
+icon back name="sf:arrow.left fd:go-previous" size=22
```

| Prop | Meaning |
|---|---|
| `name` | names of icons, the best first. The first one that there is counts |
| `size` | in px, 16 if it isn't there. It takes up as much space even without a picture |
| `class` | for the view around it, such as `opacity-50`. `text-white` is the color of [flat symbols](#flat-symbols) |
| `accent` | in the accent color, if people have chosen one, as in toolbars |
| `hidden` | |

## Names

The same name means different things in different sets, so there are prefixes:

| Prefix | What | Example |
|---|---|---|
| `sf:` | names of SF Symbols | `sf:list.bullet.indent` |
| `fd:` | names of freedesktop.org, in the icon theme that people have chosen, or in others | `fd:go-previous` |
| `mime:` | a kind of files, or a folder with a meaning. There always is one | `mime:image/png`, `mime:folder-music` |
| `app:` | an app: the ID of its `application` object | `app:org_gnome_Calculator` |
| `emoji:` | an emoji | `emoji:🦆` |
| | without a prefix: `fd:`, and then `sf:` | `edit-copy` |

- Not every computer has all sets, so give an `fd:` name after an `sf:` one.
- `mime:` names next to each other are one: they are looked for in the same theme before the next, because icons
  of files should look alike.
- If there is nothing for any of the names, what is inside is shown, such as
  `+icon i name=sf:foo { +text t content="Foo" }`.
- `file-icon` is for the icon of a file (see [`FILES.md`](../files/FILES.md)).

The symbols are those of Nudge: only the names are those of Apple, the drawings are original. They are in
`symbols/<theme>/<size>/<name>.png` in the data folders, like `~/.local/share`. `assets/nudge/fetch.sh` gets them. Instead of a size,
the folder can be `symbolic`, for SVG files in one color, or `scalable`, for SVG files in their own colors.

## Themes

Whatever the chosen theme doesn't have is looked for in those that it `Inherits` in its `index.theme`, one icon at a time, and then in
the usual ones. This is the same for `fd:`, `mime:` and `sf:`. The theme Nudge has its own order.

### Flat symbols

With this in the `index.theme` of a theme, symbols have a single color, that of the text around them, also in the selected row of a list
or on a colored toolbar:

```ini
X-BYO-Symbols=one-color
```

- Those of the theme are SVG files in `symbols/<theme>/symbolic`. Only their shape counts.
- If it has none by a name, that of Nudge is made flat (`in_one_color` in `libs/kit`): an arrow becomes its shape, and in a clock or a
  sheet of paper, what is light is fainter than what is dark. So a theme looks right before anyone has drawn anything for it.
- `fd:` names of actions, such as `fd:edit-copy`, are shown as the symbol that means the same (`same_icons` in `libs/kit`), unless
  the theme has one itself.
- Icons of other themes for one color, which have `symbolic` in their path, get the color of the text as well.
- It is the color `fg`, which is another one inside of what says so with `inside-fg-…`. If an app has its own dark color behind an icon,
  it needs `class="text-white"`, as text does. The accent color doesn't change them.
- `?picture`, and programs that draw icons themselves, get a gray that can be seen on dark and light.

Icons of apps, files and folders keep their colors.

### Paper

The theme `paper` in `assets/icons/paper` is for our theme of that name, but can be chosen with any. It has no pictures itself: it has
flat symbols, and gets everything else from `NudgeFlat`, a flat version of the icons of Nudge, and from Nudge where that has nothing. If
`assets/nudge/fetch.sh` has an archive with `NudgeFlat`, it is in `assets/nudge/flat`, as `icons/NudgeFlat` (an ordinary icon theme) and
`symbols/NudgeFlat`.

## Which there are

`byo-icons` has an object `all` of the type `icons`. Whoever wants to choose among them, such as the
[icon browser](../../apps/icon-browser), asks that:

```
+icons all version=3 theme=Nudge
?icons 0 icons:all set=fd
.icons 0 count=4210 themes="Nudge\nhicolor\nAdwaita" path=/proc/88/fd/14
```

The `version` changes if there may be others than before: with the theme, and with the apps that are installed.

| Request | Props | Answer |
|---|---|---|
| `?icons` | `set`: `sf`, `fd`, `mime` or `app`. `inline` for those who can't open files of this computer | `count`, `themes`, and the list as `text`, or in the file `path` if it has more than 64 KB |
| `?icon` | `name`, as in the prop of an `icon` | where the first one that there is comes from: `name` and `file`. `found` is what the file is called, which can be the start of the name only, and `theme` where it is. `files` has all by that name, one per line: the size and theme, a tab and the path. For symbols, `same` are other names for the same picture |
| `?picture` | `name`, `size` in pixels (256, up to 1024), and `accent` | a PNG in the file `path`, or in base64 as `data` with `inline`. `width` and `height` are how large it really is, as pictures aren't made larger |

The list has a line for each icon, sorted by name, with tabs between its name without the prefix, what it is for, and the
themes that have it:

```
edit-copy	actions	0 2
folder	places	0 1 2
```

- What it is for is the name of the folder that it is in, such as `actions` or `status`. There can be several, or none for
  symbols and apps. For kinds of files, it is the part before the slash.
- Themes are numbers of lines in `themes`, from 0. These are looked in one after the other, and those that have nothing
  aren't there. If the theme of the object isn't the first one of an icon, that has to be taken from another.
- Emoji are those of Unicode, and not in any list.
- Open a `path` at once. The daemon only has the file open for 5 seconds.
- If it doesn't work, there is an `error`: `no-such-set`, `no-such-icon` or `failed`. The icons of apps are images of
  `byo-apps`, so there is no `?picture` of them.

## How it works

Each picture is sent to the compositor once, twice as large as it is shown, however many programs have it. It is
made smaller with a sharp filter (Lanczos), and small ones get more contrast at their lines (`Picture::shrink` in `libs/kit`). Some
that nobody shows any more stay there for later. If someone chooses another theme (`icon-theme` of
[`appearance`](../DESKTOP.md)), all are drawn again.

With `accent`, all colors get the hue of the accent color (`tint.rs`). How light they look stays, so icons have as much
depth as before, and a folder is still lighter than the arrow on it. A gray accent makes them gray. If the accent
is `multicolor`, they keep their own colors. If someone chooses another one, only these icons are drawn again.
