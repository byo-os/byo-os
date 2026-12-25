# Views, layers and effects

Views decide where things are. Layers decide what they are drawn into. The two
are independent: a layer never takes anything out of the object tree, the
layout or event bubbling.

## Where a layer is decides what it is

| Parent | The layer is |
|---|---|
| none, or a `window` | a plane in 3D space, with materials and 3D transforms |
| a `layer` with `transform-style=preserve-3d` (class `transform-3d`) that is a plane itself | a plane that moves with that one |
| a `view`, or any other `layer` | a node in the layout, like a view, but drawn on its own |

A nested layer takes the same layout props and classes as a view. Without a size
it is as large as its content. A plane is 1280x720 without a size. A layer that is
moved in the tree changes accordingly.

Material props and 3D transforms only have an effect on planes, and those below
only on views and nested layers.

## Effects

They apply to a view or nested layer with everything in it, as one. A view that
has one is drawn like a nested layer.

| Prop | Class | Meaning |
|---|---|---|
| `opacity` | `opacity-50` | 0 to 1 |
| `backdrop-blur` | `backdrop-blur-md`, `backdrop-blur-[10px]` | blurs what is behind (standard deviation in px) |
| `backdrop-saturate` | `backdrop-saturate-150` | 1 leaves colors as they are |
| `refraction` | `refraction-[30]` | how far the edge bends what is behind, in px |
| `bevel` | `bevel-[24]` | how wide that edge is, in px (16) |

All can have transitions. "Behind" is what the same drawing has so far. In a view
with `opacity`, that is only what is in the view, as in CSS. In the window, it
includes planes.

## How it works

`src/render/group.rs` and `src/render/backdrop.rs`.

- There is one layout. Bevy lays out and picks nested layers together with
  everything around them, in the coordinates of the window.
- After layout, `arrange_groups` gives every node the camera of the innermost
  group that it is in. A group's camera draws into a texture that covers only what
  is in the group. A stand-in at the group's place in the paint order draws that
  texture into the parent.
- Glass needs to know what is behind it. Our `ui_pass` replaces Bevy's: it stops
  before glass, blurs what is there into a texture, and goes on.
- Pieces of glass share such a stop, unless one covers something that was drawn
  after it. These levels come from paint order and overlap. There are at most 3
  per drawing; glass beyond that sees what the last stop has.

To add an effect, add a field to `Effects`, pass it on in `GroupParams`, and use
it in `group.wgsl`.

## Limits

- Every group is drawn again in every frame that is drawn, even if nothing in it
  has changed.
- Blur on glass in a group that is transparent itself shows some of the sharp
  picture as well.
- `rounded-*` with different horizontal and vertical radii counts as circular for
  the shape of glass.
- Children are not cut off at rounded corners.
