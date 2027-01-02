# Widgets of a platform

What daemons and backends say to each other about `native` objects. [`PLATFORMS.md`](PLATFORMS.md#the-two-looks) says why there are any.

```
+native-widgets widgets types="button checkbox slider"          the backend, once, before anything else if it can
+native app_-save-root widget=button label="Save" variant=primary default focusable=controls events="keydown,keyup,focus,blur"
!press 0 app_-save-root seat=host:seat from="80 40 60 28"       the widget was pressed
```

`types` are names from the tables below, with spaces between them. Only the compositor may make this object. It can change it with `@`, or take it away with `-`: everything is drawn again then.
With several of these objects, only what all of them have counts. `look=byo` in `appearance` is as if there was none.

The object also says what people have chosen in the system around the app, if the backend knows it: `color-scheme` is `dark` or `light`, and `accent` a color such as `#3584e4`. With GTK and Qt,
`icon-theme` is the name of the system's theme, for both [icons and symbols](../services/icons/ICONS.md#themes). `byo-settings` puts these into
`appearance`, unless someone has chosen something else for our apps, and daemons only look there. With our look, a backend leaves the accent color out. A backend must not say what it has made of `appearance` itself.

## For all of them

| Prop | |
|---|---|
| `widget` | Which one it is. The ID stays the same if this changes, and also if the object becomes a `view` |
| `class` | Only for layout: sizes, margins, `flex-1`, `self-…`, `order-…`, `absolute`, `left-…`, `hidden` and so on, also `md:…` and `phone:…`. No paddings, colors, text sizes or skins |
| `left` `top` `width` `height` `translate-x` `translate-y` `transition` `enter` `exit` `draggable` | As those of a view, which rows of lists need. The engine has done all of it already |
| `label` | What one can read on it or next to it. Those with options and a `stepper` have none, but an `aria-label` |
| `aria-label` | What it is called for screen readers, if that is something else than `label` |
| `tooltip` | A hint while the pointer is on it |
| `size` | `sm`, `lg` or `xl`. Without it, the usual one. A platform with fewer sizes takes the closest |
| `disabled` | A flag. It takes no input |
| `rtl` | A flag, from the engine. What is in it goes from right to left. Where it is has been turned around already |
| `mirrored-icon` | A flag, from the engine, with `rtl`: its `icon` points to where lines go to or come from, such as `sf:chevron.left`, so its picture has to be turned around if the platform doesn’t do that by itself |
| `focusable`, `focus-group`, `events` | For the engine, as with a `view`. The events in the tables below come without being in `events` |

- **Flags** are there without a value, or not there. Numbers are plain, such as `0.5`. A prop that isn't there has the meaning that the table says, or none. Ignore props that you don't know.
- **`options`** has a line for each: `value=label`. Only the first `=` counts, and every line has one. In a `select`, a line that is only `-` is a separator.
- **Icons** are names for an [`icon`](../services/icons/ICONS.md), with spaces between them, such as `sf:xmark fd:window-close`. Take the first that the platform has (`sf:` on Apple's, `fd:` with GTK and Qt). After names of other libraries, such as `md:`, the engine has added
  those that mean the same. Or
  say that there is none: with `Input::Widget`, `event: "no-icon"`, and as props the `icon` and the `size` that one would have. Only do that if one misses it, as there are no words, or others next to it have one.
  The daemon then puts one of ours into the widget, and the widget gets the flag `drawn-icon`: leave space for an icon in the same place, but draw neither that nor words instead.
- **Size**: without a size in `class`, the widget is as large as it wants to be. Tell the engine again if that changes, such as with another `label`.

### Events

Each has a sequence number for its type, `seat`, and gets an `!ack`, like those of a pointer. If the widget has been pressed with a pointer or finger, `from` says where it is on the screen: `x y width height`.

### What it shows

The props say what is on it. After an event, the daemon changes them, or it asks the app, which may say no. So:

1. The widget may show what someone has chosen at once.
2. The next `+` or `@` for it counts, whatever it says.
3. If none comes within a second after the `!ack`, it shows again what the props say.
4. While someone drags, `value` waits until they let go.

A change of props never causes an event.

### Keys

The engine has the focus. It sends keys to the daemon as with a `view`, which moves a slider and so on, so all of this is the same in both looks. `!ack` with `handled=true` means that it is done.
With `handled=false`, the widget may do something with it itself, such as a `select` that opens. So a key never gets to both. The widget shows the focus ring of its platform while the engine says that
it has the focus.

## From the controls daemon

| `widget` | Props | Events |
|---|---|---|
| `button` | `label`, or `icon` with an `aria-label`, or both: the icon is before the label then, or left out if the platform has no such button. `variant`: `primary` (the most important one), `danger` (destroys something), `plain` (no border), or none for an ordinary one. `default`: Return presses it. `pressed`: it looks held. `focused`: it has a focus ring, although the focus is elsewhere. `opens-menu`: send `!press` as soon as the pointer is down | `!press` |
| `checkbox` | `label`, `checked`, `mixed` (neither on nor off, then `checked` isn't there) | `!change checked=true` or `false`. A press on a `mixed` one is `true` |
| `switch` | `label`, `checked` | `!change checked=` |
| `radio-group` | `options`, `value` (none is chosen without it), `inline`: next to each other | `!change value=` |
| `segmented` | `options`, `value` | `!change value=` |
| `tabs` | The same: only the row of them. The pages are ours, and begin 2 px above its end, so the tab that is chosen can cover the line around them. Without it, they are `segmented`, as they look the same on many platforms | `!change value=` |
| `select` | `options`, `value`, `placeholder` if there is no `value`, `icons` (a line for each option that isn't a separator, which can be empty, or a picture such as `$img(3)`), `width`, `variant=bubble` in a toolbar | `!change value=`. The menu is up to the widget, nobody is told about it |
| `slider` | `min`, `max`, `value`, `step` (any value with `0`), `label` above it at the start, `text` above it at the end, `mark` (a value with a line), `ticks` (how many lines, evenly), `from` (it is filled from this value instead of `min`) | `!input value=` while it is dragged, then `!change value=` once. Send values as they are: the daemon rounds them to steps, and has `mark` attract them |
| `stepper` | `value`, `text` (what is shown between or next to the buttons, with its unit; nothing without it), `min` and `max` (no limit without them), `step`, and `less-label` and `more-label`, which are what a screen reader calls the buttons | `!change value=`, each time. If it can't hold a button down by itself, it sends one after 400 ms, and then every 60 ms |
| `scroll-bar` | `direction` (`vertical` or `horizontal`), `value` (how far it is scrolled, from 0 to `max`) and `page` (how much one sees), all in pixels. Only those that have their own space (`scroll-bars=always` in `look.toml`) are widgets. How wide they are is `scroll-bar-padding` in the palette | `!input value=` while the thumb is dragged, then `!change value=` once, also for each step of a button or the track |
| `progress-bar` | `value` from 0 to 1 (nobody knows how far it is without it), `label` above it at the start, `detail` above it at the end, `state`: `paused` or `error`, and `state-label`, which says that in words for a screen reader | |
| `spinner` | `label` next to it, `paused`. Something goes on, and nobody knows for how long | |
| `hyperlink` | `label` (or else the `url`), `url` to show and copy, `visited`, `variant=term` for a word that is explained. The app opens it, never the widget | `!press` |
| `help-button` | `aria-label`. Only for a platform that has a button with a question mark of its own, as macOS does. Without it, this is a `button` with the `label` `?` | `!press` |
| `dial` | as a `slider`, with `endless` if it goes around | as a `slider` |
| `status-light` | `state`: `good`, `warning`, `bad`, `info` or `off`, `label` next to it, `aria-label`, which also says the state, and `shapes` if it may not only be a color. Hardly any platform has one, and ours is fine anywhere | |

The last five are optional, and we draw those that a platform doesn’t have. There is a `spinner` on all but Qt, Win32 and the web, a `hyperlink` on all but Qt and Win32, a `dial` in Qt and on macOS, and a `help-button` only on macOS.

`!press` for a `checkbox` or `switch` also works, and turns it over, for a platform that only says that.

A `segmented` or `tabs` with too many options for a phone comes as `widget=select` if that is in `types`.

### What we still draw

These are always views, also if `button` is in `types`:

- buttons with `variant=row`, and those with `variant=bubble` unless `bubble` is in `types`
- `share-bar`, the pages of `tabs`, `tab-view`, `list-view`, `grid-view`, `scroll-view`, `form-group` and `form-row`

Ordinary controls *in* these, such as a `switch` in a `form-row` or a `button` in an item of a list, are widgets. So a backend has to scroll, cut off and hide them with what they are in.

## Widgets with something in them

Other objects can be inside a `native`. They are laid out by us as in a view, from its `class`, unless the backend puts them somewhere else: with `Input::Place`, it says where an element is in its
parent, and how large, or that this is up to the element. It does so if the platform decides about it, such as what is in a toolbar or split view of its own. Everything else then follows by itself: pointers, menus
that open next to something, and what someone drags. It still has to draw all that is in it, and to pass on pointers from wherever that is now, with their place in the window.

What a backend can't do in some place, such as a toolbar of the system that is in the middle of a page, it leaves where our layout has it, and draws it with the style that is closest. Nobody is told.

### Toolbars

If `toolbar` is in `types`:

```
+native w_bar-root widget=toolbar title=Inbox back class="w-full h-safe-top-or-toolbar px-safe-top-or-toolbar flex-row …" {
  +view w_bar-row class="flex-row flex-1 …" {
    +native w_new-root widget=button toolbar icon="sf:plus fd:list-add" label="New Event" order=2
    +native w_steps-root widget=button-group toolbar label=Go separators {
      +native w_back-root widget=button toolbar spot=first navigation icon="sf:chevron.left fd:go-previous" label=Previous
      +native w_next-root widget=button toolbar spot=last navigation …
    }
    +view w_title-root class="flex-1 …" { … }
  }
}
```

| `widget` | Props | Events |
|---|---|---|
| `toolbar` | `title` and `back`: what is at the start while a `navigation-view` has only space for one page, and that one can go back, with the word for it. Only if `toolbar-title` is in `types`, as they are in the row otherwise. `solid`: it is on top of a picture | `!back` |
| `button-group` | `toolbar`, `label`, `separators`, `disabled`, `solid`, and `caption` if its `label` is to be seen below it. Most platforms draw nothing for it | |
| `button` with the flag `toolbar` | `icon`, `label`: with both, one only sees the icon, and the label is for screen readers and the `tooltip`. `caption`: the label is below it. `selected`: it stays down, as what it is about is there. `spot` in a group: `first`, `middle`, `last` or `only`, and `navigation` if all in there go back or forward. `overflow`: it shows what there was no space for. `tone`: `accent`, `danger` or `quiet`. `solid`. `opens-menu`. `toggles`: it shows and hides a sidebar, so it can be above that | `!press` |

Everything in the row that is none of these is a view with what the app has there, such as a title or a field to search in. Things have an `order`, and are `hidden` if there isn't enough space for them, for which the daemon
goes by the width of the row. So a backend that puts them into a toolbar of its own also has to place the row.

The toolbar at the top of a window with `decorations=overlay` is the one of the window. On macOS, that is an `NSToolbar`, and on iOS a `UINavigationBar`. In GNOME and Windows, it is already in the title bar, as the
buttons of the window are next to it. All others are only a background, if the platform has one, with buttons in the style of toolbars.

### Bubbles

With `bubble` in `types`, `button` can have `variant=bubble`, outside of toolbars: it is above what is behind it, such as a map. `tone`, `solid` and `selected` are as above. Apple’s are of glass.

### Sidebars

With `navigation-view` in `types`:

```
+native w_split-root widget=navigation-view shows=both sidebar-width=240 min-sidebar-width=168 max-sidebar-width=432 resizable collapsible events=resize {
  +view w_split-side slot=sidebar class="…" { … }
  +view w_split-content slot=content class="…" { … }
}
```

| Prop | |
|---|---|
| `shows` | `both` next to each other, or only `sidebar` or `content`, as there is no space for more. Pages slide then |
| `first` | `content` if that is the page that the other one is above. It is the sidebar otherwise |
| `can-go-back` | There is a page before this one, so swiping leads to it |
| `collapsed`, `collapsible` | The sidebar is closed, and people may close it at its edge |
| `sidebar-width`, `min-sidebar-width`, `max-sidebar-width`, `resizable` | as in [`CONTROLS.md`](../services/controls/CONTROLS.md#sizes) |
| `side=right` | It is at the other side |
| `title`, `sidebar-title` | What the pages are called |

`!back` says that someone has gone back. The page is told with the next `shows`, or stays. `!change` has `collapsed=`, or `sidebar-width=` once someone has let go of the edge. Without `navigation-view`, all of that is ours.

With `tab-bar` in `types`, the tabs at the bottom of a phone are a `native widget=tab-bar` with `options`, `icons` and `badges` (a line for each), and `value`. `!change value=` says which one someone has chosen.

### Lists in sidebars

- With `source-item` in `types`, each row of a `source-list` is a widget in our own list. It has the `class` for its height, and gets pointers as if we had drawn it, so a backend only draws it.
- With `source-list` as well, the list is one, too, with the rows directly in it. The platform scrolls them, and places each. When `selected` changes, it scrolls there. It may send `!select index=` to the list, instead of passing pointers on to
  the rows.

| `widget` | Props |
|---|---|
| `source-list` | `selected` (ranges such as `0-2 5`), `alone`: it is a page of its own, so nothing looks selected |
| `source-item` | `index`, `label`, `detail` (a second line), `icon`, `count` (faint, at the end), `badge` (stands out, at the end), `level` (how far in, from 0), `selected`, `highlighted` (something is dragged over it), `disabled`, `heading`, `collapsible` and `collapsed` for headings. A `heading` without a `label` is only some space. `editing`: it doesn't look selected |

Our layout has boxes for what the widget draws, which are direct children of it, with a `slot`. The space for `level` and what the app has in the row, such as a button at the end, are next to them.

| `slot` | |
|---|---|
| `start` | The icon goes here, unless something is in it already |
| `label` | All the space that is left: `label` and `detail` at the start, `badge` and `count` at the end. Draw none of them if something is in it already, such as a field for the name with `editing` |

If texts in selected rows have another color, the look of the platform says that for what apps have in them, with the skin `side-item-selected-inside`.

### Rows of other lists

With `list-item` in `types`, each row of a `list-view` is a `native widget=list-item`, and all that is in it is from the app. The backend only draws what is behind that, with `selected`, and `focused` if the list has the focus. It gets pointers as if we
had drawn it. Texts in selected rows have the colors of the skin `list-selected-inside`. Items of a `grid-view` are always ours.

## Menus

With `menu` in `types`, `byo-popups` draws no menus, but gives them to the platform, with all that is in them:

```
+native-menu m3 x=120 y=40 width=80 height=28 seat=host:seat {
  +native-item m3-app_-new label="New Note" shortcut=⌘N keys=Meta+N
  +native-item m3-app_-line type=separator
  +native-item m3-app_-sort label="Sort By" submenu { +native-item m3-app_-name label=Name type=radio checked }
}
```

These aren't in the layout. A backend gets them in `Frame::menus`, each as a whole whenever something in it has changed, also while it is open, and those to close in `Frame::menus_gone`. What happens to one is an
`Input::Widget` with the ID of the menu or item.

- `at` is what the menu opens next to, in the window: below it, or above if there is no space. Without a width and height, it is a point, and the menu is at the right and below that. With `at-pointer`, nobody knows, so it is where
  the pointer is.
- Only one can be open. It has the keyboard while it is, with all keys that menus have on the platform. The engine doesn't get what the pointer or the keyboard does then. If a button was down when it
  opened, the engine has to hear that it is up, with `Input::Button`, and `Input::Leave` if the pointer isn't there any more.

| Event | |
|---|---|
| `press` for an item | Someone has chosen it. Nothing changes by itself, also not whether it is checked. It comes before `close` |
| `open-menu` for an item with `submenu` | That is shown now. Apps may only fill it then, which comes as a change |
| `close` for the menu | It isn't open any more, for whatever reason. With `client-x` and `client-y` if that is because someone has pressed somewhere else in the window |

| Prop of an item | |
|---|---|
| `label` | |
| `type` | `separator`, `checkbox` or `radio`. The latter two have a mark if they are `checked`, and so has anything else with `checked` |
| `disabled`, `danger` | Flags. Only some platforms show the latter |
| `icon` | As for a button, or a picture such as `$img(3)`. `accent`: it has the accent color. A platform whose menus usually have none can leave them out |
| `shortcut` | How to show its keys |
| `keys` | The same for programs: `Control`, `Alt`, `Shift` and `Meta`, and then the key as in `key` of the W3C, or `Space`, with `+` between them. They are only to be shown: what someone presses goes to the engine, and never chooses an item |
| `role` | For platforms that have a place for it, or something of their own: `about`, `settings`, `quit` and `hide` in the menu of the app, and `minimize`, `zoom`, `fullscreen`, `close`, `front` (all windows of the app come to the front) and `window` (one of them, by its title) in Window, and `characters` and `dictate` in Edit |
| `submenu` | A flag. There may be nothing in it yet |

### Menu bars

With `menu-bar`, there is one for each window that has menus, with the flag `bar`, and its menus as items with `submenu`. The window then doesn't draw any. A platform with one bar for all shows that of the window that is active, or the last
one that was. If the bar is in the window, it is above the content, whose size is without it.

With `app-menu`, too, the first menu is the one with the name of the app, with `standard=app`. Otherwise, what is in that is in the others. `standard` is `edit`, `window` and `help` for those that are the same in all apps.

## Dialogs

With `alert`, `file-dialog`, `color-dialog` or `font-dialog` in the types, questions and dialogs for choosing files, colors and fonts are those of the platform. They have no place in the layout, either: what is in them comes with `Frame::dialogs`, and they close
if they are in `Frame::dialogs_gone`.

```
+native-dialog c1-window kind=alert parent=notes:main title="Delete “Plan”?" text="You can’t undo this action." {
  +native-item c1-b0 label=Delete danger
  +native-item c1-b1 label=Cancel cancel default
}
!press 0 c1-b0
+native-dialog v3-window kind=files mode=open parent=notes:main title=Import multiple filters="Notes:*.md *.txt;All files:*"
!select 0 v3-window paths="/home/ana/a.md" filter=Notes
```

Each is about a window (`Dialog::window`), which can’t be used until then, or is a window of its own, if there is none. With `modeless`, both can be used. If one changes while it is there, it stays, and only shows something else.
Those of most platforms close when someone answers. The object is usually gone right after that, too. If it changes instead, as a password was wrong, the dialog opens again.

| `kind` | Props | Events |
|---|---|---|
| `alert` | `title`, `text`, `icon`, `field` (there is one, with this in it), `placeholder`, `purpose=password`, `required` (the default button needs something in the field), `check` (the label of a checkbox) and `checked`. The buttons are in it, in any order: where each belongs is up to the platform. `default` is the one for Enter, `cancel` the one for Escape, and `danger` destroys something | `!press` on the button, with `text` and `checked` if there are such things. `!close` on the dialog if it was closed in another way |
| `files` | `mode` is `open`, `save` or `folder`. `title`, `accept` (the button), `name`, `folder` (an absolute path), `multiple`, `modeless`, and `filters` with `filter`, as in a [`file-dialog`](../services/files/FILES.md#dialogs) | `!select` with `paths`, one per line, and `filter`. For `save`, the dialog has asked if there is such a file, and the name has an ending of the filter. Who has to ask that themselves shows `replace-text`, with the name instead of `{name}`, and buttons called `replace` and `cancel`. `!close` if nothing was chosen |
| `color` | `title`, `value` (`#rrggbb`, or `#rrggbbaa`), `alpha` if one can choose how much one sees through it, `modeless` | `!select` with the `value` that was chosen, or `!close`. With `modeless`, it stays open while people work in the window, and says `!input` with each `value` while someone still drags something, and `!change` once they are done |
| `font` | `title`, `family` (nothing for the font of the system, or `monospace`), `size`, `weight`, `italic`, `stretch`, `only-family`, `only-monospaced`, `modeless` | The same, with `family`, `size`, `weight`, `italic` and `stretch` |

A platform whose dialogs for colors and fonts can't stay open ignores `modeless`, has it in front of the window, and says `!select` or `!close` at the end. One that stays open keeps what someone has chosen in it until `value`
and so on are something else than before. It can also get a new `title` and `parent`, as each app has one for all of its wells. The `size` is the number that people see there, whatever unit
the platform has for it, so that it is the same one as in the well.

An alert with something else in it, and a file dialog that begins at a place that isn’t a folder, such as another computer, are still drawn by us. If a platform can’t have a checkbox in an alert, it has `no-check` in `types`, and we draw those, too.
It is the same with `no-alpha` for colors, and `no-monospaced` for fonts. With `no-modal`, both are only panels that stay open, and we draw those that the window waits for. One for fonts that can show only families, without styles and sizes, is a `font-family-dialog` in `types`. With `no-folder`, people can’t choose folders in those for files, so we draw that one. With `photo-picker`, programs only see files of others that people choose for them, so the
dialog for files is there with our look, too. With the flag `photos`, it is then the one for the photos on the phone, and the program gets copies, which it has to copy somewhere else. With `panels=byo` in the
`appearance`, those for colors and fonts are always ours.

## Players

On phones, where there is no libmpv, the platform plays sound and videos itself: with `player` in the types, [`byo-media`](../services/media/MEDIA.md) makes an object for each file that plays, and a widget where its video is to be seen. Everything
else, such as the buttons, is drawn as always, also with our look.

```
+native-player m1-player source="/home/ana/Film.mp4" opened=1 start=0.000 volume=1.00 speed=1.00 seek="0 0.000" playing
+native m1-picture widget=video player=media:m1-player left=0 top=40 width=640 height=360 keep-awake
!playing 0 m1-player opened=1 state=ready position=0 duration=90 width=640 height=480 title="My Film"
```

They aren't in the layout, and can be in something hidden, as there may be only something to hear. A backend gets them in `Frame::players`, each as a whole whenever something in it has changed, and those to end in `Frame::players_gone`.
A `video` refers to one by its `name`. Either can be there first. Pointers over it are for the engine.

| Prop | |
|---|---|
| `source` | An absolute path, or an address with `://`. Nothing plays without one |
| `opened` | Another number for each time that something is opened, also if it is the same file again. Everything that is said has it, so that nobody takes it for news of another file |
| `start` | Where it begins, in seconds |
| `playing`, `muted`, `loop` | Flags. What has come to its end doesn't begin again before `seek` has changed |
| `volume`, `speed` | 1 is as loud and fast as it was recorded. Voices keep their pitch |
| `seek` | How many times it had to go somewhere else in this file, and where to, in seconds. It goes there if the first number has changed. It is 0 in a new file |

There is one event, `playing`, several times each second while something plays, and whenever something has changed.

| Prop of `!playing` | |
|---|---|
| `opened` | As above |
| `state` | `ready`, `ended`, or `error` |
| `error` | `network` or `format` |
| `position`, `duration` | In seconds. There is no `duration` for what has no end |
| `width`, `height` | Of the video, if there is one |
| `title`, `artist`, `album` | If the file says so |
| `playing=false` | The platform has stopped it, such as for a call, for another app, or as headphones were taken off. Videos also stop if nobody sees the app any more |

With `now-playing` in the types, the platform shows what plays on its lock screen and so on, as the app says in its [`media-player`](../services/DESKTOP.md#media-players) object, and sends the same events to it as others do, such as
`!pause`. These come in `Frame::playing` and `Frame::playing_gone`, with the same props. An app goes on without being seen only with `background-sound` in the `needs` of its `app.toml`.

## Tasks

What a service needs from the system, but nobody sees, is a `native-task`. So far only [`byo-speech`](../services/speech/SPEECH.md) makes them, on phones, where there are no programs that read.

```
+native-task task-1 task=voices
!done 0 task-1 voices="com.apple.voice.compact.en-US.Samantha\tSamantha\ten-US\n…"
-native-task task-1
+native-task task-2 task=speech voice=com.apple.voice.compact.en-US.Samantha language=en-US path="/…/0.wav" text="It is raining."
!done 1 task-2
```

They are in `Frame::tasks` and `Frame::tasks_gone`, in the same form as players, and never change. A backend answers each once with `done`, which has an `error` if it has failed, for the log. If one goes before that, nobody needs it any more.

| `task` | |
|---|---|
| `voices` | A line for each in `voices`, with what the system calls it, its name for people and its language, and tabs between them, the best ones first. Names can be empty. Only those that read without a network |
| `speech` | Write the sound of `text` to `path`, as a WAV file with 16 bits, as fast as it is normally read |

## Websites

Nobody may bring an engine of their own to phones, so there the platform shows websites and documents: WebKit on iOS, and WebView on Android. [`byo-webview`](../services/webview/WEBVIEW.md) makes such a widget for each `web-view`. Documents of others, such as
mails, are cleaned by it before, as for Ladybird.

```
+native w1-page widget=web class="absolute inset-0" opened=1 html="<!DOCTYPE html>…" private
!page 0 w1-page opened=1 title="Our summer party"
!link 0 w1-page opened=1 url="byo-link:https%3A%2F%2Fexample.org" reason=document
```

| Prop | |
|---|---|
| `url`, or `html` | What it shows. Links in `html` are never followed, only told |
| `opened` | Another number for each time that something is opened. Everything that is said has it |
| `do` | What it has to do with the page: how many times there was something, and `reload`, `stop`, `back` or `forward` |
| `scripts`, `network`, `private` | Flags: scripts run, something may come from the network, and nothing is kept. They don’t change while it is there. Without `network`, a backend that can’t keep a page from it shows none |
| `scope` | Pages that don’t begin with it aren’t opened here. The same goes for everything but websites, such as files and other apps |

| Event | |
|---|---|
| `!page` | All that is known, whenever something is different: `url`, `title`, `error`, and the flags `loading`, `back` and `forward` |
| `!link` | A `url` that isn’t opened here. `reason` is `document`, `scope` or `window`, if it wants one of its own |

Fingers on it are for the platform, which also has the menus for text in it. One can’t type into pages on Android yet, as the app has the keyboard there.

## Containers

Each direct child of one of the following is an *island*, with `slot=<name>` that says where it belongs, and is placed by the backend. Several with the same `slot` are next to each other, in their order. An island with a `slot` that isn't known is left out, and logged.

```
+native app_-new-root widget=dialog title="New Folder" parent=windows:w {
  +view app_-new-content slot=content { … }
  +view app_-new-cancel  slot=cancel  { +native app_-no-root widget=button label="Cancel" }
  +view app_-new-confirm slot=confirm { +native app_-ok-root widget=button label="Create" variant=primary default }
}
```

**No daemon makes the following yet: they are planned**, and what is here may still change. Leave them out of `types` until then.

| `widget` | Props | Islands | Events |
|---|---|---|---|
| `dialog` | `title`, `parent` (the window that it is about), `modal` | `content`, and `confirm`, `cancel`, `danger`, `extra` with only buttons in them. The backend can place these islands, or make buttons of its own from each `native` with `widget=button` in them, and send `!press` for that object | `!cancel`: Escape, or closed in another way. It stays until the object is gone |
| `list-view` | `count`, `selected` (ranges such as `0-2 5`), `multiple`, `item-size` | the items that there are, with their number as `slot` | `!range from= to=`: which ones are needed. `!select selected=`, `!open item=` |
| `scroll-view` | `direction`, `scroll-x`, `scroll-y`, `refreshing` | `content` | `!scroll scroll-x= scroll-y=`, `!refresh` |

### The frame of a text field

If `text-frame` is in `types`, the text daemon draws the text of its fields, and the platform what is around it:

```
+view app_-name-root class="relative flex items-center w-full h-control px-field …" focusable … {
  +native app_-name-frame widget=text-frame class="absolute inset-0 pointer-events-none" focused
  +view app_-name-line … { … }
}
```

A `combo-box` and a `token-field` have the same frame, with `invalid` if what is in it isn't right. The list, its button and the tokens are ours, as what people type has to be in the text daemon, and no
platform has all three with the same behavior. `variant` is none for them.

Its flags are `focused`, `disabled`, `read-only`, `multiline` and `search`, and `variant` is `bubble` in a toolbar, or `inline` if it takes the place of a name while someone changes that. It has no events, gets no pointers, and
says nothing to screen readers. How high fields are, and how far their text is from the edge, is in `look.toml` (`field-padding`). A field with `variant=plain` has no frame.

### Text without its frame

The opposite is `text-edit`. It can be in `types`, too, but isn't a `widget`: it is an object of its own, for browsers, where only an `<input>` gets the keyboard of a phone, autofill and input methods.
The text daemon still draws the frame of a `text-field`, its label and its buttons, and there is one of these where the text would be. Those with `rich` are drawn as always.

```
+text-edit app_-name-edit class="…" value=Ana revision=1 placeholder=Name focusable events="focus,blur,input,keydown" autofocus
!input 0 app_-name-edit value="Ana L" seat=host:seat
```

| Prop | |
|---|---|
| `class` | Its size and paddings, and what its text looks like. It has no background and no border of its own |
| `value`, `revision` | What is in it. That only counts if `revision` is another one than before, as `value` can be older than what someone has typed since |
| `placeholder`, `purpose`, `lang`, `enter`, `capitals`, `font-family`, `aria-label` | As in a [`text-field`](../system/compositor/INPUT.md) |
| `disabled`, `read-only`, `multiline` | Flags |
| `wrap`, `spelling` | `off` and `none` turn that off |
| `autofocus` | It gets the focus when it appears |

- In one line, Enter, Escape, ↑ and ↓ only go to the daemon, with `!keydown`, such as for the list of a `combo-box`. `keys-at-start` are those that do so as well while the
  caret is before all text, such as `Backspace,ArrowLeft` if there are tokens.
- `invalid` is a flag for screen readers. The frame shows it for others.
- `!input value=` says all that is in it, with every change. `!focus`, `!blur` and `!keydown` are those of a view. Enter in a field with one line is only told to the app, as `!change`.
- Messages for the field, such as `.focus` and `.select`, come to it.

What says this in the daemon is [`native.rs`](../services/text/src/native.rs).

## Adding one

A daemon asks `byo_kit::native::Native::has("…")`, and makes one object with the ID that the root of its own drawing would have. What comes back goes through the code for the drawn one. In the controls
daemon, that is in [`native.rs`](../services/controls/src/native.rs).
