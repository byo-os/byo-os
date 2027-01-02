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
| `ripple` | `ripple`, `ripple-50` | bends what is behind like water does, see [`RELIEF.md`](RELIEF.md#ripples) |
| `backdrop-saturate` | `backdrop-saturate-150` | 1 leaves colors as they are |
| `backdrop-invert` | `backdrop-invert`, `backdrop-invert-0` | with `true`, what is behind has its [opposite colors](#opposite-colors) |
| `refraction` | `refraction-[30]` | how far the edge bends what is behind, in px |
| `bevel` | `bevel-[24]` | how wide that edge is, in px (16) |
| `glass`, `glass-tint`, `glass-lines`, `glass-shadow` | `glass`, `glass-60`, `glass-tint-titlebar/45`, `glass-lines-50`, `glass-shadow-[18px]` | a pane of [glass](#glass) |
| `emerge` | `emerge-0` | how much of it has come out of a slot at its top, bent like paper: 0 to 1 |
| `emerge-flat` | | with `true`, it isn't bent on the way, and keeps its width |
| `curl`, `curl-from` | `curl-25` | how far a [page](#pages) has been turned, 0 to 1, and the side that it comes from (`right` or `left`) |
| `clip-corners` | | with `true`, what is in it is cut off where its round corners are. `overflow-clip` alone only cuts off a rectangle. With `rounded-concentric`, only those corners are round that are in a corner of what is around it. It is drawn on its own as long as it has this, so have it only while something in it moves, if that is enough |
| `drop-shadow` | | a shadow of what is drawn, whatever its shape: `0 10px 20px rgba(0,0,0,0.5)` |
| `outline` | | with a `drop-shadow`, lines that follow the same shape |

All but `backdrop-invert`, `emerge-flat`, `curl-from` and the last three can have transitions, such as `backdrop-blur 300ms ease-out`, with which what is
behind gets out of focus. That looks better than something blurred that fades in with `opacity`. "Behind" is what the same drawing has so far. In a view
with `opacity`, that is only what is in the view, as in CSS. In the window, it
includes planes.

### Opposite colors

With `backdrop-invert`, a view shows what is behind it in reverse video, such as for something that is selected, or that flashes when someone
presses it:

```
+view selected class="absolute left-4 top-2 w-32 h-6 backdrop-invert"
```

It has to be in front of what it inverts, so it comes later or has a higher `order`. Its own background and what is in it are on top, and aren't inverted.
White becomes black, and teal a light red. A gray in the middle, whose opposite would be nearly the same, becomes one that is much darker or brighter.

[Without a GPU](SOFTWARE.md), that is the cheapest effect there is: inverting twice is as if nothing had happened, so if such a view moves or goes
away, it is only drawn once more where it was, and nothing behind it is drawn again. Only round corners and what lies on top of it need more. On
a GPU, it needs a picture of what is behind, like glass. Lines can be inverted with [`edges`](THEMES.md#edges).

### Glass

`glass` makes a view a flat pane, such as the frame of a window in a theme, usually with a `backdrop-blur`:

```
+view frame class="rounded-window backdrop-blur-[14px] glass glass-tint-titlebar/45 glass-shadow-[18px]"
```

- `glass-tint` is its color, and how much of it one sees. What is behind stays visible below 100 %.
- Soft, bright streaks go across it. They belong to the screen, not to the pane, so they stay where they are while a window
  moves. `glass-60` makes them weaker.
- At its edge are a dark line and a bright one inside of that, as strong as `glass-lines` says.
- `glass-shadow` is a shadow as far as that around it, a bit further below. It is only outside of the pane, so the glass isn't darker. A
  `box-shadow` would be.

It is made to cost little, as every window can have one:

- All of it is one draw of the stand-in. A pane without anything in it, which a frame is, has no camera and no texture of its own.
- What is behind is blurred in three passes with fewer pixels each: averages first, and the blur then has few samples to
  take. For a blur of 14 px, that is a fraction of what other blurs need, and only panes have it, as one could see the difference in lenses. The test
  `glass_costs_little` in `backdrop.rs` counts passes, pixels and samples.
- Panes that don't cover each other share one stop, and the texture, if that is smaller.
- Nothing is blurred again in frames where nothing has changed, as they aren't drawn at all. If anything moves, all panes are drawn again.

A view in a drawing of its own, such as a window that is just opening, has nothing behind it: there, one sees the tint and the lines only.

### Pages

With `curl`, a view is a page of a book that is turned around the line in its middle, the spine. It is twice as wide as the page: its right half is
the side that one sees first, and its left half the other side, where that is in the end. Only what is on the page right now is drawn:

```
+view leaf class="absolute inset-0 curl-100" transition="curl 600ms ease-in-out" enter="curl-0" {
  +view front class="absolute left-1/2 w-1/2 h-full bg-surface" { … }
  +view back class="absolute left-0 w-1/2 h-full bg-surface" { … }
}
```

- With `curl-0`, it is exactly the right half, and with `curl-100` exactly the left one, pixel by pixel. So it can take the place of what was there
  without anybody noticing.
- In between, it lies flat up to a line that goes from the lower corner to the spine, and is bent around a cylinder there. It is darker where it is
  steep, and casts a shadow on what is below, so put the next pages there. The shadow goes a bit beyond the view.
- With `curl-from=left`, all of that is mirrored, for pages that are turned back, or books that begin at the right.
- To follow a finger, change `curl` without a transition. The edge of the page is at about `1 - 2 * curl` of its width, from the spine.
- Other effects of the same view that change its shape, such as `emerge`, don't count. What draws [directly](SOFTWARE.md) only shows one half or the
  other.

### Coming and going

`enter` has classes for where a view comes from when it is new, and `exit` for where it goes when it is destroyed. How
long that takes is up to its `transition`:

```
+view sheet class="absolute w-80 translate-y-0 transition-transform duration-200" enter="-translate-y-full"
  exit="-translate-y-full opacity-0"
```

- `emerge-*`, `curl-*`, `opacity`, `translate-*`, `scale-*`, `rotate`, `w-*`, `h-*`, `max-w-*`, `max-h-*` and the background color can be in
  them.
- What was destroyed is only drawn from then on, for 2 seconds at most. It gets no events, and its ID can be used
  for something else at once. It still takes space in the layout, unless it is `absolute`.
- `exit` also works for what is directly in something that is destroyed, such as a view that is cut off by the one
  around it. Otherwise, everything goes at once with what it is in.

### Shadows and outlines

`box-shadow` (`shadow-*`) and `outline` of an ordinary view are those of a rectangle with round
corners. They cost next to nothing, so they are the ones to use if that is its shape.
`drop-shadow` finds out the shape from what is drawn, for which the view has to be drawn into a
texture. Lengths mean the same in both.

`drop-shadow="atop 0 2px 10px black"` only falls on what the same drawing has behind it, and leaves empty space alone. So
several views in a `layer` look as if one was right in front of the other, as with the crayons in a color picker. Its color
is multiplied with what is there. In a window without a `layer` around them, everything is on something, so there it is an
ordinary shadow.

`outline="hairline black, inset hairline white"` is a line around the edge and one inside of it.
They take no space. `hairline` is a single pixel of the screen whatever its scale, and other
widths are in `px`. Without a `drop-shadow`, a view only has the first of the two, and what is in
the view covers an `inset` one.

## Pictures of views

A view can show what another view or nested layer looks like, live and with everything in it, such as a window that is small
in the preview of a dock:

```
+view preview class="w-56 h-36" background-image="$view(windows:notes-app_-notes-root)"
```

- All of it is shown, as large as it fits and in the middle, but never larger than it is. Each pixel is the average of what it
  covers. What is around it stays empty, so a view can have something else behind the picture.
- It is only a picture. Clicks and keys go to the view that has it.
- It also shows what others cover, and what isn't on the screen. If the other view is hidden, its last picture stays, and if
  there never was one, there is nothing. Windows that are minimized can [go on being drawn](../../services/windows/WINDOWS.md#panels)
  for this.
- Fields for passwords are left out, as in [screenshots](../../services/capture/CAPTURE.md).
- It costs something for as long as a view has it, even a hidden one, so take it away when nobody looks. After that, there is
  nothing left of it.
- A view can't show one that it is in.

Objects of others are only shown for programs that may `ask view?picture`, which are those with the profile `previews`, see
[`FIREWALL.md`](../orchestrator/FIREWALL.md#profiles). For all others, the orchestrator takes the reference out. Nobody gets the
pixels: that takes `?screenshot`.

## How it works

`src/render/group.rs`, `src/render/detail.rs` and `src/render/backdrop.rs`.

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
  per drawing, or 8 if there are panes of [glass](#glass) in it; glass beyond that sees what the last stop has.
- Glass that shares a stop and has the same blur also shares the texture, if one for
  all of it isn't larger than one for each would be (`share_captures`). That is so for
  the buttons of a toolbar, but not for windows that are far apart.

- What [others show](#pictures-of-views) becomes a group for as long as they do, with everything that is in it, even next to the
  screen. Its camera goes before all others, and then `mirror.rs` makes the average of what it has drawn for each of them.
- Planes are drawn from the back to the front, by how far away the middle of each is (`order` and `translate-z`) and its
  `depth-bias`. Of those that are as far away as each other, the later one is in front. `src/render/stack.rs` tells Bevy where
  they are in each frame, and `planes` in `src/software/collect.rs` does the same without a GPU.
- Shadows are blurred before the pass of the parent, from the group's texture. The stand-in is
  as large as the group with its shadow.

### What is drawn again

If nothing changes, nothing is drawn. Otherwise, only as much as has to be (`src/render/skip.rs` and `src/render/keep.rs`):

- `skip.rs` finds the objects whose components have changed. `keep.rs` knows where everything was drawn, and where it is now.
- A group without changes keeps its texture. Of the main picture, only the rectangles around changes are drawn (at most 3).
  Glass blurs what is behind it again if a change is there.
- Twice a second while things move, and once after they stop, everything is drawn again, in case something was missed.

A new component, material or texture that others can change, and that shows, belongs into `skip.rs`, or changes of it are only seen later. Systems
shouldn't mark components as changed that are the same as before. With `BYO_REDRAW=strict`, nothing is put right,
so that one sees what was missed, and `BYO_REDRAW=all` always draws everything. If the pictures of both are the same, it works.
`BYO_GPU_TIMES=1` writes how long each pass takes to the log.

### What is scaled down

Text and pictures have more detail than there are pixels for if a group is drawn smaller, such as a window in the
overview or in the dock. So a group with a scale below 0.75 is drawn at its natural size first. Then `reduce.wgsl`
makes the average of all that a pixel covers, and puts it into the group's texture. Everything else only knows that one.
A view whose own `scale` is below that becomes a group for as long as it is.

- While a window shrinks, its natural size stays the same, and so do its pixels and the size of what it is drawn into.
- Below a scale of 0.2, half of the natural size is enough. All such groups together have at most as many pixels as two
  screens in 4K. If they want more, all of them get less, in steps.
- Groups in such a group are drawn with its pixels, and so is what their glass and shadows need. They aren't reduced on
  their own, unless they are much smaller still.
- This is only so for groups. A view that is just scaled is drawn as it is, with letters that are as sharp as others, see
  [`TEXT.md`](TEXT.md#larger-and-smaller).

To add an effect, add a field to `Effects`, pass it on in `GroupParams`, and use
it in `group.wesl`.

## Limits

- Every group is drawn again in every frame that is drawn, even if nothing in it
  has changed. For those that are scaled down, that is as much work as at their natural size, or a quarter of it if they
  are tiny.
- Blur on glass in a group that is transparent itself shows some of the sharp
  picture as well.
- `rounded-*` with different horizontal and vertical radii counts as circular for
  the shape of glass.
- Children are not cut off at rounded corners.
