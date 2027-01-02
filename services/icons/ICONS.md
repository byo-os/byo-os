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
| `class` | for the view around it, such as `opacity-50`. `text-white` is the color of [symbols in one color](#symbols-in-one-color) |
| `accent` | in the accent color, if people have chosen one, as in toolbars |
| `icon-theme`, `symbol-theme` | other [themes](#themes) for this one, to show what they look like |
| `app-icon-shape` | another [shape](#shapes) for this one |
| `tile`, `background` | it [looks like that of an app](#icons-that-look-like-those-of-apps), and the color behind it |
| `hidden` | |

## Names

The same name means different things in different sets, so there are prefixes:

| Prefix | What | Example |
|---|---|---|
| `sf:` | names of SF Symbols | `sf:list.bullet.indent` |
| `md:` | names of Material Symbols, those of Android | `md:arrow_back` |
| `fluent:` | names of Segoe Fluent Icons, those of Windows and WinUI | `fluent:ChevronDown` |
| `fd:` | names of freedesktop.org, in the icon theme that people have chosen, or in others | `fd:go-previous` |
| `mime:` | a kind of files. There always is one | `mime:image/png`, `mime:inode/directory;role=music` |
| `app:` | an app: the ID of its `application` object | `app:org_gnome_Calculator` |
| `emoji:` | an emoji | `emoji:🦆` |
| | without a prefix: `fd:`, and then `sf:` | `edit-copy` |

- Symbols that mean a direction, such as `sf:chevron.left`, are mirrored in views from right to left. Put `dir-ltr` around one that is about a place.
- Not every computer has all sets, so give an `fd:` name after an `sf:` one.
- It doesn't matter which of `sf:`, `md:` and `fluent:` a program uses: all work with every theme and on every platform. `libs/symbols` (`byo-symbols`) knows
  which mean the same, from `assets/symbols/material.txt`, `fluent.txt` and `more.txt` (which `more.py` makes), and `spelled_out` adds these: `md:arrow_back` becomes
  `md:arrow_back sf:arrow.left fd:go-previous`. The engine for other platforms does so, too, so that their widgets find one. Both sets can have `.fill` at the
  end if there is an area instead of lines, such as `md:star.fill`. All names that there are, are in `assets/symbols/names`.
- Symbols that only one library has are in a folder inside that of each size: `material/<name>` and `fluent/<name>`.
- `mime:` names next to each other are one: they are looked for in the same theme before the next, because icons
  of files should look alike.
- If there is nothing for any of the names, what is inside is shown, such as
  `+icon i name=sf:foo { +text t content="Foo" }`.
- A folder that is for something says so with the parameter `role` of its type: `home`, `desktop`, `documents`, `downloads`, `pictures`,
  `music`, `videos`, `public`, `templates`, `trash`, `trash-full`, `computer`, `remote` or `drive`. For any other, the theme is asked for
  `folder-<role>`. If it has none, it is an ordinary folder. The parameter is only for icons: cut it off when you look for an app that opens
  a type. All other parameters are ignored, and there can't be a space before one. In a prop, the name needs quotes because of the `=`.
- `file-icon` is for the icon of a file (see [`FILES.md`](../files/FILES.md)).

The symbols are those of Nudge: only the names are those of Apple, the drawings are original. They are in
`symbols/<theme>/<size>/<name>.png` in the data folders, like `~/.local/share`, or `share` next to the folder of our programs, such as
`/usr/share` or `target/share`. `assets/nudge/fetch.sh` gets them, and `./build.sh` links them there. Instead of a size,
the folder can be `symbolic`, for SVG files in one color, or `scalable`, for SVG files in their own colors.

## Apps

`app:org_byo_Notes` is the icon of the `application` object with that name, which also has it as its `icon`. That is always a name, and never a
picture: an app could be on a [tile](#shapes), so whoever wants its icon makes an `icon` object. In Rust, `Page::any_icon` takes both names and pictures
like `$img(…)`, which windows have if their app isn't known.

Some apps have icons that change by themselves, such as Calendar with its day. `byo-widgets` says which with `live-icon` objects, and draws them in
a `widget-view` in the place of the picture, see [`WIDGETS.md`](../widgets/WIDGETS.md#icons-of-apps). An icon with an `icon-theme` of its own is always the usual one.

What these are drawn from is in `app-icon` objects of `byo-apps`. Only `byo-icons` may observe them, and only `byo-apps` may make them (`firewall.toml`):

```
+app-icon app-icon-org_byo_Browser for=org_byo_Browser name=web-browser own="emoji:here+🕸" background=#0b3b66
```

`name` is that from the file of the app, `own` counts more if it is there, and `background` is for tiles. They are drawn by a thread of its own, once for each size that
is needed. Until then, there is only the space, or another size.

### Shapes

Phones have all icons in the same shape. People can have that, too, which is in the `appearance`:

| Prop | Values |
|---|---|
| `app-icon-shape` | `none`, `rounded`, `squircle` or `circle` |
| `app-icon-background` | `auto`, or a color such as `#ffffff` |
| `app-icon-shading` | `on`, or `off` for flat ones. With it, there is light from above, a shadow below the icon, and a thin edge |

- With `auto`, the background is `X-BYO-Icon-Background` from the `.desktop` file of the app, if it says one. Otherwise it is found (`tiles.rs`): a pale one in the main
  color of the icon if that can be seen well on it, or else a strong or dark one. Yellow and orange icons get the blue of the sky, as these would be brown.
- An icon that is a tile already, with one color all around, only gets the other shape. Its own color goes up to the edges, whatever people have chosen.
- Files, folders and symbols never have tiles, nor do windows whose app isn't known.

### Icons that look like those of apps

With `tile`, an `icon` is drawn as if it was that of an app: from the icon theme, also if it is a symbol, and on the tile that people have chosen, with
`background` behind it instead of a color that is found. This is for icons of apps that change, see [`WIDGETS.md`](../widgets/WIDGETS.md#icons-of-apps).
Here, `calendar:17+JUL` is a sheet of a calendar, too: that of the day from the set (`sf:17.calendar`), with the month written into its red bar (`calendar.rs`).

## Themes

People choose icons for two things in the settings, which are in the [`appearance`](../DESKTOP.md) object. Which one counts follows from the name:

| | For | Names | Ours |
|---|---|---|---|
| `icon-theme` | apps, files and folders | `app:`, `mime:`, and `fd:` for those | `Nudge`, `NudgeFlat` |
| `symbol-theme` | what is in toolbars, buttons and sidebars | `sf:`, `md:`, `fluent:`, and `fd:` for actions, such as `fd:edit-copy` | `Nudge`, `NudgeFlat`, `NudgeMonochrome`, `Material` |

- An icon theme can be any that is installed. Whatever it doesn't have is looked for in those that it `Inherits` in its `index.theme`, one icon at
  a time, and then in the usual ones. The theme Nudge has its own order.
- A symbol theme can be any that is installed, too, such as Adwaita or Breeze. All symbols have one color then. These themes don't know `sf:` names,
  so the `fd:` names that come after one count first, and then those that mean the same (`byo-symbols`), each as `<name>-symbolic` or an action.
  Apps in GTK and Qt take the theme of the system for both, unless someone has chosen another one.
- On macOS and iOS, `symbol-theme=System` has the SF Symbols of the system, which that draws for us (`sf_symbols` in `libs/kit`). Apps there use it in the look
  of the platform. None of them are in our files, as Apple only allows them on its own systems. On Windows, it has those of the font `Segoe Fluent Icons`
  (`windows_symbols`), in the same way.
- `symbol-theme=Material` has the Material Symbols of Google, for apps on Android. `assets/symbols/material.txt` says which stand for which names, and
  `make.py` there makes the files.
- Symbols that a theme doesn't have are those of Nudge, in one color if the theme isn't ours.
- If the icon theme isn't ours, and has the action that an `fd:` name means, that is shown. Otherwise it is the symbol that means the same
  (`byo-symbols`).
- `assets/nudge/fetch.sh` gets the flat ones to `assets/nudge/flat`. Our theme Paper recommends `NudgeFlat` and `NudgeMonochrome`, with apps on flat circles.

### Symbols in one color

With `NudgeMonochrome`, symbols have the color of the text around them, also in the selected row of a list or on a colored toolbar.

- They are SVG files in `symbols/NudgeMonochrome/symbolic`. Only their shape counts.
- If there is none by a name, that of Nudge is made flat (`in_one_color` in `libs/kit`): an arrow becomes its shape, and in a clock or a
  sheet of paper, what is light is fainter than what is dark.
- Icons of other themes for one color, which have `symbolic` in their path, get the color of the text as well.
- It is the color `fg`, which is another one inside of what says so with `inside-fg-…`. If an app has its own dark color behind an icon,
  it needs `class="text-white"`, as text does. The accent color doesn't change them.
- Symbols in several colors keep them everywhere, but their blue becomes the color of the text around them where it is hard to see, such as in
  a blue or purple row that is selected. The compositor does that, see `background-image-key` in
  [`THEME.md`](../../system/compositor/THEME.md).
- `?picture`, and programs that draw icons themselves, get a gray that can be seen on dark and light.

## Which there are

`byo-icons` has an object `all` of the type `icons`. Whoever wants to choose among them, such as the
[icon browser](../../apps/icon-browser), asks that:

```
+icons all version=3 theme=Nudge symbol-theme=Nudge
?icons 0 icons:all set=fd
.icons 0 count=4210 themes="Nudge\nhicolor\nAdwaita" path=/proc/88/fd/14
```

The `version` changes if there may be others than before: with the theme, and with the apps that are installed.

| Request | Props | Answer |
|---|---|---|
| `?icons` | `set`: `sf`, `md`, `fluent`, `fd`, `mime` or `app`. Those of `md` and `fluent` are the names that there is a picture for. `inline` for those who can't open files of this computer | `count`, `themes`, and the list as `text`, or in the file `path` if it has more than 64 KB |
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
that nobody shows any more stay there for later. If someone chooses another theme,
all are drawn again.

With `accent`, all colors get the hue of the accent color (`tint.rs`). How light they look stays, so icons have as much
depth as before, and a folder is still lighter than the arrow on it. A gray accent makes them gray. If the accent
is `multicolor`, they keep their own colors. If someone chooses another one, only these icons are drawn again.
