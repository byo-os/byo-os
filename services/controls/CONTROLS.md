# Controls

The controls daemon draws these for every app, so they look and work the same everywhere. There
is more about [alerts and confirmations](ALERTS.md), [dialogs](DIALOGS.md), [buttons](BUTTONS.md), [lists and tables](LISTS.md), and the [tabs of a window's documents](TABS.md).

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
| `checkbox`, `switch` | `label`, `checked`, for a `checkbox` also `checked=mixed` if it stands for several things and only some of them are on: a press then turns on all. A switch does something at once | `!change checked=` |
| `radio-group` | `options`, `value`, and `inline` to have them next to each other | `!change value=` |
| `segmented` | the same, for a few short ones | `!change value=` |
| `select` | the same, as a menu, with a `placeholder` and [`icons`](#icons) | `!change value=` |
| `tabs` | the same. Each page is in a slot with the name of its value | `!change value=` |
| `slider` | `min`, `max`, `step`, `value`, `label`, `mark`, `plain` without a text | `!input` and `!change value=` |
| `stepper` | `min`, `max`, `step`, `value`, and a `unit` such as `" px"`. `plain` without the number, next to a field that has it | `!change value=` |
| `progress-bar` | `value`, `max` (1), `label`, `detail`, `state=paused` or `error`. Without a `value`, it only shows that something goes on | |
| `dial` | as a `slider`, for what has a knob on a device. See [below](#dials) | `!input` and `!change value=` |
| `spinner` | `label`, `size`, `paused`. It turns while something goes on that takes no more than a few seconds, or has no space for a `progress-bar` | |
| `status-light` | `state`, `label`, `size`. See [below](#status-lights) | |
| `help-button` | `url`, such as `help:notes#write-a-note`. A round button with a question mark | `!press url=` |
| `hyperlink` | `label`, `url`, `icon`, `visited`, `size`, `variant=term`. See [below](#links) | `!press url=` |
| `share-bar` | `options`, `total`, `legend`, `label`, `detail`, `size` (`sm`, `md`, `lg`), `selectable`, `value`. See [below](#shares) | `!change value=` |

All of them can be `disabled`, and have a `class` for where they are. `select`, `segmented`, `tabs` and `stepper` are as
high as [buttons](BUTTONS.md), and have the same `size`: `sm`, `md`, `lg` or `xl`. `options` has one per line,
as `value=label`. In those of a `select`, a line that is only `-` is a separator in the menu.

If the app says a `value` or `checked`, only it can change that: it answers `!change` with a patch.
Otherwise they remember by themselves, and begin with `default-value` or `default-checked`.

All of them can be used with [keys](#keys).

Each object is on a phone or a desktop by itself, as an app can have one window on a phone and another on its monitor. The daemon knows it from `device` in
`?expand`, and is asked again if that changes, such as when a window is [handed over](../DEVICES.md#handing-over). Apps don't have to say anything.

On a [phone](../PHONES.md), `segmented` and `tabs` whose options don't fit next to each other are a button with a menu of them, like a
`select`. The app gets the same `!change`.

## Looks

What they look like is up to the [theme](../../assets/themes/THEMES.md): the daemon only says `skin-button skin-button-hover`, and the
compositor knows which classes that is. Whatever is in `class` comes after that. Some things in the `appearance` object change how
they are made: with `switch-look=radio`, a `switch` is two radio buttons, On and Off, with `segmented` the same as
two buttons that touch each other, with `check` a checkbox, and with `button` a button with a light, which stays down while it is on. One with a `label` is a
checkbox instead of the first two. With
`group-look=etched`, the title of a `form-group` is in the line around it, and there are no lines between rows. With `tab-look=folder`, tabs
stick out of the page, and with `stepper-look=stacked`, the buttons of a `stepper` are arrows above each other. With `scroll-bars=always`,
the bars of a `scroll-view`, and so of lists, have their own space, as with `scrollbar=classic`. While there is nothing to
scroll, neither the bars nor that space are there: they come at once, and go half a second after everything fits.
With `scroll-bar-side=left`, vertical ones are at the left of the content.
With `scroll-arrows`, they have buttons, one at each end (`ends`), both after the track (`together`), or both on a thumb that is always equally long (`thumb`), with more at the ends of the track that go there.

On another platform, some controls can be widgets of that instead of our drawings, with the same props and events for apps. What the daemon and the
platform say to each other then is in [`WIDGETS.md`](../../platforms/WIDGETS.md).

Buttons of such bars go on by a line, and a press on the track by a page, as long as they are held. The middle button, or Shift, goes
where one presses.
A `slider` is filled up to its value from the left, or from another value with `from`, such as `from=0` for −100 to 100.
A `slider` with up to 20 steps has a line for each of them if the theme has any, and `ticks=11` says how many, or `ticks=0` that there are none.
`mark` is a value that has a line on the `slider`, such as the one that is recommended. What is dragged close to it stays there, and arrow keys stop at
it, also if it isn't one of the steps.

### Labels in two languages

Labels can have a [second language](../localization/LOCALIZATION.md#labels-in-two-languages). The app does nothing for that. If it has a reason to, such as for the name of a
person, it can say so for one control: `second=none`, or `second=lg` for another size (`xs`, `sm`, `base`, `lg` or `xl`). Large buttons, and labels of rows, have the other
language below the first one. Everywhere else, it is after that. What comes second is never read aloud, and has the skin `second-label`.

## Keys

Tab goes to text fields and lists, and also to buttons and all controls here if someone has turned on “Keyboard navigation”
(⌃F7), see [`INPUT.md`](../../system/compositor/INPUT.md#controls). What has the focus has a ring (`skin-button-focus`,
`skin-select-focus`, `skin-focus-ring`). Pressing a control doesn't give it the focus, so a text field next to it keeps that,
unless the control is in something `focusable`, such as the body of a window.

| | Keys |
|---|---|
| buttons, `help-button`, `hyperlink`, `checkbox` | Space, when it is released. Escape before that lets go of it. Enter, if the window has no default button |
| `switch` | Space or Enter |
| `select` | Space, Enter, up or down open its menu |
| `radio-group`, `segmented`, `tabs`, the bar of a [`tab-view`](TABS.md) | arrows |
| `slider`, `stepper`, `dial` | arrows, ten steps with Page Up and Down, the ends with Home and End |

With a [controller](../controllers/CONTROLLERS.md#without-a-game), arrows go past a slider or stepper until someone presses Enter on it (`focus-enter`), and leave the others at their ends.

A slider follows the pointer at once, also if the app is slow to answer `!input` and `!change` or doesn't. 0.6 seconds after the last of them, the `value` of the app counts again.

Each is a single stop. So is a `button-group` or a [`toolbar`](TOOLBARS.md): left and right go to the other controls in it. What
is `disabled` is left out. Apps get the same events as with a pointer. A window with a default button handles Enter itself, in a
`keydown` of its body, which hears of it before the button that has the focus is pressed.

## What they are

The views of a control say what it is, with the names of ARIA: `role=switch aria-checked=true`. So whoever shows them, such as a
[page in a browser](../../platforms/web/README.md), can tell that to a screen reader. The compositor on a computer ignores these props.
`aria-label` of a control is its name for those who can't see it. Without one, it is the `label`, or the `tooltip` of a toolbar button that only has
an icon. A new control needs a `role`, and its state next to it. `aria.rs` has the functions for that.

## Scrolling

What scrolls is a `scroll-view`, so it has the scroll bars of the theme:

```
+scroll-view page class="w-full flex-1 min-h-0 flex-col gap-3 p-5" events=scroll { +view … }
```

It is used like a view with `overflow-y-scroll`, with the same `class`. To make one of such a view, change its type, and leave out
the `overflow-` class:

- Classes about what is in it (`flex-col`, `flex-row`, `flex-wrap`, `gap-…`, `items-…`, `justify-…`, and paddings, also `pb-safe-…`)
  count for the content, so paddings scroll with it. All others, such as sizes, colors, borders and corners, are for what is
  around it. A skin with paddings is there, too, so these don't scroll.
- It is as high as its content, up to a `max-h-…`, or as high as `flex-1 min-h-0`, `h-full` or `h-40` say.
- `hidden` is as with a view.
- `direction` is `vertical`, `horizontal` instead of `overflow-x-scroll`, or `both`.
- `.scroll-to`, `.scroll-by`, `scroll-x`, `scroll-y` and `default-scroll-y` are as with a view, and `.reveal` works for all that is in it.
- `events` can have `scroll` and `resize`. `!scroll` has `scroll-x` and `scroll-y`, and `!resize` has `width`, `height`,
  `content-width` and `content-height`. Without `events`, it sends both.
- For other events, `focusable`, `cursor`, `background-color` and other props of views, put it into a view that has them.
- Patches are for the new type, too: `@scroll-view page class=…`. The scroll position stays.
- With `covered`, something lies on top of its edges, such as a toolbar that one can see through. The content still begins at the
  edge, but the bars are only in its [safe area](../../system/compositor/SAFE_AREAS.md). Say how much is covered with `safe-area`
  on a view around it.
- To have padding around what is in a window, give it to the `scroll-view`, and not to a view around it, so that the bars are at the
  edge of the window. If other things next to it need the padding, too, it can go over that:
  `class="flex-1 min-h-0 -mx-dialog px-dialog"` in a view with `p-dialog`.
- `fits` says that the [window is as high as its content](../windows/WINDOWS.md#windows-as-high-as-their-content), and this is what scrolls
  in it. If there is more in it, a bar that takes space waits for a moment, as the window probably gets higher.
- How far one can scroll over the ends is up to `overscroll` in the `appearance` object.
- `scrollbar` is `modern`, `classic`, or `none` for no bars. Leave it out, so that the theme decides.

### Scroll bars by themselves

What scrolls something that isn't a view, such as the engine of the browser, can have a `scrollbar` of its own. It is an ordinary one of the theme, and lies at the edge of the
view that it is in:

```
+scrollbar down direction=vertical covered
.scrolled down position=120 content=4000 viewport=600       it is there now
!scroll 0 down position=340                                 someone wants it there
```

`.scrolled` is for each step, as it isn't an expansion like changing props. It makes the bar appear for a moment, if the theme has such bars. `!scroll` only
says what someone wants: whoever scrolls answers with `.scrolled`. With `corner`, there is another bar that it has to leave space for.

### Pull to refresh

With `refreshes`, people can pull the content down at its top, with a finger or a touchpad, to have the app look for something new:

```
+scroll-view page refreshes { … }
!refresh 0 page seat=compositor:seat
→ @scroll-view page refreshing          it is busy
→ @scroll-view page ~refreshing         it is done
```

While it is `refreshing`, there is a small sign above the content. If the app doesn't say so within a second, the sign goes away. Lists take
both props, too. As a mouse can't pull, there has to be a button or a menu item that does the same.

## Settings

Settings and dialogs are made of groups with rows, which look the same everywhere, and as the theme wants:

```
+form-group reading title="Reading" note="What is on websites stays as it is." {
  +form-row size label="Text size" note="100 %" { +slider scale plain … }
  +form-row contrast label="More contrast" { +switch high … }
  +form-row theme label="Theme" stacked=auto { +view themes … }
  +form-row about { +text … }
}
```

| Type | Props |
|---|---|
| `form-group` | `title`, `note` for all of it, `footer` for a hint below it, `order`, `plain`, `hidden`, `class` |
| `form-row` | `label`, `note`, `icon` with names for an [`icon`](../icons/ICONS.md), `hidden`, `disabled`, `stacked`, `movable`, `with`, `class` |

- What is in a row is at the right, and there are lines between rows. One can have several things next to each other. Without a
  `label`, what is in it has all of the width.
- `stacked` puts it below the label, and `stacked=auto` only if there are less than 448 px, for something wide. All others do that
  below 288 px. On a phone, what is wider than about half of the row also goes below the label. As in [classes](../../system/compositor/THEME.md#classes-for-some-sizes-only), the closest `@container` counts.
- A click on the label changes the `switch` or `checkbox` that is directly in the row, if there is only one. Controls of this
  daemon without a `label` or an `aria-label` are called like their row, for screen readers.
- `disabled` only makes the label faint. The control needs its own.
- There is no space around a group. Those below each other should be in something with `gap-5`.
- Rows belong directly into a group. In something else, the first one has a line above it, too.
- `plain` is a group without a box, lines and most of the space, for something that has its own.

### Rows in an order that people choose

Rows with `movable` have a grip at their end. People drag them by it, or by the label if there is no switch in the row, and the
others make space. ↑, ↓, Home and End do the same if the grip has the focus.

```
+form-group languages title="Languages" order="english\njapanese\nadd" {
  +form-row english label="English" movable { … }
  +form-row japanese label="Japanese" movable { … }
  +form-row add label="Add language" { … }
}
!reorder 0 languages order="japanese\nenglish" item=japanese
```

- `order` has the IDs of rows, each in a line. Those that aren't in it come first. Those in it that aren't `movable` have to be
  before or after all of the others, and stay there.
- `!reorder` says the new order of those that are `movable`, and which one was moved. They are there already, so an app only has to
  keep it. It should have the same `order` afterwards, or else set another one.
- IDs have to stay with what the rows are about, instead of being places in the list.
- `with=english` belongs to that row, comes after it, and moves with it.
- In Rust, there are `byo_kit::form::{card_in_order, movable_row, reordered}`.

## Icons

The options of a `select` can have icons, which are in the menu and next to the one that is chosen:

```
+select web value=a:browser options="a:browser=Browser
a:other=Other" icons="app:browser sf:app.fill
app:other sf:app.fill"
```

`icons` has a line for each option (not for separators), in the same order, which is empty if it has none. In it are names as for an
[`icon`](../icons/ICONS.md), or a picture such as `$img(3)`. They are 16 px large.

## Dials

```
+dial gain label=Gain min=-12 max=12 from=0 mark=0 step=0.5 unit=" dB" default-value=3
!input 4 gain value=3.5
!change 0 gain value=3.5
```

Someone turns it by dragging up or right, which is an eighth as fast with Shift, or presses the scale around it. Arrow keys go a step. A double click goes back to
`mark`, if there is one.

| Prop | |
|---|---|
| `min`, `max`, `step`, `value`, `default-value` | 0, 100 and 1 if they don't say. With `step=0`, it goes anywhere |
| `from` | Where the arc begins, such as in the middle for left and right. Otherwise it is `min` |
| `mark` | The usual value |
| `ticks` | How many lines there are around it, if it has lines |
| `unit`, `plain` | What is after the number below it, or no number |
| `endless` | It goes around, as for a direction: 360 is 0 again |
| `size` | `sm`, `md`, `lg` or `xl` |

With `dial-look=ticks` of the theme, there are lines around it instead of an arc.

## Status lights

```
+status-light server state=good label="Connected"
```

`state` is `good`, `warning`, `bad`, `info`, or `off` for what isn't used. If `appearance` has `differentiate-without-color` (Settings > Accessibility), they are signs of
different shapes: a circle with a check mark, a diamond with “!”, a square with “×”, a circle with “i” and a ring with a line. On screens without colors, they are always different shapes. Screen readers hear
“Connected, OK”, unless there is an `aria-label`. Still, the `label` should say what is the matter, as nobody knows what a light is about otherwise.

Whatever else shows something only with a color should follow `differentiate-without-color`, too.

## Links

```
+hyperlink site label="Our website" url="https://example.org"
!press 0 site url="https://example.org"
```

It looks as in a browser, or as the theme wants. The app opens the `url`, such as with `?open` of [`byo-apps`](../apps/APPS.md), and says `visited` if it
wants that to be seen. `variant=term` is for a word that is explained when one presses it. Themes of old systems show those in their way, as
“Mountain View Studio” does.

It isn’t called `link`, as that is what [connected devices](../devices/DAEMON.md) have.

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
after `!back`. One can be in the content of another, for three columns or three steps.

If the window has a toolbar above it, that is where the button and the title belong, instead of in another row:

```
+toolbar bar window=w class="w-full h-safe-top-or-toolbar px-safe-top-or-toolbar" { … }
+navigation-view mail toolbar=bar title="Inbox" sidebar-title="Mailboxes" showing=content { … }
```

They are at the start of the toolbar while there is only space for one page, and gone otherwise. `title` is that of the content, and
`sidebar-title` that of the sidebar. The title has to be that of the page, not the name of the app. If it is long, it is cut off, and
things in the toolbar that don't fit go into its menu, as always. Several views in each other can name the same toolbar. The innermost page
that one sees counts. One that is directly in the sidebar of another has to say so with `inside=sidebar`.

An app that knows better than that what there is space for says it with `panes`: `both`, `sidebar` or `content`.
Then there is only a button to go back with `toolbar`. Other such apps have one in their toolbar, which has to do the same as `!back`.

If there is only space for one, the content slides over the sidebar, and away again, when `showing` or `panes` changes. Nothing
moves if only the width changes. While pages move, they are cut off where the corners of the window are round. With reduced motion, the content only fades. The page that is away is hidden, so
it gets no focus or pointer, and isn't laid out.

People can also go back

- with two fingers on a touchpad that move to the right. The page follows them. If nothing below the pointer can scroll
  sideways any further, that is about pages, and otherwise about what scrolls. A few pixels up or down at the start don't matter.
  Objects with `scroll` in their `events` have to answer `handled=false` for what they don't use.
- with a finger on the screen, from the left edge of the view. On a [phone](../PHONES.md), it is from the left 24 px of its screen, wherever the
  view is, and a mouse can do it, too,
- with ⌘[ or Ctrl+[, if the focus is in it,
- with the button at the side of a mouse.

All of these are a `!back`, once, when it is decided. The app then says `showing=sidebar`, as always, and what people see already
isn't shown again. If it doesn't within 1.5 seconds, as it may have to ask something first, the page comes back. If
several are inside each other, the innermost that can go back does. With `can-go-back=false`, there is nothing to go back to, although the
content is all that there is to see. If it is the other way round, and the sidebar is about something in the content, say
`first=content`.

`route` says where someone is, as an address such as `/folders/12`, and `!navigate` asks the app to go to one. Those that are only for the layout are `private`. See
[`ROUTES.md`](../../platforms/ROUTES.md).

### Tabs at the bottom

On a phone, the entries of the `source-list` in the sidebar can be tabs at the bottom instead of a page of their own. `compact` says what the app
wants: `pages` (the default), `tabs`, or `auto` for tabs if there are two to five entries that all have an icon.

- Each entry has its `icon`, `label`, and `count` or `badge`. Headings are left out. If there are more than five, or some with a `level`, the first
  four are tabs, and the last tab is More, which shows the sidebar. What someone chooses there has a button that goes back to it, without a `!back`. Going from one tab to another moves nothing; only what comes from More slides in.
- Pressing a tab sends the `!select` of the list. The tabs follow whatever the app changes in the list, also `selected`. `showing`
  doesn't matter then: the content is there if something is selected.
- The list is the one directly in the `navigation-view`, or the only one of the app. If there are several, say which with `tabs=<id>`.
- All entries have to be there, and to have a `label`. Otherwise, or without such a list, there are pages. If several `navigation-view`s
  are in each other, one of them has the tabs: the outermost, or one that is `inside=sidebar` of it.
- With `panes`, the app still decides what is there. It gets the same `!select`, which has to lead to `panes=content`, and a `!back` for
  More, which has to lead to `panes=sidebar`. If it started with the sidebar, it gets a `!select` for what is selected once there are tabs.

What people choose in the settings counts more: `navigation-tabs` in the domain `sidebars` is `tabs` or `pages` for all apps, and
`org.example.App=tabs` for one of them, with spaces between them. That is its `app-id`.

### Sizes

People can drag the line between the two, and double-click it for the usual width.

| Prop | Meaning |
|---|---|
| `sidebar-width` | the usual width, 240 px |
| `min-sidebar-width`, `max-sidebar-width` | 0.7 and 1.8 times that. It also leaves two fifths of the space to the content |
| `content-width` | with `panes=both`, it is the content that has a width, and the sidebar gets the rest. Nobody can change it then |
| `resizable=false` | nobody can change it |
| `name` | what the width is remembered as, in the settings domain `sidebars`: the app ID, and something after a `/` if an app has several |
| `side=right` | it is at the other side |
| `collapsed` | it is closed. As with others, this only counts when it changes |
| `first=content` | people start with the content, and go back to it from the sidebar |
| `can-go-back=false` | the content is shown alone, but there is nothing before it |
| `toolbar`, `sidebar-title`, `inside` | where the button to go back and the title are, [see above](#navigation) |
| `compact`, `tabs` | [tabs at the bottom](#tabs-at-the-bottom) of a phone |
| `collapsible` | it also closes if someone drags the line far to the side. Only say so if there is a button to open it again |

A button that `toggles` it opens and closes it, without the app doing anything:

```
+navigation-view split name=org.example.App panes=both collapsible { ::sidebar { … } … }
+button tb-side name=side icon="sf:sidebar.left fd:sidebar-show" label="Sidebar" toggles=split
!change 0 split collapsed=true seat=compositor:seat
```

In a toolbar, it isn't there while there is only space for one page, as the button to go back leads to the sidebar then.
`.toggle split` does the same, for menus. The app gets `!change` for both, and also if someone closes it with the
line. The content is laid out along while it opens and closes, unless someone wants reduced motion, and what is in the sidebar
doesn't get narrower, but moves out of sight. With `panes`, the content gets the upper corner of the window as its
[safe area](../../system/compositor/SAFE_AREAS.md) as soon as the sidebar is closed.

The sidebar has a line at its edge, but its background is up to the app. What one chooses from there is a
[`source-list`](LISTS.md#lists-of-a-sidebar). It has `p-sidebar` around its rows, so what is above and below it, such as a field to
search in, needs `px-sidebar`, and no other padding. Text that isn't in a control has `px-side-item` in addition, as the rows do. Then
all is in line in all themes.

What is around it counts, not the window (672 px). For everything else that depends on that, there
are [classes](../../system/compositor/THEME.md#classes-for-some-sizes-only).
