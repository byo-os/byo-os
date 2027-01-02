# The engine

`byo_compositor::engine` is our compositor without what draws: the tree, classes, skins, layout, transitions, scrolling, the focus and all events, with the same code. Hosts of other platforms have it in them, and
only draw what it says. [`PLATFORMS.md`](../../platforms/PLATFORMS.md) is about the whole of it.

```rust
let mut engine = Engine::new(Options { input, output, wake, types, widgets, font, assets });
// Whenever `wake` was called, there was input, or `next()` is over:
engine.input(Input::Pointer { window, x, y });
let frame = engine.update();
```

- **One thread**, that of the windows, has the engine. `wake` comes from others, and should only have that thread call `update` soon.
- **`update`** returns a `Frame` with what is different since the last one. If it `is_moving`, call `update` again when the display is ready for the next frame. Otherwise, sleep until `wake`, input or `next()`.
- **`input`** counts from the next update on. Several can come before one update, but not more than a frame has: a button that is pressed and released needs no update in between.
- When `is_over` says so, the orchestrator is gone, and the host ends.

## What is in a frame

First take in `fonts` and `images`, then `windows`, `changed` and `removed`, then `closed`, then `asked`.

- A **window** has the number of the element with all that is in it. Its `size` counts only with `is_new_size`. When it has its size, and whenever people change it, send `Input::Resize`, also right after it was made. Without that,
  nothing is laid out. If someone wants to close it, send `Input::Close`, and leave it open: it is in `closed` when it is time.
- Files and links that people open with the app while it runs, such as in a file manager, are `Input::Open`, and what they share with it is `Input::Share`. The app gets `!open` or `!share`, as soon as it has an `app` object. What it is started with can be arguments instead.
- `Input::Place` is for what the platform puts somewhere itself, such as into a toolbar of its own. What is in it is still laid out by the engine.
- `Input::Room` is for what the platform has before something, such as a title of its own at the start of a toolbar, which is the right with `rtl`. The rest stays as the engine has it, so it also
  follows if something covers the top of the window later.
- What the platform does with a window is `Input::State`, and what it draws on top of it (buttons with `decorations=overlay`, the status bar of a phone, a keyboard) is `Input::Covered`.
- With **`is_dark`**, widgets and title bars have to be dark or light like everything else.
- With **`is_rtl`**, menus, title bars and so on go from right to left from now on, or not any more. It begins with `false`. Single widgets have the flag `rtl`.
- An **element** has all that it is, not only what has changed. Its `rect` is where it is in its parent, and `children` are from the back to the front. Something can move to another parent. Then the old one is in
  `changed`, too, without it.
- There are no gradients around a point (`conic-gradient`), as not every platform has them. Dials have lines around them instead.
- What is drawn, in this order: `shadows` (not below the box itself), `background`, `gradients`, `image`, `rings`, `border`, its children, and `outlines` on top. With `clips`, children are cut off at the inner edge of the border,
  and the box itself isn't. `opacity` is for all of it together, as a group. Nothing bends, so of a view with `curl` there
  is only the half that one sees more of.
- **Text** comes as letters that have their places already: draw glyph number `g` of the font at `x y` on its baseline. So lines break in the same places everywhere, and nobody else has to lay out text. `content` is for
  screen readers.
- A font has the bytes of its file, and `axes` if it is variable. Fonts that were given once stay. Pictures in `unused` can go.
- A **widget** is described in [`WIDGETS.md`](../../platforms/WIDGETS.md). What someone does with it is `Input::Widget`. When its element is in `changed`, it has to show what the props say, also if they are the same as before: that is how
  something goes back that the app has refused, after a second. While someone drags or types, `value` waits until they let go.
- Input over widgets: the platform gives a widget what is for it. Pointers over anything else go to the engine, and all keys do, unless a text field of the platform has the focus. Those that nobody has used come back in
  `keys`: a widget with the focus can use them (such as Enter for a `select`), and the system those with ⌘ or Ctrl. If someone presses a widget and the platform gives it the focus then, say `Input::TakeFocus`.
- **Colors and fonts**: `palette` of `Input::Surroundings` has those of the system by their names in [themes](../../assets/themes/THEMES.md#palette), for the scheme that the system
  has now. What it doesn't say is in `look.toml` of the platform.
- **Dark and light**: send `Input::Surroundings` before the first update, and whenever people change it in the system. `is_dark` of a frame is what the app has to be, which can be something else.
- **Typing**: while `typing` is on, something that takes text has the focus. A phone shows its keyboard then, and input methods are on. What they have is `Input::Text` and `Input::Compose`. `caret` says where it is in `node`, for lists of words.
- **Screen readers** get `aria` of elements that we draw (`role=button`, `aria-label` …), the `content` of texts, and widgets.
- On macOS, the engine hears by itself what fingers do on a touchpad (a monitor of AppKit), so `Scroll` is still needed for how far, but `phase` doesn't count, and `Pinch` isn't needed.
- `Widgets::measure` is called during `update`, for widgets that are new or have changed. It must not call the engine.

What isn't in it: 3D planes, and effects such as relief, bubbles, glass and blur. Boxes with these get a plain look that is close to it (`soften` in `collect.rs`).

## Our own backend

`byo-compositor --alone` has a real window for each `native-window`, and draws with Bevy as always. `native-widgets` only says `window` there. It is the first one for each platform, and what others are compared with.
With `BYO_LOOK=byo`, a host with widgets doesn't say that it has any, so all is drawn by us.
