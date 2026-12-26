# Relief

What belongs to the frame of an app, such as buttons in toolbars and those of windows, is raised and
lit. Content is flat. So one can tell them apart without lines or glass between them, and they look
like they are made by the same people as our icons.

```
+view bar surface=chrome class="flex-row" {
  +button add label="Add"
  +view play class="w-10 h-10 rounded-full bg-danger relief-2"
}
```

| Prop | Class | Meaning |
|---|---|---|
| `relief` | `relief-2`, `-relief-1`, `relief-[1.5]` | how far a view is raised, or pressed in if negative, in px. 0 is flat |
| `surface` | | `chrome` or `content`: what everything in a view belongs to, until one in it says otherwise |
| | `chrome:relief-2` | any class, only in `chrome` |

- It needs a background color, and has the corners of the view. `relief` can have transitions, so what
  is pressed can go down and spring back.
- Buttons and selects of the controls daemon use `chrome:`. So the same `button` is raised in a
  toolbar and flat in a form, and no app has to ask for it.
- What is raised has a small shadow, unless it has another `box-shadow`. It is fainter in the light.

## The look

One lamp at the upper left, as in the Nudge icons. The edge rises like the side of a squircle, 2.75 times
as wide as it is high, and has a clear coat like enamel, with a rough reflection of the lamp. There is no outline: only light and
shade. Flat parts keep exactly their color, so text on them can be read as
well as before.

The light leans to the pointer if it is within 240 px, but not with `reduced-motion`.

## How it works

`src/render/relief.rs` and `relief.wgsl`. The background is drawn as always. A material on the same view
draws only how it changes: it makes the edge darker, and adds light. That is one quad for each view with
relief. It doesn't need a texture, as [effects](LAYERS.md#effects) do, and can't mirror what is around it.
