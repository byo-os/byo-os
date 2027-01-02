# Settings

`byo-settings` keeps what people have chosen, and tells everyone when it changes. It works much
like `defaults` on a Mac: every setting has a **domain** and a **key**, any program can have its
own domains, and there is a command to look at them and change them. Programs can also ask to be
told about single settings.

## Files

Each domain is a TOML file:

```toml
# ~/.config/byo-os/settings/appearance.toml
color-scheme = "light"
accent = "#ec4899"   # as pink as it gets
```

They can be edited by hand, which counts at once. When a program changes something, only that
value is different afterwards: comments, order and spaces stay. A file with a mistake in it
changes nothing until it is fixed.

If a file doesn't have a key, the next of these places counts:

1. `$XDG_CONFIG_HOME/byo-os/settings/`, or `~/.config/…`. Only this one is ever written to.
2. `/etc/byo-os/settings/`, for whoever runs the machine
3. `byo-os/settings/` in each of `$XDG_DATA_DIRS`, for whoever makes the system
4. the same places again, for the same key in the domain `global`
5. what `byo-settings` has built in

Domains and keys have letters, digits, `-`, `_` and `.`. Values are texts, numbers, booleans and
lists of texts. Anything else in a file is given to programs as it is written there.

## The command

```sh
byo-settings read appearance                    # all of a domain
byo-settings read appearance accent
byo-settings write appearance color-scheme light
byo-settings write notes recent -list a.txt b.txt
byo-settings write notes window -toml '{ width = 400 }'
byo-settings delete appearance accent           # as it was by default
byo-settings domains
```

The type of a value is that which it had before, or else `write` finds out what it looks like.
`-string`, `-number`, `-bool` and `-list` say it, and `-toml` is for all else, such as tables and dates. It works without BYO/OS running, too.

## For programs

Who wants to know a setting makes a `setting` object for it, and is told what it is at once, and
then each time that it changes:

```
→ +setting size domain=org.notes key=font-size default=14
← !change 0 size value=14 unset
← !change 1 size value=18 type=number
→ .set size value=20
→ .unset size
```

| Prop      | Meaning                                                         |
|-----------|-----------------------------------------------------------------|
| `domain`  | Which one, or else that with the name of the program            |
| `key`     | Which setting in it                                             |
| `default` | What to say if nobody has chosen anything. It isn't written anywhere |

`!change` has the `value`, and its `type`: `string`, `number`, `bool` or `list`, which has an
entry in each line. It is `toml` for tables, dates and so on, which `value` has as they are written in a file. With `unset`, nobody has chosen it, and `value` is what is built in,
or else the `default`, if any.

`.set` changes it. `type` is optional, as for the command. Whoever sends it isn't told about it
again, but all others are. If it can't be written, or isn't of that type, `!change` says what it
is instead.

`allowed` in the domains `dictation` and `writing-tools` says who may get what people say or write. Only the daemon that asks them can add
something to it. Others can only remove it.

### Whole domains

A program that shows or changes all that there is, such as `byo-config-editor`, asks the object
`settings:all`. For each domain there is another one, whose `version` changes with everything in it:

```
+settings settings:all
+settings-domain settings:domain-3 name=dock version=4 path="/home/ana/.config/byo-os/settings/dock.toml" own
?read 0 settings:all domain=dock
.read 0 own="size = 64\n" base="size = 48\nwheel = 3\n" global=wheel
```

- `own` is the text of the person's file, which there may not be yet. The flag `own` says so, too.
- `base` is what counts without that, also in TOML. The keys in `global`, one per line, are only there because
  they are in the domain `global`.
- `mistake` says what is wrong with the file. `own` is what was in it before then, and it can't be changed.

```
?edit 0 settings:all domain=dock key=size value="64"
?edit 1 settings:all domain=dock key="edge.gap" value="[1, 2]"
?edit 2 settings:all domain=dock key=size to=width
?edit 3 settings:all domain=dock key=width
?edit 4 settings:all domain=dock text="size = 48\n" was="size = 64\n"
.edit 4 before="size = 64\n" after="size = 48\n"
```

- `key` and `value` are as in a TOML file. So a dot goes into a table, and a key that has one itself is in quotes.
- `to` gives the key another name, without the tables that it is in. With neither, it is removed.
- `text` is for the whole file. If it is empty, there is no file any more. With `was`, it is only changed if
  that is what was in it, and the `error` is `changed` otherwise. So one can undo something without losing what
  others have done since.
- If it doesn't work, there is an `error`, and nothing is different.

## What everyone needs

Some domains are also ordinary objects that anyone can observe, with a prop for each key:

| Domain       | Object                        | Keys                                       |
|--------------|-------------------------------|--------------------------------------------|
| `appearance` | `appearance settings:look`    | see [Appearance](../DESKTOP.md#appearance) |
| `keys`       | `key-bindings settings:keys`  | `style`, `text-editing` and `keyboard-navigation`, see below |
| `region`     | `region settings:region`      | `country`, `clock`, `date`, `first-day`, `temperature`, `units` and `language`, see below. It is always there |
| `display`    | `display-settings settings:display` | `scale` and `rendering`, see [`SCALE.md`](../../system/compositor/SCALE.md), `renderer` and `colors`, see [`SOFTWARE.md`](../../system/compositor/SOFTWARE.md#while-it-runs), `pixel-size`, see [`SCALE.md`](../../system/compositor/SCALE.md#larger-pixels), and `hdr`, see [`COLOR.md`](../../system/compositor/COLOR.md). It is only there if one of them is set |
|              | `screen-settings settings:screen-<name>` | One for each entry of the list `screens`, such as `dp-1 x=0 y=0 scale=1.5 main` or `dsi-1 device=desktop`, and for each other screen that is a phone, see [`SCREENS.md`](../../system/compositor/SCREENS.md). `.turn` changes its [`orientation`](../../system/compositor/SCREENS.md#orientation) |

`.set settings:look color-scheme=light ~contrast` changes them: `~` goes back to the default.
Booleans are flags, which aren't there if they are `false`.

If our apps run on their own in another system, `color-scheme` and `accent` are what that has, as long as nobody has chosen something else here (see [`WIDGETS.md`](../../platforms/WIDGETS.md)).
A theme has its own accent color.

The domain `region` has `locale`, `clock` (`12` or `24`), `date` (`day-first` or `month-first`), `short-date` (what the last day of 2026 looks like, such as
`31.12.2026` or `2026-12-31`), `first-day`, `temperature` (`c` or `f`), `units` (`metric`, `us` or `uk`), `currency` (such as `BRL`), `numbers` (an example, such as
`1.234,5` or `1 234.5`) and `digits` (`native` for those of the language, such as ٣ or ३, or `latin`). What isn't set there is as in the country of `locale`, or as the system says. The object has the result, so
nobody else has to know what is usual where. In Rust, call `byo_kit::formats::observe(&out)`, write times with
`formats::time(&time, "%-d %B %Y at %H:%M")`, numbers with `formats::number` and money with `formats::money`, and draw again if `formats::is_new(&commands)`. The clock in the menu bar has
`clock-weekday`, `clock-date` and `clock-seconds` in the domain `panel`.

`language` there is a list, with the best first: `byo-settings write region language "pt-BR en"`. Without it, it is that of the system. Apps that use
[`t`](../localization/LOCALIZATION.md) change at once. If the first one is written from right to left, `appearance` has `direction=rtl`, and `direction=vertical` for Mongolian in its own script (`mn-Mong`).
The latter is a beta, so `vertical` in `region` can be `never`, or `vertical-rl` (as in Japanese books), `vertical-lr` (as in Mongolian) or `always` (what suits the language), to have it with any language. The
`appearance` says which one it is with `writing`.

Each text that the first language doesn't have is taken from the next one, until one is English. A language that isn't complete yet (`byo_kit::language::BETA`) gets one by itself, unless the list says
which: `mn-Mong` is followed by Cyrillic Mongolian (`mn`) in Mongolia, and by Simplified Chinese otherwise. `mn-Mong-MN` and `mn-Mong-CN` say that without the region. In Settings, that is
*Missing texts*.

The logo at the start of the menu bar has the color of text. `byo-settings write panel logo color`
gives it its own colors. `windows` has the
[buttons and the bar](../windows/WINDOWS.md#our-buttons-on-your-content) of windows.

`live-icons` in the domain `widgets` says whether [icons of apps](../widgets/WIDGETS.md#icons-of-apps) may change by themselves, `true` or `false`.

`badges` in the domain `apps` says whether icons of apps have [badges](../apps/APPS.md#badges), and `without-badge` is a list of apps that have none.

`enabled` in the domain `background` says whether apps are woken [in the background](../background/BACKGROUND.md), and `without` is a list of apps that aren't.

The domain `launcher` is about the [menu with all apps](../../apps/launcher/ALL-APPS.md): `style`, `view`, `pinned` and `on-desktop`.

These are about [phones](../PHONES.md) and touchscreens:

| Domain, key | |
|---|---|
| `appearance device` | `auto`, `desktop` or `phone`, for the main screen. It counts more than `device` in the list `screens` of the domain `display`, which the others have. The `appearance` object only has `device=phone`, or nothing |
| `home pages` | the apps on the [home screen](../../apps/launcher/HOME.md), a list with a line for each page. `byo-settings delete home pages` goes back to how it was at first |
| `home dock-size` | how many of the apps kept in the dock are there, `0` to `4` |
| `sidebars navigation-tabs` | where apps show their sidebar on a phone: `tabs` or `pages`, and `org.example.App=tabs` for single apps, with spaces between them |
| `keyboard show` | when the [keyboard on the screen](../keyboard/KEYBOARD.md) is there: `auto`, `always`, `pinned` or `never` |
| `keyboard layouts` | `auto`, or those that people want, such as `en de+dvorak` |
| `keyboard size` | `small`, `normal` or `large` |
| `keyboard capitals`, `full-stops`, `previews` | whether sentences begin with a capital letter, two spaces make a full stop, and letters are shown above the finger |
| `keyboard panel` | whether the [keyboard on a desktop](../keyboard/KEYBOARD.md#on-a-desktop) is shown, `true` or `false` |
| `keyboard panel-width`, `function-keys` | how wide that is in pixels, and whether it has F1 and so on |
| others in `keyboard` | words, keys, where it is and so on, see [`KEYBOARD.md`](../keyboard/KEYBOARD.md) |

## Themes

`byo-settings write appearance theme cupertino-classic` has everything look different. A theme is a TOML file in `byo-os/themes` of the
data folders. How to write one is in [`THEMES.md`](../../assets/themes/THEMES.md). `byo-settings` reads them, watches the
files, and makes these objects:

```
+desktop-theme settings:theme-cupertino-classic theme=cupertino-classic name="Cupertino Classic" schemes=light surface="#dddddd" accent="#5c5cb8" …
+skin settings:skin-button name=button class="bg-control edge-raised"
+palette settings:palette-light color-scheme=light surface="#dddddd" control-radius=4 …
+appearance settings:look theme=cupertino-classic color-scheme=light titlebars=always window-buttons=split …
```

- There is a `desktop-theme` for each file, for those who let people choose one. `schemes` is `light`, `dark` or `light dark`, and it
  has some of the colors, to draw a small picture with, and what it says about the settings that people have themselves, too: `window-buttons`, `scroll-bars`, `scroll-bar-side`, `overscroll`,
  `titlebars`, `toolbar-look`, `window-animation`, `window-drag`, `window-zoom`, `sheet-look`, `menu-bar`, `menu-bar-style`, `panel-look`, `dock-look`, `launcher-look`, `dock-side`, `desktop-look` and `app-accents`. `accents` has a line for each accent
  color, such as `lake #004c66 Lake`, and `.set settings:look theme-accent=lake` chooses one. `mistakes` has a line for each thing in the file that doesn't count.
  `preview` is the path of a [picture](../../assets/themes/THEMES.md#preview) of it, and `preview-version` is different when that has changed.
  `wallpaper` is the path of its own wallpaper, if it has one.
- `settings:standard` is a `desktop-theme`, too, but with the flag `standard`, and without `theme`: it only has pictures of our own look,
  `preview` and, for the dark, `preview-dark`. It isn't there without them.
- `colors` has a line for each [combination of colors](../../assets/themes/THEMES.md#colors) of a theme: its ID, 14 colors (`face text window window-text title
  title-end title-text inactive-title inactive-title-end inactive-title-text selection selected-text desktop tooltip`), and its name. Those that people have saved
  have the IDs `saved:0` and so on, and are the lines of `saved-colors`. `colors-now` is the ID of the one that counts, or `custom`, and `colors-shown` has its 14 colors.
  `.set settings:look colors-redmond-classic=brick` chooses one, and `colors-redmond-classic="face=#d5ccbb title=#008080"` is one's own. These keys aren't
  in the `appearance` object.
- `skin` and `palette` are only there with a theme. The compositor observes them.
- `appearance` has what the theme says about title bars and so on, unless the domain `appearance` has these keys itself. There,
  `""` and `usual` are the same as nothing. Its
  `color-scheme` and `accent` are those of the theme, if that has only one scheme, or an accent color. What someone has chosen
  stays in the file, and counts again without the theme.
- Without a theme, or if there is no such file, nothing of this is there.

Nobody else can make a `skin`, `palette` or `desktop-theme`, see [`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).

### Accent colors

`accent` and `theme-accent` say which color everything has. Without one (`multicolor`, and no `theme-accent`), it is the usual one, and
icons have their own, and apps too if the theme or someone wants that. Two keys of the domain `appearance` can say something else. `auto` is what they are without anyone having changed them:

| Key           | `auto`                                       | Otherwise                                        |
|---------------|----------------------------------------------|--------------------------------------------------|
| `app-accents` | `off`, or what the theme recommends          | `multicolor` (`on` until someone chooses an accent color), `on` or `off` |
| `icon-colors` | `own` until then, and `accent` with a color  | `own` for a green theme with colorful icons, for example, or `accent` |

The app Settings has the choice of a color, “Colorful toolbar icons” if there is one, and “App accent colors” if there is none. Other combinations are for the
config editor. The `appearance` object has what follows from all this, so nobody else has to know about `auto`. With `app-accents`, there is
also a `palette` for each accent color of the theme, with the color in `for-accent`.

### Another theme

Themes say what everything looks like, but also how things work, such as whether there is a dock or a taskbar. Nobody wants the
menus somewhere else only because they like other colors. So the app Settings (`apps/preferences/src/matching.rs`) never lets
that change by itself:

- For each of the settings above, it shows what counts now. There is no value for “as the theme says”.
- Dialogs, title bars, scroll bars, window animations, how windows are moved, icons and accent colors of apps (`sheet-look`, `titlebars`, `toolbar-look`, `scroll-bars`,
  `window-animation`, `window-drag`, `icon-theme`, `symbol-theme`, `app-icon-shape`, `app-icon-shading` and `app-accents`) belong to the look. They
  change with the theme, unless someone has chosen something themselves.
- For the others, when someone chooses another theme, it writes what would be different into the domain `appearance`, in the same `.set` as the
  theme, so nobody sees anything else in between: `.set settings:look theme=redmond-classic dock-look=dock menu-bar=global`.
- When they are done, it asks once, if the theme recommends something else than what counts, with a small
  picture of the desktop for both answers. These are drawn (`mini.rs`), so they have the colors and settings that there are now. What a theme doesn't say, it
  recommends as it is without one. “Match Theme” removes these keys again, “Customize…” shows all of them in one sheet, in
  groups (`GROUPS` in `matching.rs`) that people match at once or open, and
  “Keep Current Settings” leaves everything as it is. So does closing Settings without an answer.
- `position` and `style` in the domain `dock` count more than `dock-side` and `dock-look`, and `style` in `launcher` more than `launcher-look`. Matching removes them, too.
- A wallpaper that people have chosen stays, and nothing is asked about it. The one that a theme brings goes with it.

What isn't in the file follows the theme. That is how it is before anyone has chosen anything, and for all that matches. So
`byo-settings write appearance theme cupertino-classic`, or changing the file, also changes these settings at once, except for
those that someone has chosen or kept. To have them all as the theme says, delete the keys: `byo-settings delete appearance dock-look`.

### Undoing

Settings can undo what people change there, also several steps (`apps/preferences/src/undo.rs`). It remembers what was in the file before,
and what is in it since then. If that is something else now, because another program or person has changed it, the step is
dropped. Nothing of this is saved. `byo-config-editor` has its own, with `was`.

## Settings of apps

`byo_kit::settings` makes a window for them out of a list of keys, defaults, labels and controls. It asks for the settings, and
says which one has changed. An app shows it with “Settings…” (Ctrl+,) in its first menu, and with the argument `--settings`.

- They are always called settings, not options or preferences. The title of the window is “Notes Settings”.
- It is an ordinary window, next to the others, and not a sheet or modal. There is only one: showing it again brings it to the front.
- What someone changes counts at once, so there is no OK, Cancel or Done. If it can't, such as the rules of a game that has begun, the
  window says when it does.
- It stays if one of several windows is closed, and is closed with the last one. An app that was only started for its settings ends
  with them.

If the `.desktop` file has an action with the name `settings`, it is in the menu of the app as well, and “Apps” in the settings of the
system has a button for it. A running app gets it as `!action main name=settings`.

`byo-config-editor` knows what the keys of our own programs mean from `apps/config-editor/src/known.rs`, so new ones belong there, too.

## Keys as on a Mac, or not

With `style = "mac"`, which is the default, ⌘ (the Super or Windows key) does what Control does on
a PC. `style = "pc"` leaves everything as it is there.

| Keys              | With `mac`                                                      |
|-------------------|-----------------------------------------------------------------|
| ⌘C, ⌘V, ⌘Z, ⌘S …  | Copy, paste, undo, save …                                       |
| ⌘← and ⌘→, ⌘↑ and ⌘↓ | To the start and end of the line, and of the text            |
| ⌥← and ⌥→, ⌥⌫     | By words                                                        |
| ⌘[ and ⌘]         | Back and forward                                                |
| ⌘Tab, ⌘Q, ⌘H, ⌘M, ⌃⌘F | [Windows](../windows/WINDOWS.md#keys)                       |
| ⌘Space            | Search. With `pc`, ⌘ alone does it as well                      |

Programs for BYO/OS get the keys as they are, with `mod-meta`, and should treat it like
`mod-ctrl`. Those for Wayland and X11 don't know anything about that, so
[`byo-wayland`](../wayland/WAYLAND.md) gives them the keys that they expect instead: Ctrl+C for
⌘C, or Home for ⌘←. In terminals, ⌘C is Ctrl+Shift+C. Control itself stays what it is, so Ctrl+C
works, too.

Menus say `shortcut="Ctrl+Shift+N"`, as always. Whoever draws them shows ⇧⌘N.

`text-editing` is `standard`, `emacs` or `vim`. See
[`INPUT.md`](../../system/compositor/INPUT.md#which-keys).

With `keyboard-navigation = true`, Tab also goes to buttons, switches and other controls, and not only to text
fields, lists and so on. Without it, that depends on the style: it is off with `mac`, and on with `pc`. The object
always says how it is, so it has the flag, or it is off. ⌃F7 switches it. What controls do with keys is in
[`CONTROLS.md`](../controls/CONTROLS.md#keys), and how Tab finds them in
[`INPUT.md`](../../system/compositor/INPUT.md#controls).

## Open

- The styles of keyboard shortcuts are still `mac` and `pc`, in the setting `keys/style`, in `style` of `key-bindings` and in `keys` of `app.toml`. They should be named after
  towns as well, `cupertino` and `redmond`, like the themes, the `lettering` of controllers and what Settings already shows. This waits until other large changes are on main, as it
  touches many files. Settings that people have saved with the old words have to go on working.
