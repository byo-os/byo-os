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
| `mirror` | `mirror-25` | how much the edge of something raised mirrors what is around it, up to 1 (100 in the class) |
| `surface` | | `chrome` or `content`: what everything in a view belongs to, until one in it says otherwise |
| | `chrome:relief-2` | any class, only in `chrome` |

- It needs a background color, and has the corners of the view. `relief` can have transitions, so what
  is pressed can go down and spring back.
- Buttons and selects of the controls daemon use `chrome:`. So the same `button` is raised in a
  toolbar and flat in a form, and no app has to ask for it.
- What is raised has a small shadow, unless it has another `box-shadow`. It is fainter in the light.

## The look

It is measured from the Nudge icons. One lamp is at the upper left. Edges that face it are a bit brighter
(15% at most), and those that face away much darker (62%), in the hue of the view: it is the shade that
makes something look raised, and lines of light would only look drawn. What is between them isn't flat
either, but changes by 5% to each side. The edge is 1.45 times as wide as it is high. There is no outline.

The light leans to the pointer if it is within 240 px, but not with `reduced-motion`.

## How it works

`src/render/relief.rs` and `relief.wgsl`. The background is drawn as always. A material on the same view
draws only how it changes: it makes the edge darker, and adds light. That is one quad for each view with
relief.

`mirror` is an [effect](LAYERS.md#effects), as `backdrop-blur` is, and uses the same picture of what is behind.
But it looks at what is next to the edge, and only on the steep part of it that faces away from the lamp. It costs as much as blurring
does: nothing more for something that is blurred already, like the dock. So use it for a few things that are on top
of others, not for each button.
