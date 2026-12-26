# Controls

The controls daemon draws these for every app, so they look and work the same everywhere. There
is more about [buttons](BUTTONS.md) and [lists and tables](LISTS.md).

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
| `select` | the same, as a menu, with a `placeholder` | `!change value=` |
| `tabs` | the same. Each page is in a slot with the name of its value | `!change value=` |
| `slider` | `min`, `max`, `step`, `value`, `label`, `plain` without a text | `!input` and `!change value=` |
| `stepper` | `min`, `max`, `step`, `value`, and a `unit` such as `" px"` | `!change value=` |
| `progress-bar` | `value`, `max` (1), `label`, `detail`, `state=paused` or `error`. Without a `value`, it only shows that something goes on | |

All of them can be `disabled`, and have a `class` for where they are. `options` has one per line,
as `value=label`.

If the app says a `value` or `checked`, only it can change that: it answers `!change` with a patch.
Otherwise they remember by themselves, and begin with `default-value` or `default-checked`.

The new ones can be used with the keyboard: Space for switches, arrows for what has several, and
Page Up and Down, Home and End for steppers.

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
