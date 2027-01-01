# Safe areas

Something can be on top of what an app draws: the buttons of its window, or the bar for fingers at
the bottom. Instead of cutting that off, whoever puts it there says how much it covers, and what
is below decides what to do about that. A toolbar goes next to the buttons, a list scrolls below
the bar, and a picture just fills everything.

```
+view content safe-area="44 0 20 0" safe-corners="88 0 0 0" { … }
```

| Prop           | Meaning                                                                     |
|----------------|-----------------------------------------------------------------------------|
| `safe-area`    | How much is covered at the top, right, bottom and left, in pixels. As with `padding`, 1 to 3 values are enough |
| `safe-corners` | How wide what covers the corners is: top left, top right, bottom right and bottom left. It is as high as the edge that it is at |

These are for what is inside of the view, not for itself. A value can be `inherit`, to change only
the others. With `start` before the values, such as `start 88 0 0 0`, those for the left are about the side where lines begin,
which is the right one in Arabic and Hebrew.

If that changes, it does so at once, or with a transition of its own, such as `transition="safe-area 200ms ease-out"`. All that is inside
moves together then, as above a keyboard that comes or leaves. `all` isn't about it.

## Making space

All that is inside inherits it, no matter which client it is from. So a `file-browser` has the
buttons of the window next to its own, though neither the files daemon nor the app knows where they
are. Views use it with classes:

| Class                                    | Meaning                                           |
|------------------------------------------|---------------------------------------------------|
| `p-safe`, `pt-safe`, `px-safe` …         | Paddings, as large as what is covered             |
| `m-safe`, `mb-safe` …                    | The same for margins                              |
| `top-safe`, `bottom-safe`, `inset-safe` … | And for where something `absolute` is             |
| `px-safe-top`, `pl-safe-top`, `pr-safe-bottom` … | Only what is in the corners of that edge, for a bar that goes next to it |
| `h-safe-top`, `min-h-safe-bottom` …      | As high as what is covered there                  |
| … `-offset-4`                            | That much more, as in `p-4`                       |
| … `-or-4`                                | At least that                                     |

A toolbar that is also right where nothing is covered, and what is below it:

```
+view bar class="w-full h-safe-top-or-toolbar-sm px-safe-top-or-2"
+scroll-view rest class="flex-1" { +view all class="p-4 pb-safe-offset-4" }
```

- Space is only made once: what is in a view with `pt-safe` isn't covered at the top any more, so
  it can have `pt-safe` as well, without a gap that is twice as large.
- On a phone, `h-safe-top-or-…` is what is covered and that height below it, with a padding at the top, as nothing can be next to
  the status bar. So the same toolbar is right there, too.
- It is about props, not about where something ends up. What isn't at the edge shouldn't use these.
  To have others in it know, such as a `file-browser` below a toolbar, put it into a view with
  `safe-area="0 inherit inherit"`.
- Lists make space at their end by themselves (see [`LISTS.md`](../../services/controls/LISTS.md)).

Those that draw by themselves find the same values in the
[`!configure`](../../services/windows/WINDOWS.md#our-buttons-on-your-content) of their window.
