# The host for GTK

`byo-host-gtk` is the compositor of an app on desktops such as GNOME: windows, title bars and controls are those of GTK 4 and Adwaita, and everything else is drawn as the engine says
([`ENGINE.md`](../../system/compositor/ENGINE.md)). What widgets are told and what they answer is in [`WIDGETS.md`](../WIDGETS.md).

It needs GTK 4.14 and libadwaita 1.5 (`libgtk-4-dev` and `libadwaita-1-dev`). They are only used with the feature `gtk`, so the workspace builds without them, but then there is only the library with what has nothing to do with GTK:

```
cargo build -p byo-host-gtk --features gtk
```

| File | |
|---|---|
| `host.rs`, `inbox.rs` | When the engine is updated, and what has changed for whom. What people do waits in the inbox, as GTK can tell about it while the engine is busy |
| `window.rs`, `content.rs` | An `AdwWindow` for each window, with its title bar, and what is below it |
| `element.rs`, `draw.rs`, `text.rs` | A widget for each element, which places what is in it, and draws itself with GSK |
| `input.rs`, `keys.rs` | Pointers, fingers and keys |
| `dialogs.rs` | Questions, and dialogs for choosing files |
| `pickers.rs` | Dialogs for colors and fonts: `GtkColorDialog` and `GtkFontDialog`, which only say at the end what was chosen |
| `menus.rs` | Menus, with what is in them as a `GMenu` and its actions |
| `widgets/` | The controls, one file for each kind. `bars.rs` has the styles of toolbars and groups of buttons, and `source_item.rs` the rows of sidebars |
| `shapes.rs`, `outlines.rs`, `props.rs`, `filters.rs` | What can be tested without a display |
| `shot.rs` | `BYO_HOST_SHOT` |

- **Drawing**: only what has changed is drawn again. An element that only moves isn't, as GTK keeps its nodes.
- **Text** doesn't go through Pango, which would choose fonts and places itself. The shapes of letters are taken from the bytes of their fonts and filled with cairo, in physical pixels. The picture is kept until the letters
  or the scale change.
- **Input** is caught on its way down. A widget gets the buttons and fingers that go down on it. The engine gets all others, all scrolling and all keys, and also knows where the pointer is over a widget.
- **The focus** is the engine's. GTK's is put on the same widget for screen readers, and the ring is shown for as long as the engine says so.
- **Menus** are `GtkPopoverMenu`s. Those of a button have an arrow, and their submenus slide in. Those at the pointer have no arrow, and their submenus are next to them. If something in one changes, only that is made again, so it stays open. There is no menu bar: all menus of
  an app are in the button of its title bar, as in other programs of GNOME.
- **Questions** are `AdwAlertDialog`s, as in other apps of GNOME: in front of the window that they are about, and in it, or as a modal window if its size is fixed, or a window of their own if they are about none. A field and a checkbox
  are below the text. The way out is the first button, and the default one the last. While there is one, the engine is told that its window isn't active, and the question gets all keys.
- **Dialogs for files** are `GtkFileDialog`s, so they are those of the desktop if it has a portal, and else those of GTK. One can't be changed while it is open, so it is closed and opened again. If an ending was added to a name and there is such a file,
  we ask whether to replace it, as GTK only knows about the name without it.
- Neither blocks anything: GTK calls back once someone has answered.
- **Toolbars** are elements with style classes, without a widget of their own, as header bars have no background. One at the top of a window with `decorations=overlay` is its title bar: it is faint while another window is in use,
  like the buttons of the window. Moving the window and pressing twice is up to `byo-windows`. How high title bars are is measured, and told as `toolbar-size` and `tool-size` of the palette.
- **Icons** are the symbolic ones of the theme, if it has them, and then those in colors. Without any, a button has words, and a row of a sidebar only its space.
- A window is shown once something is in it. With `decorations=overlay`, only the buttons are on top of the content, and `Covered` says how large they are.
- `BYO_HOST_SHOT=<path.png>` saves a picture of the first window once nothing has changed for 700 ms, or after 10 seconds if something always moves. With `BYO_HOST_SHOT_EXIT=1`, that is the end.

## What isn't there

- GTK can't limit how large a window gets, so `max` does nothing.
- Wayland doesn't say whether a window is minimized, so that only comes with X11.
- A `GtkScale` is only filled from its start. A slider with another `from` isn't filled, and has a line there.
- Pressing a title bar twice does what our settings say, not `gtk-titlebar-double-click`.
- Menus have no icons, as in all of GNOME, and nothing in them is red for `danger`.
- Questions have no icons, as in all of GNOME.
- In the menu of a `select`, only `icons` that the theme has are shown, no pictures such as `$img(3)`.
