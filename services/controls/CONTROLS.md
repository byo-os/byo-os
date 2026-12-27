# Controls

The controls daemon draws these for every app, so they look and work the same everywhere. There
is more about [alerts and confirmations](ALERTS.md), [buttons](BUTTONS.md), [lists and tables](LISTS.md), and the [tabs of a window's documents](TABS.md).

```
+switch wifi label="Wi-Fi" checked
+radio-group look options="light=Light
dark=Dark
auto=As it is outside" value=auto
+stepper copies min=1 max=99 value=2
+progress-bar copying label="Copying 12 files" detail="3 of 8 GB" value=3 max=8
!change 0 look value=dark seat=compositor:seat
```

| Type | Props | Tells the app |
|---|---|---|
| `checkbox`, `switch` | `label`, `checked`. A switch does something at once | `!change checked=` |
| `radio-group` | `options`, `value`, and `inline` to have them next to each other | `!change value=` |
| `segmented` | the same, for a few short ones | `!change value=` |
| `select` | the same, as a menu, with a `placeholder` and [`icons`](#icons) | `!change value=` |
| `tabs` | the same. Each page is in a slot with the name of its value | `!change value=` |
| `slider` | `min`, `max`, `step`, `value`, `label`, `plain` without a text | `!input` and `!change value=` |
| `stepper` | `min`, `max`, `step`, `value`, and a `unit` such as `" px"`. `plain` without the number, next to a field that has it | `!change value=` |
| `progress-bar` | `value`, `max` (1), `label`, `detail`, `state=paused` or `error`. Without a `value`, it only shows that something goes on | |
| `share-bar` | `options`, `total`, `legend`, `label`, `detail`, `size` (`sm`, `md`, `lg`), `selectable`, `value`. See [below](#shares) | `!change value=` |

All of them can be `disabled`, and have a `class` for where they are. `select`, `segmented`, `tabs` and `stepper` are as
high as [buttons](BUTTONS.md), and have the same `size`: `sm`, `md`, `lg` or `xl`. `options` has one per line,
as `value=label`.

If the app says a `value` or `checked`, only it can change that: it answers `!change` with a patch.
Otherwise they remember by themselves, and begin with `default-value` or `default-checked`.

The new ones can be used with the keyboard: Space for switches, arrows for what has several, and
Page Up and Down, Home and End for steppers.

## Looks

What they look like is up to the [theme](../../assets/themes/THEMES.md): the daemon only says `skin-button skin-button-hover`, and the
compositor knows which classes that is. Whatever is in `class` comes after that. Two things in the `appearance` object change how
they are made: with `scroll-bars=always`, those of a `scroll-view` have their own space, as with
`scrollbar=classic`, and with `scroll-arrows` buttons at their ends, too, which scroll as long as they are held.

## Icons

The options of a `select` can have icons, which are in the menu and next to the one that is chosen:

```
+select web value=a:browser options="a:browser=Browser
a:other=Other" icons="app:browser sf:app.fill
app:other sf:app.fill"
```

`icons` has a line for each option, in the same order, which is empty if it has none. In it are names as for an
[`icon`](../icons/ICONS.md), or a picture such as `$img(3)`. They are 16 px large.

## Shares

What something is made of, such as what is on a disk, or how much memory is used for what:

```
+share-bar disk label="Disk" detail="156 of 512 GB" total=512 legend options="apps=96 blue Apps
photos=60 orange Pictures"
```

- Each option has an amount, a color and a label. Colors are `blue`, `orange`, `purple`, `green`, `pink`, `yellow`,
  `teal`, `red`, `gray` and `accent`, or `auto`. They fit to each other, in light and dark.
- What is left of `total` is empty. Without it, the parts fill the bar.
- With `selectable`, someone can choose one, and the others fade. `!change` has its name, or nothing if none is chosen
  any more.
- `legend` says what is what below the bar. Without it, the app does that itself.

## Pages

```
+tabs info options="general=General
sharing=Sharing" {
  ::general { … }
  ::sharing { … }
}
```

All pages exist all the time. Those that aren't shown are only hidden, so they are as they were
when someone comes back.

## Navigation

A `navigation-view` has a sidebar next to the content if there is space for both, and otherwise
only one of the two, with a button to go back, as on a phone:

```
+navigation-view mail title="Inbox" showing=content class="w-full h-full" {
  ::sidebar { +list-view folders … }
  +list-view messages …
}
!back 0 mail seat=compositor:seat
→ @navigation-view mail showing=sidebar
```

`showing` is `sidebar` or `content`. It only matters while it is narrow, so an app always sets it,
no matter how wide the window is: to `content` when someone chooses something, and to `sidebar`
after `!back`. `sidebar-width` is 240 px. One can be in the content of another, for three columns
or three steps.

What is around it counts, not the window (672 px). For everything else that depends on that, there
are [classes](../../system/compositor/THEME.md#classes-for-some-sizes-only).
