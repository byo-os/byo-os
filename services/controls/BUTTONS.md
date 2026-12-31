# Buttons

```
+button save label="Save" variant=primary
```

| Prop | Meaning |
|---|---|
| `label` | what is on it. Give one with an `icon` or a `sign`, too, for those who can't see that |
| `variant` | `default`, `primary`, `danger`, `ghost`, `bubble`, or `row` for a whole row that can be pressed. That is flat in all themes, also where `ghost` is a raised button |
| `size` | `sm`, `md`, `lg` or `xl`: 20, 24, 28 or 36 px high, as on a Mac |
| `class` | more classes, for where it is and how large |
| `pressed` | a flag: it looks pressed, such as while someone holds its key on the keyboard |
| `icon` | names for [`byo-icons`](../icons/ICONS.md), shown instead of the label in bubbles and groups |
| `sign` | `close` for a cross or `add` for a plus, instead of the label, in the color of text. For closing panels and find bars, as the icon `sf:xmark` can have any color. Not with `variant=primary` or `danger`, or a `tone` |
| `disabled` | |
| `role` | `back` if it goes back to the page before, and does the same as [`!back`](CONTROLS.md#navigation). Then it can be where the system has such buttons. Not for one that goes through a history, to the previous day or so. In Rust, use `byo_kit::split::back` |
| `opens-menu` | a flag: it opens a [`popup`](../popups/POPUPS.md). `!press` comes as soon as it is pressed, so that one can go on to an item and release it there. Leave it out in something that scrolls, as fingers can't scroll from such a button |
| `toggles` | the ID of a [`navigation-view`](CONTROLS.md#navigation) of the same app, whose sidebar it opens and closes. There is no `!press` then |

It sends `!press`, with the `seat` that did it, also if that was with [keys](CONTROLS.md#keys). Otherwise, `from` says [where the button is](../windows/WINDOWS.md#what-was-pressed),
for windows that come out of it.

Buttons that can be pressed have a hairline around them, and a bit more light above than below. It is so faint
that one should hardly notice it. What is pressed, `disabled` or `ghost` is entirely flat.

## In toolbars

In a [`toolbar`](TOOLBARS.md), buttons are bubbles by themselves.

With `variant=bubble`, a button is a [bubble](../../system/compositor/RELIEF.md#bubbles), as in the toolbar of Files. If it
is `disabled`, there is only the outline of that. `tone=accent` or `tone=danger` gives it a color, and
`tone=quiet` makes it darker, for what is less important than those next to it. A [`select`](CONTROLS.md),
a `text-field`, a [`color-well`](../pickers/PICKERS.md#colors) and a [`font-well`](../fonts/FONTS.md#choosing-one) can have `variant=bubble`, too, to be next to them. Several that belong together share one in a `button-group`.

In some themes, bubbles have nothing around them until the pointer is there. With `raised`, they always look like something to
press, such as the keys of the calculator.

On top of pictures, maps and so on, all of these need `solid`, or one can hardly see them. They are nearly opaque then.
A gradient below them, with `skin-toolbar-shade`, also makes the buttons of the window readable. It is as strong everywhere behind
the bar, and only fades below it, so it should be half as high again, such as `h-[150%]` in a view around the bar.
A [`toolbar`](TOOLBARS.md) with `solid` does that for the buttons and groups in it.

A group:

```
+button-group past separators {
  +button back icon="sf:arrow.left fd:go-previous" label="Back"
  +button forward icon="sf:arrow.right fd:go-next" label="Forward" disabled
}
+button-group modes size=sm {
  +button grid icon="sf:square.grid.2x2 fd:view-grid" label="Grid" selected
  +button list icon="sf:list.bullet fd:view-list" label="List"
}
```

| Prop | Of | Meaning |
|---|---|---|
| `separators` | group | lines between the buttons, for those that each do something. Leave them out where one is `selected` |
| `size` | group | `sm` has smaller icons, for more than two or three |
| `disabled` | group | it is only an outline. Buttons need their own `disabled` |
| `class` | group | for the view around them |
| `selected` | button | the one that counts has a bubble of its own. The app decides which one that is |

If all buttons of a group have the icons `fd:go-previous` and `fd:go-next` (or arrows and chevrons to the left and right), it is for going back
and forward. Themes can make these round, with `navigation-look=round`, and also a single Back in a toolbar. So give them these icons, and leave others out of the group.

The buttons are ordinary ones, each with its own events. Text instead of icons works, too.

Bubbles only mirror what is drawn before them, so a toolbar has to come after what is below it, see
[`RELIEF.md`](../../system/compositor/RELIEF.md#bubbles).
