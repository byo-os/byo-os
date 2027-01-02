# Toolbars

A `toolbar` has what an app wants to have at hand, and people can change what is in it:

```
+toolbar bar name="org.byo.Agenda" window=w class="w-full h-safe-top-or-toolbar px-safe-top-or-toolbar" {
  +toolbar-item title label="Title" flexible always { +text heading content="December 2026" }
  +button-group steps label="Go" separators {
    +button back icon="sf:chevron.left fd:go-previous" label="Previous"
    +button next icon="sf:chevron.right fd:go-next" label="Next"
  }
  +toolbar-separator
  +toolbar-item search label="Search" priority=-1 { +text-field find placeholder="Search" }
  +toolbar-space flexible
  +button new icon="sf:plus fd:list-add" label="New event"
  +button print icon="sf:printer fd:document-print" label="Print" hidden
}
```

It is a control like any other: it can be anywhere, at the bottom or in the middle of something, and there can be several.
Its `class` says how large it is, and what is around it. The one above is at the top of a window with
`decorations=overlay`, next to the [buttons of the window](../../system/compositor/SAFE_AREAS.md).

| Prop of a `toolbar` | |
|---|---|
| `name` | What changes to it are saved as. All with the same name have the same things in them. Without it, nobody can change it |
| `window` | The window that it is in, for the one to change it |
| `class` | |
| `place=bottom` | On a phone, it is at the bottom, see [below](#on-phones) |
| `solid` | It is on top of a picture, a map or so, so its buttons are nearly opaque. It has to be there from the start |

## What is in it

- `button` and `button-group`, as [always](BUTTONS.md). They are bubbles here.
- `toolbar-item` for anything else. Titles of files are a [`document-title`](../windows/WINDOWS.md#files-in-titles) in one.
- `toolbar-space`, which is 16 px wide, or takes all that is left if it is `flexible`.
- `toolbar-separator`, a line.

| Prop | Of | Meaning |
|---|---|---|
| `label` | all | what it is called where people choose |
| `sample`, `icon`, `field` | items | [how it looks there](#changing-it). One with `field` can also be [folded](#on-phones) |
| `selected` | items with `field` | something is in the field |
| `name` | all | what it is saved as, if that isn't its ID, such as if that has the number of a window in it |
| `hidden` | all | not there, unless someone puts it there |
| `always` | all | nobody can take it out |
| `flexible` | items, spaces | as wide as there is space |
| `min-width` | items | for flexible ones, in pixels. It is 48, and 120 on a phone |
| `priority` | all | 0. Those with less go first if there isn't enough space |

If there isn't enough space, the last ones go, and there is a button with a menu of theirs. The app doesn't have
to know: it gets the same `!press`. What isn't a button can't be in the menu. The items have the icons of the buttons, a check mark if they are
`selected` or `pressed`, and lines around those of a group. A button in there that opens a `popup` with `at` has it where the item was.

With [keyboard navigation](CONTROLS.md#keys), Tab goes to the first button, and left and right to the others. Text fields in it
are stops of their own, as always.

## Names below them

With `toolbar-look=labels` in [`appearance`](../DESKTOP.md), which people choose in Settings, in the menu of any toolbar, or with a theme, buttons and
groups have their `label` below them, and so do items that aren't `flexible`. Toolbars are 14 px higher then, which `h-toolbar` and `bar-height` know, so
don't write the height as a number. A button that shows its label anyway has none below it. So a `label` should be short, such as “New Note”, and a
group needs one, too. There are none on phones.

## On phones

That is about each toolbar by itself, see [`DEVICES.md`](../DEVICES.md#who-hears-it). One that goes to a monitor with its window looks as it does on any desktop.

- Buttons are larger, and more of them go into the menu, so that a title still has space.
- The button “More” is only there for what has no space. The menus of the app come [from the top of the screen](../PHONES.md#the-status-bar).
- The button to go back, and the title of the page, are at the start of the toolbar if a
  [`navigation-view`](CONTROLS.md#navigation) names it with `toolbar`. That is so in all narrow windows. An app that has a title of
  its own in the toolbar should leave it out then.
- If there is such a title, a `toolbar-item` with `field` and a `label` is folded: there is a button with a magnifying glass in its place.
  Pressing that, or giving the focus to the field with `.focus`, unfolds it. It then has the whole toolbar, and the button to go back, which
  is there on the first page, too, only folds it again. So does going back from a page with a swipe or a key, and another page, unless the focus is still in the field, as what someone types may
  be what changes the title. What is in the field stays there when it is folded. Only the app knows whether there is something, so it should
  say so with `selected` on the item, which the button then is, too. The field needs `grow` in its class, as in `w-36 shrink-0 grow`, to get
  wider. Those that are `flexible` aren't folded.
- With `place=bottom`, a toolbar is as wide as the window, at the end of the column that it is in, and above the safe area. Its classes about heights and
  safe areas don't count then. Everywhere else, it is where the app has it. It has to be directly in a column with the content.

## Changing it

People do that with the right button of the pointer, or from the menu of the app, which sends:

```
.customize bar seat=compositor:seat
```

While that is open, everything in the toolbar can be dragged to another place, or out of it. The rest of what there is
is in a [sheet](../windows/WINDOWS.md#sheets) below, as it would look in the toolbar, and can be dragged into it, or put there with a
click. Arrow keys move what has the focus, and Enter puts it in or takes it out.

Buttons look like themselves there. For a `toolbar-item`, `sample` is a text to show, such as `sample="100 %"`, instead of the
`label`, and `icon` is next to it. With the flag `field`, that is in a text field.

The app isn't told, and goes on as if everything was as it says. The order and what is hidden are in the
[settings](../settings/SETTINGS.md), in the domain `toolbars`:

```toml
"org.byo.Agenda" = ["title", "new", "flexible-space", "steps", "-search"]
```

Those with a `-` were taken out. What is in neither is new in the app, and goes to where that has it.
