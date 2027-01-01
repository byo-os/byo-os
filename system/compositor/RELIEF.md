# Relief

Views can be raised from what is below them, or pressed into it, and are lit then, with the material of our
icons. Ordinary buttons are, with `relief-[0.1]`, which one hardly notices. The buttons of windows and those in toolbars,
menus and the dock are [bubbles](#bubbles), and all else is flat:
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
| `mirror` | `mirror-25` | how much the edge of something raised, or a bubble, mirrors what is around it, up to 1 (100 in the class) |
| `bubble` | `bubble`, `bubble-40` | how much a view looks like a soap bubble, up to 1 (100 in the class) |
| `ripple` | `ripple`, `ripple-50` | how much what is behind a view is bent by [ripples](#ripples), up to 1 (100 in the class) |
| `film` | `film-60` | how strong the colors of a bubble are, up to 1 (100 in the class) |
| `cross` | `cross-35` | the background, relief and bubble are a [cross](#crosses), whose arms are as wide as this part of the view, up to 1 (100 in the class) |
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

The light leans to the pointer if it is within 240 px, but not with `reduced-motion`. One only sees that at the
edge. The face keeps its color, so that something below the pointer has one look, however close it is to the middle.

## Bubbles

`bubble` is that of our emoji 🫧: clear, with a film in all colors that is the strongest at the edge, and a bit
brighter towards the lamp at the upper left. The colors move a bit with the pointer, as the light does. It is
drawn over the background, and doesn't need one. It is made for `rounded-full`, but follows any corners, and how
wide the film is depends on the shorter side. What is in the view is on top of it, so leave some space at the edge.
Buttons in the toolbar of Files have it, and only an outline if they can't be used
(see [`BUTTONS.md`](../../services/controls/BUTTONS.md)). Large ones, such as menus, only have it in the 15 px
next to the edge, and are plain inside. In the dark the film is
deeper, as one only sees the light that it reflects, and all of a bubble is fainter, as light stands out more there
(`bubble_strength` in `relief.rs`). What has a strong color can make up for that with `dark:bubble-250`.

With `mirror`, a bubble reflects what is up to 150 px away in all directions: what is right next to it
is squeezed into the rim, and what is farther away gets more space towards the middle, along a hyperbola. That is
the strongest at the rim and gone in the middle, where one looks right through it (Fresnel). It is light that is
added, except that something bright, which has no room for more, takes on the color instead.
A large one that is bright takes on colors as pastels, but only a part of how dark something is, as text next to
a menu would look like dirt on its edge.
Large ones show it sharper, and gray things as well. It is blurred by 2 px, and by 1 px
if there is a `backdrop-blur`, which is only for what is behind.
With a light theme, all of that is much fainter (`REFLECTION_IN_LIGHT` in `group.wgsl`), as colors stand out on white.
A bubble can have up to `mirror-200`, and `film-60` makes the film fainter, so that one sees more of what it reflects.

It can only mirror what is drawn before it, so a toolbar has to come after what is below it, as in a
`flex-col-reverse`. Buttons next to each other don't reflect each other, but what is around all of them, which is
captured once for them.

With `matte=true`, nothing in an object mirrors, unless something in between has `matte=false`. The film of bubbles is also fainter there, and only at their very edge. The window daemon does
that to all windows but the active one.

## Crosses

With `cross`, a view looks like a cross instead of a box, such as the one for directions on a [controller](../../services/controllers/CONTROLLERS.md): its
background, `relief`, `bubble` and `mirror`. Round corners are those of the arms. Borders, edges, gradients and shadows are still those of a box, and
what is in it isn't cut off. The color of its background doesn't change smoothly.

## Ripples

`ripple` bends what is behind a view as if there were water with waves in between, which catch a bit of light.
Menus and the dock have it with a blur, which reflections don't get: one sees that there is something behind them, but it has no
shape that would get in the way of reading. Most of that is up to the background, which should be rather opaque. The waves
don't move. It is an [effect](LAYERS.md#effects) like `backdrop-blur`, and works with or without a bubble.

## How it works

`src/render/relief.rs` and `relief.wgsl`. The background is drawn as always. A material on the same view
draws only how it changes: it makes the edge darker, and adds light. That is one quad for each view with
relief.

`mirror` is an [effect](LAYERS.md#effects), as `backdrop-blur` is, and uses the same picture of what is behind.
But it looks at what is next to the edge, and only on the steep part of it that faces away from the lamp. It costs as much as blurring
does. It shows the most on something dark. [Bubbles](#bubbles) have it, too, in their own way.
