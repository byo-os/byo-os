# Relief

Views can be raised from what is below them, or pressed into it, and are lit then, with the material of our
icons. Only the buttons of windows are. All else on the desktop is flat, toolbars and the dock included:
don't use it for more without a reason.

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
- `chrome:` is for looks that a control only has in the frame of an app, such as a toolbar. Title bars have
  `surface=chrome`. Nothing uses the variant now.
- What is raised has a small shadow, unless it has another `box-shadow`. It is fainter in the light.

## The look

It is the material of the Nudge icons, whose plates are rendered with Blender. The shader has the same
parts, and only the strengths of its lamps are fitted to those renderings:

- The edge is a quarter of a circle, 1.2 times as wide as `relief`.
- Its color goes from a shadow over that of the view to a light one, all in the same hue, by how much it
  faces the lamp at the upper left. What is white has bluish shadows.
- What faces away from the viewer ends in a dark line of that hue. It is about a third of a pixel wide, so
  one doesn't see a line, but the shape is clear on any background.
- There are three lamps and the sky. The main one is close, so the face is a bit brighter near it.

The color of the view is what the middle of its face has in the end. What is pressed in has no line.

The light leans to the pointer if it is within 240 px, but not with `reduced-motion`.

## How it works

`src/render/relief.rs` and `relief.wgsl`. The background is drawn as always. A material on the same view
draws only how it changes: it makes the edge darker, and adds light. That is one quad for each view with
relief.

`mirror` is an [effect](LAYERS.md#effects), as `backdrop-blur` is, and uses the same picture of what is behind.
But it looks at what is next to the edge, and only on the steep part of it that faces away from the lamp. It costs as much as blurring
does. Only the buttons of windows have it: they are black, so it shows there. Elsewhere there is rarely
anything colorful enough nearby to be worth it.
