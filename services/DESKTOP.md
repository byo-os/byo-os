# What programs tell the desktop

Notifications, tray icons, menus, what is playing and what everything should look like are
ordinary objects. Whoever has something to tell makes one, as with the
[clipboard](../system/compositor/CLIPBOARD.md). A panel, notification center or anything else
that shows them is a program that observes them. Neither has to know about the other, and
there can be several of each.

`byo-panel` and `byo-launcher` are ones that come with the system.

`byo-dbus` makes the same objects for programs that use D-Bus, see
[`DBUS.md`](dbus/DBUS.md). So a panel shows both alike, and programs for BYO/OS need no D-Bus.

What is here applies to all of them:

- The objects are at the top level, and nothing in them is drawn by the compositor.
- What people do with an object comes to its owner as an event, with a `seat` if there is
  one. The owner decides what happens, and answers with `!ack` as usual. So it is the owner
  that destroys an object after `!close`, for example.
- Images are `$img(…)` or `$buf(…)`. Observers can use them in their own views as they are. They only work in props that are called `icon`, `icons` or `image`, or
  end in that, such as `action-icon`. Anywhere else, they are text.
- Observers should be able to deal with props and values that they don't know.
- When an owner ends, its objects are gone.

| Types                         | For                                     | D-Bus               |
|-------------------------------|-----------------------------------------|---------------------|
| `notification`, `action`      | [Notifications](#notifications)         | `org.freedesktop.Notifications` |
| `task`                        | [What takes long](#tasks)               | `org.kde.JobViewServerV2`, `com.canonical.Unity.LauncherEntry` |
| `tray-item`                   | [Tray icons](#tray-icons)               | `StatusNotifierItem` |
| `tray-entry`, `dock-entry`    | [Which icons there are, and their order](#which-icons-there-are-and-their-order) |  |
| `status-area`                 | [The end of a taskbar](#the-end-of-a-taskbar), for the clock and icons |  |
| `menu`, `menu-item`           | [Menus](#menus), and [menu bars](#menu-bars) | `com.canonical.dbusmenu`, `org.gtk.Menus` |
| `commands`, `command`         | [What the active app can do](../apps/commands/COMMANDS.md) |                     |
| `app-actions`                 | [What apps can do](dbus/DBUS.md#menu-bars), and [what has the focus](#edit-and-window) | `org.gtk.Actions` |
| `appearance`                  | [Dark mode and so on](#appearance)      | `portal.Settings`   |
| `display`                     | [How large the display is](../system/compositor/SCALE.md#what-programs-hear), in its own pixels |     |
| `media-player`                | [What is playing](#media-players)       | MPRIS               |
| `file-dialog`                 | [Choosing files](#file-dialogs)         | `portal.FileChooser` |
| `popup`                       | [Menus that open somewhere](popups/POPUPS.md) |               |
| `application`                 | [Installed apps](apps/APPS.md)          | `*.desktop` files   |
| `app`                         | [An app that runs](apps/APPS.md#an-app-that-runs-only-once) | `org.freedesktop.Application`, by `app-bus` |
| `window-info`                 | [Open windows](windows/WINDOWS.md#panels) | `wlr-foreign-toplevel` for Wayland |
| `window-manager`              | [Showing all windows, or the desktop](windows/WINDOWS.md) |                 |
| `dock-place`                  | [Where minimized windows go](windows/WINDOWS.md) |                     |
| `desktop-picture`             | On a phone, the wallpaper: `names=light` or `dark` says which text can be read on it, and `screen` which phone it is about, if that isn't the main screen |  |
| `screen-recording`            | [Recording the screen](capture/CAPTURE.md) |                      |
| `camera-use`                  | A camera is on: `camera` is its name, and `app-id` says who uses it. Whoever turns one on has to make this for as long as it is on. The panel shows a green dot then |  |

There is no type for these, as they exist already:

- `?screenshot` for [pictures of the screen](../system/compositor/BUFFERS.md#screenshots)
- The prop `keep-awake` of a view, and `?idle`, for
  [when nobody is there](../system/compositor/INPUT.md)

## Notifications

```
+notification mail app="Mail" icon="$img(1)" summary="Ana" body="Lunch?" timeout=5000 default {
  +action mail-reply label="Reply"
  +action mail-delete label="Delete"
}
```

| Prop       | Meaning                                                               |
|------------|-----------------------------------------------------------------------|
| `summary`  | The title, a single line                                              |
| `body`     | The rest, as plain text that can have several lines                   |
| `app`      | The name of the program for people, and `app-id` that for programs    |
| `icon`     | That of the program or of the kind of message                         |
| `image`    | What it is about, such as a photo of whoever has written              |
| `urgency`  | `low`, `normal` or `critical`                                         |
| `timeout`  | For how long to show it, in milliseconds. 0 is until someone closes it. Without it, that is up to whoever shows it |
| `progress` | 0 to 100, for something that is going on                              |
| `category` | Such as `email.arrived` or `device.added`                             |
| `transient`| It isn't worth keeping in a list of old ones                          |
| `default`  | Something happens if one clicks on it                                 |
| `ui`       | What it draws itself below the text, see [`WIDGETS.md`](widgets/WIDGETS.md#live-activities) |

To change it, change the object. Those who show it should show it anew then only if it was
replaced with `+`.

```
!activate 0 mail                   someone has clicked on it
!activate 1 mail-reply             or on an action
!close 0 mail reason=dismissed     it isn't shown any more: dismissed or expired
```

It is shown on the screen that someone uses. Whoever shows it says when its time is over, because it knows whether someone is just
looking at it. `!activate` has [`from`](windows/WINDOWS.md#what-was-pressed), or a [`token`](windows/WINDOWS.md#tokens) if the owner is an app, so that
its window comes out of the notification. The same goes for tasks and tray icons. The owner destroys the object then. After `!activate`, it does that, too,
unless the notification is still of use.

With the setting `do-not-disturb` in the domain `panel`, `byo-panel` doesn't show them by themselves, nor tasks that are done, but
only in their list. Those that are `critical` always are shown. Which apps may have notifications is one of the
[permissions](../system/orchestrator/PERMISSIONS.md).

## Tasks

Copying files, downloads, builds, training a model, printing: whatever takes long is a `task`.
The panel shows them all in one place, with how long each still takes and buttons to pause and end
it. The dock shows how far an app is.

```
+task job1 title="Copying 12 files" status="To “Documents”" done=120000 total=900000 unit=bytes
  app-id=byo-explorer can="pause cancel"
@task job1 done=340000
-task job1
```

| Prop        | Meaning                                                              |
|-------------|----------------------------------------------------------------------|
| `title`     | What is being done. Without it, the name of the app is shown         |
| `status`    | More about it, such as what it is at now, or what went wrong         |
| `done`, `total`, `unit` | How far it is. With `unit=bytes`, they are shown as sizes, with how fast it is; any other unit is shown as it is, such as `files` or `epochs` |
| `progress`  | Or only that, in percent. Without either, nobody knows how long it takes |
| `eta`       | How many seconds it still takes, if the program knows it better than whoever shows it, who can only see how fast it was |
| `state`     | `running`, `paused`, `waiting`, `failed` or `done`                   |
| `can`       | What can be done with it: `pause`, `cancel`                          |
| `app-id`    | The app that it is of                                                |
| `icon`      | Names for [`byo-icons`](icons/ICONS.md), if there is no such app     |
| `default`   | A flag: something happens if someone clicks it                       |
| `ui`, `ui-leading`, `ui-trailing`, `ui-minimal` | What it draws itself, in its row and in the bar, see [Live activities](widgets/WIDGETS.md#live-activities) |

| Event                | Meaning                                                     |
|----------------------|-------------------------------------------------------------|
| `!pause`, `!resume`  | The owner does that, and then changes `state`               |
| `!cancel`            | It should end. The owner destroys it once it has            |
| `!activate`          | Show what it is about                                       |
| `!close`             | It is `done` or `failed`, and someone has seen that         |

- One that is over soon shouldn't be a task at all: wait for a moment before making it.
- If it took so long that nobody looks at it any more, the owner can set `state=done` instead of
  destroying it. It is shown for a few seconds then, and gets `!close`. One that is `failed` stays
  until someone has seen it.
- Programs in a [terminal](../system/compositor/TERMINAL.md) that say how far they are with
  `ESC ] 9 ; 4 ; 1 ; percent ST` have a task by themselves, as cargo does. So can any script:
  `printf '\e]9;4;1;40\e\\'`, and `printf '\e]9;4;0\e\\'` at the end.

## Tray icons

A program that runs without a window, or has something to say about its state:

```
+tray-item sync app-id=cloud title="Cloud" icon="$img(1)" status=active tooltip="Up to date" has-menu
```

- `icon` has names of an [icon](icons/ICONS.md), such as `sf:doc.on.clipboard`, or is a picture, such as `$img(1)`. One with a name looks as
  people have chosen in the settings.
- `status` is `passive` if it can be hidden, `active`, or `attention`.
- `ui` is drawn instead of the icon, and can be wider, see [`WIDGETS.md`](widgets/WIDGETS.md#live-activities).
- `empty` says that there is nothing in it, such as in the clipboard. It can still be clicked, and says so then.
- `menu-only` means that a click opens the menu, too.

```
!activate 0 sync                   a click
!activate-secondary 0 sync         with the middle button
!scroll 0 sync delta-y=1           one step of a wheel, down
!open-menu 0 sync                  with the right button
!close-menu 0 sync
```

After `!open-menu`, the owner puts a `menu` into it, and takes it away after `!close-menu`.
It should do the same if there is only a menu to show after `!activate`.

### Which icons there are, and their order

People choose for each icon in the menu bar whether to show it, when it is needed, or never. One that is shown although it is
`empty` or `passive` is fainter. The clipboard, tasks and notifications are always shown by default, spaces only if there are
several. What the computer doesn't have, such as a battery, isn't there at all. The icons that say that something is recorded
always are, next to the clock.

`byo-panel` has an object for each, also for hidden ones, and Settings makes its list of them:

```
+tray-entry entry-0 name=org.byo.Clipboard label="Clipboard" icon="sf:doc.on.clipboard fd:edit-paste" order=0
  mode=show usual=show modes="show needed hide"
+tray-entry entry-5 name=battery label="Battery" order=5 mode=needed usual=show modes="show needed hide" of=controls
```

- `name` is the `app-id` of a `tray-item`, or its `title`. A program that has neither of them always the same can't be hidden
  for good.
- `icon` has names of an [icon](icons/ICONS.md), or a picture.
- `of` is for a part of another one, which has no place of its own.

What is chosen is in the domain `panel`: `tray-icons` is a list with `name=show`, `name=needed` or `name=hide`, and
`tray-order` a list of names, from the left to the right. Names of programs that don't run stay in it.

Icons can be dragged to another place. If there isn't enough space next to the menus, those on the left go behind an arrow, which
opens them in a card. Icons can be dragged out of there, too, and then others go in.

The dock, which can also be a [taskbar](../apps/launcher/TASKBAR.md), is alike: apps and folders can be dragged, and one that only runs is kept if it is dropped among those that are. The
apps are in the list `apps` of the domain `dock`, and `dock-entry` objects have the `name`, `label` and `order` of each.

### The end of a taskbar

With `panel-look=taskbar`, `byo-panel` isn't at the top of the screen. Its icons and the clock are at the end of the taskbar, which may be of
another program. That one says where:

```
+status-area status view=status-place side=bottom x=0 y=1050 width=1920 height=30
```

- `view` is a view at the end of the taskbar that is as wide as what is in it, or as high if the taskbar is a column. The panel puts its own view
  there, with `@view launcher:status-place { … }`. The taskbar hears how large that is with `!resize`, and its buttons end before it.
- `side`, `x`, `y`, `width` and `height` are where the taskbar is on its screen, and `screen` says which one that is if there are several.
  What the panel opens is next to the taskbar.
- `hidden` says that the taskbar is out of the way now.
- `pressed` is another number each time that something else in the taskbar is pressed while something of the panel is open, which closes then.

The panel sends `.hold launcher:status on=true` when something of it opens, and `on=false` when nothing is open any more. Until then the taskbar doesn't
hide. If the object goes, the panel is at the top right, as with `panel-look=corner`. Apps can't make a `status-area`.

## Menus

```
@tray-item sync {
  +menu sync-menu {
    +menu-item sync-now label="Sync now"
    +menu-item sync-auto label="Automatically" type=checkbox checked
    +menu-item sync-line type=separator
    +menu-item sync-more label="More" { +menu-item sync-quit label="Quit" shortcut="Ctrl+Q" }
  }
}
```

- `type` is `separator`, `checkbox` or `radio`, the latter two with `checked` if they are.
- One can press where a menu opens, move to an item, and release there, or click both.
- An item with the flag `alternate` is only there while someone holds Alt or ⌥, in the place of the
  one before it: “Delete Immediately” for “Move to Trash”. With `alternate=more`, it is there as well.
- `disabled` ones are shown, but can't be chosen.
- `icon` and `shortcut` are only there to be shown. An `icon` is a picture such as `$img(3)`, or names as for an
  [`icon`](icons/ICONS.md).
- `detail` is a second text at the end, which tells apart what has the same `label`, such as the address of someone.
- Items in an item are a submenu. If it should be filled only once it is opened, it is empty
  and has the flag `submenu`, and gets `!open-menu` as well.

`!activate` says that one was chosen. The owner closes the menu.

Menus that an app opens somewhere, such as with the right button, are [popups](popups/POPUPS.md).

## Menu bars

A `menu` with a `window` is the menu bar of that window. Its items are `File`, `Edit` and so on:

```
+menu bar window=main {
  +menu-item file label="File" {
    +menu-item new label="New" shortcut="Ctrl+N"
  }
}
```

`byo-panel` shows that of the active window at the top of the screen. A dialog has that of its
parent.

| Prop       | Meaning                                                               |
|------------|-----------------------------------------------------------------------|
| `window`   | The `app-window`, or several with spaces in between                   |
| `bar`      | A flag, instead of `window` and `app-id`: it is for all windows of the same program |
| `app-id`   | Or, without `window`, that of all windows with this `app-id`          |
| `priority` | A number, 0 without it. Only the menu bar with the highest is shown   |
| `desktop`  | A flag: `window` isn't one, but what is behind all of them. It is shown while no window is active. `byo-desktop` has such a menu bar |
| `standard` | `app`, `edit`, `window` or `help`: it isn't a menu bar, but a single menu that every app has, before, between or after the others. `label` is what it is called |

Keys still go to the app, as `shortcut` only says what to show. A title with the flag `submenu`
gets `!open-menu` before it is shown. `!activate` has the `window` that the menu was shown for, so an app with several of them can have
one menu bar for all.

Where menu bars are is up to people and themes, with these keys of `appearance`. Apps do nothing for it:

| Key | |
|---|---|
| `menu-bar=global` | In the panel at the top of the screen, as without it |
| `menu-bar=window` | In each window, below its title bar. `byo-windows` [shows them](windows/WINDOWS.md#menus-in-windows), and the panel only what belongs to the computer. `window-info` has the flag `menu-bar` if the window has its menus itself |
| `menu-bar=vertical` | `byo-panel` shows them as a panel at the top left of the screen, one title below the other. Submenus open next to it. One that is dragged by its title is torn off: it stays until someone closes it, and is there again when the app is active again. Maximized windows leave space for the panel |
| `menu-bar-style=button` | All titles are in one menu behind a button. In windows, that is in the title bar if there is one |

The standard menus come from [`byo-menus`](menus/MENUS.md), and so do menu bars for apps that have
none, which anyone can write. Those of apps with GTK and Qt come from
[`byo-dbus`](dbus/DBUS.md#menu-bars).

### Edit and Window

[`byo-menus`](menus/MENUS.md) makes these two for every app, so no app has to write them. Edit has Undo, Redo, Cut, Copy, Paste,
Paste and Match Style, Delete, Select All, and Emoji & Symbols. Window has the size and place of the window, spaces, tabs, and
all windows of the app. An app that has something to add names its own titles with `standard`, and what takes the place of
an item that is there anyway:

```
+menu bar window=main {
  +menu-item edit label="Edit" standard=edit {
    +menu-item undo label="Undo moving" shortcut="Ctrl+Z" standard=undo
    +menu-item find label="Find…" shortcut="Ctrl+F" standard=find
    +menu-item mix label="Mix colors"
  }
  +menu-item window label="Window" standard=window { +menu-item float label="Always in front" }
}
```

`Mix colors` is added to Edit then. The others get `!activate` if nothing that has the focus can do it. With `disabled`, they
can't be chosen.

| In    | Names for `standard`                                                              |
|-------|-----------------------------------------------------------------------------------|
| Edit  | `undo`, `redo`, `cut`, `copy`, `paste`, `paste-plain`, `delete`, `select-all`, and those that are only there if someone knows them: `find`, `find-next`, `find-previous`, `replace`, and `speak`, `stop-speaking` and `dictate` of [fields](speech/SPEECH.md#in-fields) |
| Window | `previous-tab`, `next-tab`, `all-tabs`, `detach-tab`, `merge-windows`, only for apps with tabs |

An app that was made for BYO/OS also has a menu Help after Window, which opens [its page](../apps/help/HELP-APP.md) in the app Help. What the app has in a
title with `standard=help` is added to it. One that is called Help without that stays as it is.

A program in Rust gets these props from `byo_kit::bar::title` and `standard`. The menus are there if the app has such a title, or
is `native`. Others, such as those with GTK, keep the Edit that they have.

**Whatever has the focus** says what can be done with it, in an `app-actions` object that is only there as long as it has it:

```
+app-actions actions0 for=notes-app:title names="cut copy select-all" disabled="undo redo paste" seat=compositor:seat
!activate-action 0 actions0 name=copy seat=compositor:seat
```

| Prop       | Meaning                                                                       |
|------------|-------------------------------------------------------------------------------|
| `for`      | The object with the focus                                                     |
| `names`    | What can be done now                                                          |
| `disabled` | What it knows, but can't do now                                               |
| `seat`     | Whose focus it is                                                             |
| `over`     | A flag: something else [below it](../system/compositor/INPUT.md#focus-over-focus) has the focus, too. It isn't meant if it belongs to another program, such as the field of a command palette |

Fields for text, `editable` views of files, lists that several items can be selected in, and websites do this by themselves. So Edit
works in an app that does nothing at all for it. An app that draws everything itself, or a daemon with a type of its own, can make
such an object, too, with `for` and `seat` as soon as it gets `!focus`. With `window` instead of these, it is for the whole window.
A `tab-view` has one for its tabs.

Who does it is found in this order: what has the focus, the `app-actions` of the window, the item of the app. As with keys, what the
first can't do now goes to the next one.

- The keys go to whatever has the focus, as ever. Menus only show them, so nothing happens twice.
- `!activate-action` is only sent by `byo-menus`, once someone has chosen the item. Apps may not send it, nor `!activate` to a
  `menu-item` of anyone, or they could [paste for people](../system/orchestrator/FIREWALL.md#from-a-menu).

An item with `type=items` stands for all items of the menu or item that `from` names, without those that are `standard`. This is how
those of the app get into the menus of `byo-menus`. Whoever shows menus uses `byo_kit::bar::items` for it.

### Settings, Quit and About

These are in the menu with the name of the app, which `byo-menus` makes from the actions of its `.desktop` file. Apps have Settings in File,
too, for desktops with menus in windows, where nobody sees a menu of the app. They say so with `standard`, which is `settings`, `quit` or
`about` in any menu (`byo_kit::bar::standard`). Items with the keys `Ctrl+,` and `Ctrl+Q` count as well.

Each is only shown once: whoever shows menus next to that of the app gets their items from `byo_kit::bar::items_beside_app`, which leaves out
what that has. `byo-popups` does this for all menus, unless a popup has the flag `app-items`, as those of `byo-windows` do. The keys always go
to the app.

### The menu of the computer

Whoever has a menu for the computer itself, such as the panel, makes a `system-menu`. `menu` is the `menu` with its items, which
others can show with a `popup`, as the menu with all apps does. What is chosen there goes to its owner. Others can also
choose from it with `.choose panel:system name=off`: `about`, `settings`, `force`, `sleep`, `restart`,
`off` or `logout`. It asks people first if something could get lost.

Whoever shows menu bars has a `menu-bar` object. As long as there is one, these apps don't show
theirs in the window, too.

## Appearance

```
+appearance look color-scheme=dark accent="#3b82f6"
```

| Prop             | Meaning                                                |
|------------------|--------------------------------------------------------|
| `color-scheme`   | `dark` or `light`. It is dark if nobody says otherwise |
| `accent`         | A color for what is selected, as `#rrggbb`. With `multicolor` that is blue, and icons and so on have their own colors |
| `app-accents`    | A flag: apps have [their own accent colors](apps/APPS.md#accent-colors). It is there if the theme or someone wants that, and nobody has chosen a color for everything |
| `icon-colors`    | `own` if icons in toolbars keep their colors, or `accent` if they have the accent color |
| `contrast`       | `high`, for those who need it                          |
| `reduced-motion` | A flag: nothing should move unless it has to           |
| `differentiate-without-color` | A flag: what a color says is also said by a shape or a word, such as in a [`status-light`](controls/CONTROLS.md#status-lights) |
| `text-scale`     | How much larger text should be, such as `1.2`. The compositor does that by itself |
| `text-smoothing` | With `off`, letters are made of whole pixels. With a number, such as `18`, only those smaller than that many pixels of the screen are, as on old systems. With `subpixel`, they use the strips of the pixels of an LCD. The compositor does that by itself, see [`TEXT.md`](../system/compositor/TEXT.md#without-smooth-edges) |
| `text-contrast`  | How strong the edges of smooth text are, from `0` to `2`. Without it, `1`. See [`TEXT.md`](../system/compositor/TEXT.md#smooth-edges) |
| `text-sharpness` | How sharp text with `subpixel` is, from `0` to `1`. With more, one sees more of its colors. Without it, `0.5` |
| `icon-theme`     | Icons of apps, files and folders: the name of a folder with an icon theme. A theme can recommend one, which counts if nobody has chosen any |
| `app-icon-shape`, `app-icon-background`, `app-icon-shading` | What is behind icons of apps, see [`ICONS.md`](icons/ICONS.md#shapes). Only `byo-icons` needs them |
| `symbol-theme`   | The same for what is in toolbars, buttons and sidebars: `Nudge`, `NudgeFlat` or `NudgeMonochrome`, see [`ICONS.md`](icons/ICONS.md#themes) |
| `theme`          | The ID of a [theme](../assets/themes/THEMES.md), if there is one |
| `theme-accent`   | Which of its own [accent colors](../assets/themes/THEMES.md#accents) someone has chosen. `accent` is the color of that then |
| `titlebars`, `window-buttons`, `window-title`, `window-signs`, `window-frame-corners`, `sheet-look`, `sheet-backdrop`, `button-order`, `dialog-buttons`, `titlebar-height`, `window-button-width`, `window-close-width`, `window-button-gap`, `window-button-height`, `window-frame-width`, `window-frame-top`, `window-box-width`, `scroll-bars`, `scroll-arrows`, `menu-look`, `menu-signs`, `group-look`, `switch-look`, `tab-look`, `stepper-look`, `dial-look`, `select-look`, `navigation-look`, `pixel-fonts`, `dock-look`, `taskbar-height`, `start-look`, `launcher-look`, `desktop-look`, `file-icon-size`, `dock-tile`, `dock-gap`, `dock-margin`, `titlebar-shape`, `titlebar-raise`, `window-frame-bottom`, `window-labels`, `window-words`, `second-language`, `second-language-for`, `menu-bar`, `menu-bar-style`, `menu-bar-height`, `search-sign`, `panel-logo`, `panel-look`, `scroll-bar-side`, `dock-side` | How that has things made, see [there](../assets/themes/THEMES.md#appearance) |
| `desktop-picture` | The path of the picture that the theme has for the desktop, with `desktop-look=own`, if there is one |
| `overscroll`     | What happens at the ends of what is scrolled: `on` (or nothing) goes a bit further and comes back, `stretch` makes it longer, `glow` has a light at the edge, and `off` just stops. With `reduced-motion`, only `glow` is different from `off`, and doesn’t move |
| `panels`         | `byo` if panels for colors and fonts should always be [ours](pickers/PICKERS.md#those-of-the-platform), also if an app runs on another platform that has its own |
| `toolbar-size`, `toolbar-md-size`, `toolbar-sm-size`, `tool-size`, `tool-icon-size` | How high the theme wants [toolbars](windows/WINDOWS.md#themes), and what is in them |
| `toolbar-look`   | With `labels`, what is in [toolbars](controls/TOOLBARS.md#names-below-them) has its name below it |
| `item-size` | How high the theme wants a line of a list |
| `dialog-padding`, `buttons-padding`, `list-padding` | How much space the theme wants around what is in an `alert` and between its buttons, or around the items of a list, for those who have to calculate with it |
| `control` | The color of controls in the theme, if it has one of its own, for those who draw pictures that fit it, such as games |
| `progress-block` | How wide the blocks are that the theme fills progress bars with, if it wants that |
| `pointer-size`   | How much larger the mouse pointer is, up to `4`        |
| `pointer-color`  | Its color. Otherwise it is black, with a white outline |
| `pointer-shake`  | With `off`, it doesn't get larger when it is shaken    |
| `pointer-theme`  | With `system`, the pointers are those of the system (from `XCURSOR_THEME`) instead of ours |

[`byo-settings`](settings/SETTINGS.md) makes this object, and `.set` changes it. If there are several, the one that was made last
counts. The compositor has [colors that follow it](../system/compositor/THEME.md), so programs
that use those don't have to do anything. Others can observe it.

## Media players

```
+media-player music app="Music" app-id=org.music title="Song" artist="Ana" album="First"
  image="$img(2)" status=playing duration=215000 position=1200 can="pause next previous seek"
```

- `status` is `playing`, `paused` or `stopped`.
- `duration` and `position` are in milliseconds. The position is the one when it was last
  sent, which is each time that something changes but the time that goes by. `rate` is how
  fast it plays, if it isn't 1.
- `can` is what works: `play`, `pause`, `next`, `previous`, `seek` and `raise`.
- `volume` is from 0 to 1, if it has its own.

```
!play 0 music           !pause 0 music        !play-pause 0 music      !stop 0 music
!next 0 music           !previous 0 music     !seek 0 music position=60000
!set-volume 0 music volume=0.5
!activate 0 music                             its window should come to the front
```

A keyboard has the same keys. Whoever handles them sends the event to the player that was the
last one to play.

## File dialogs

A program that wants a file from someone makes an object, and the program that has the dialogs
answers with an event. So it can also be on another machine, or not be allowed to see any other
files:

```
+file-dialog open mode=open title="Open Image" filters="Images:*.png *.jpg;All files:*"
!select 0 open paths="/home/ana/a.png" filter=Images
```

`byo-files` claims the type. It also has views of folders for apps. See
[`files/FILES.md`](files/FILES.md).
