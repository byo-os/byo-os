# What the compositor does for accessibility

Some things can only be done where everything is drawn and all input arrives. Each of them is an object of its own, which does
nothing by itself: [`byo-accessibility`](../../services/accessibility/ACCESSIBILITY.md) makes them from the settings of the person. Only programs
with the profile `accessibility` may, as some hear of every key. How things are computed is in [`byo-access`](../../libs/access/ACCESS.md), and how they
are wired in is in [`access.rs`](src/access.rs).

If there are several objects of a type, the newest one without `disabled` counts, apart from `key-grab`, of which all do.

## Zoom

```
+zoom z scale=2
+zoom z scale=3 kind=lens width=480 height=300
+zoom z scale=3 kind=docked height=260 filter=invert
```

- `kind=full` (the default): the whole screen is larger, and moves along with the pointer.
- `lens`: a rectangle around the pointer.
- `docked`: a strip at the bottom of the screen, which always shows what is around the pointer. Whoever makes it should also make a `screen-inset`, so that
  windows aren't behind it.
- `at-x` and `at-y`, in the plane of all screens, say what has to be seen instead of the pointer, such as a caret. As soon as the pointer moves, that counts
  again. Remove them to go back.
- `smoothing=pixels` keeps pixels sharp. Otherwise they flow into each other.
- `filter` is one of the filters below, only for what is larger.

With `full`, the pointer stays above the same thing when the scale changes, and pressing something presses what one sees there. The size of what is
laid out doesn't change, so nothing moves to another place. Larger text is another setting, see [`SCALE.md`](SCALE.md).

## Colors

```
+color-filter c filter=deuteranopia intensity=0.8
+color-filter c filter="grayscale smart-invert"
```

`grayscale`, `protanopia`, `deuteranopia` and `tritanopia` (they move what someone can't tell apart to colors that they can), `tint` with a
`color`, `invert` and `smart-invert`, which leaves pictures, videos and icons as they are. `white` from 0.25 to 1 is how bright white can be. Several are
separated by spaces.

For `smart-invert`, the compositor looks for up to 32 pictures that one sees, from the front to the back, each time something is drawn. What is in front of one
stays as the picture is.

A `screenshot`, a `screen-copy` and the picture of a `virtual-screen` have the colors that programs have drawn, without any filter or zoom. Whoever looks at such a
picture elsewhere has their own.

## Keys

```
+key-filter k sticky slow=300 bounce=200 repeat=off mouse-keys=600
!sticky 0 k once="shift" locked="ctrl"
```

Only for real keyboards, as what other programs type is meant as it is.

- `sticky`: a modifier that is pressed alone counts for the next key, twice for all of them until it is pressed once more. `!sticky` says what sticks. Two keys at once do what they
  always do.
- `slow`: so many milliseconds a key has to be held, 2000 at most. `bounce`: the same key does nothing for so long after it was released.
- `repeat`: when a key that is held begins to repeat, or `off`.
- `mouse-keys`: the number pad moves the pointer, so many pixels per second at most.

### Taking keys

```
+key-grab g modifier="CapsLock Insert" keys="Escape" listen
!keydown 0 g key=ArrowRight code=ArrowRight taken
```

`modifier` lists keys that belong to the owner while they are held, together with what is pressed then: `CapsLock`, `Insert` and `Ctrl+Alt`.
Caps Lock twice turns capitals on or off, and Insert twice is Insert. `keys` are taken without any modifier. The owner hears of other keys only with
`listen`, without `taken`, and gets only `secret` for letters in password fields. Keys of every `keyboard` count, such as that of a remote desktop or the one on the
screen, apart from those of the owner.

## Fingers

`+touch-grab t` takes all fingers on all screens. The owner gets `!finger type=start finger=3 x=100 y=200`, then `move`, and `end` or `cancel`. Places are in the
plane. All else, such as scrolling and gestures of windows, does nothing until the object is gone.

## The pointer

```
+pointer-filter p steady=0.5 hold-still=6 double-click=900 click-distance=12
```

- `steady` from 0 to 1 takes shaking out of what the mouse does. The pointer is drawn by the compositor then, as that of the system is somewhere else.
- `hold-still`: a pressed button only begins to drag after so many pixels.
- `double-click` and `click-distance`: how long and how far apart two clicks can be.

What moves the pointer with [messages](INPUT.md#a-mouse-somewhere-else) is not changed.

`+pointer-watcher w` hears where the pointer is as it moves, at most 40 times a second: `!pointed 7 w x=400 y=210 pressed`. Apps only
hear of it above their own views.

## What someone can't look at

`phobias="spiders clowns"` of `appearance` has plain squares instead of the emoji for these, in all `text` objects. The names are those of
[`phobias.rs`](../../libs/access/src/phobias.rs). Programs that show pictures of their own look at the same prop, in Rust with `byo_kit::phobias`.
What is in a terminal stays as it is.

## Where everything is

```
?places 4 windows:w3 x=400 y=210
.places 4 all="controls:save-root 380 200 90 32
windows:w3 100 80 900 600"
```

All objects with an ID that one sees in a view, with their place in the plane of all screens, the one in front first. What is cut off or scrolled away
doesn't count. With a `pointer` instead of a view, it is everything on the screens, and without `x` and `y` what is at any place. For one object that is known already,
`?measure` is better.
