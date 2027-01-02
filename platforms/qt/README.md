# The host for Qt

A compositor whose windows and widgets are those of Qt, so our apps look like others in KDE, with the style that people have chosen there. [`PLATFORMS.md`](../PLATFORMS.md) says what a host is, and
[`ENGINE.md`](../../system/compositor/ENGINE.md) how it works with the engine.

```sh
cargo build --release -p byo-engine
cmake -S platforms/qt -B target/qt
cmake --build target/qt
```

The result is `target/qt/byo-qt`, which the orchestrator starts as its process `compositor`. It needs Qt 6.4 or newer, FreeType and xkbcommon. `BYO_ENGINE_LIBRARY` is where the engine is, if not in `target/release`.
`QT_STYLE_OVERRIDE` chooses another style, as in all programs with Qt.

## Why Qt Widgets, and not Qt Quick

What makes a program look like one of KDE is its `QStyle`, such as Breeze. Qt Quick has no such thing: its styles are drawn again in QML, and the one for the desktop asks a `QStyle` to draw into a picture, too. So with Widgets, there is one step
less, and nothing else to install.

There is only one `QWidget` for each window, and no others in it but its menu bar. Everything is drawn into it from the back to the front, and a widget is just one of the things that are drawn, with `QStyle::drawControl`. So between any two of our own
views, there can be a widget of the platform, and it is cut off, scrolled, covered and faded like everything else. Real child widgets are always above all that their window draws, so a menu of ours couldn't be on top of a button.

The price is that we do what a `QPushButton` does otherwise: whether the pointer is on it, whether it is held, what a screen reader hears. That is in `widgets/widget.cpp`, once for all of them. Only menus and dialogs are real ones: `QMenu`, also for a `select`, a `QMenuBar` above the content, and `QMessageBox`, `QFileDialog`, `QColorDialog` and `QFontDialog`.

## Files

| In `src` | |
|---|---|
| `engine` | The only one that knows `byo_engine.h` |
| `scene` | What a frame says, from its JSON |
| `tree` | All elements, where they are, what is below a point, and what has to be drawn again |
| `host` | When the engine is updated, and what is done with a frame |
| `window`, `keys`, `cursor` | Windows, and what people do in them |
| `drawing`, `lines`, `shadows`, `pictures`, `glyphs` | Draw everything |
| `widgets/` | A file for each kind of widget |
| `menus` | Menus and menu bars |
| `dialogs` | Questions, and dialogs for choosing files |
| `pickers` | Dialogs for colors and fonts, which stay open and say what is chosen at once |
| `appearance` | Dark or light |
| `access` | Screen readers |

## Good to know

- **Letters** are made by FreeType. `QRawFont` can't be told where a font is on its axes, and ours are variable. They are at quarters of a pixel, without hinting, as in our own compositor. Large or turned ones are drawn as shapes.
- **Colors**: our compositor mixes translucent colors as light, and `QPainter` mixes their numbers. Black that is translucent, such as in shadows, gets another alpha, with which it is the same. The edges of letters are corrected, too.
  Other translucent colors are a bit lighter or darker.
- **Groups**: only what is translucent as a whole gets a picture of its own, and what is cut off at round corners while one of these corners is drawn.
- **Toolbars and rows of sidebars** are only drawn behind what is in them (`isBehind`), where our layout has them. What someone does there goes to the engine, and the widget only knows whether the pointer is on it. How high toolbars are
  is told to the themes with the colors, so what we draw in them fits, too. Each toolbar is below the title bar, also the one of a window with `decorations=overlay`.
- **Names in toolbars** are next to the icons if people have chosen that in KDE, except for buttons in groups. If there is less space, only the icon is drawn.
- **Windows with `parent`**: such a window is a `Qt::Dialog`, which desktops put in the middle of that, and blocks it with `modal`. If it gets another size before someone has used it, its middle stays where it is. On Wayland, the desktop decides
  about that.
- **Menus**: what changes in one is changed in its `QAction`s, so it stays open. Their keys are only text, as the engine has all shortcuts. While one is open, the engine hears that all keys and buttons are up. Someone who presses next to it
  only closes it, and the window doesn't get that press, as with our own.
- **Questions** are a `QMessageBox`, or a dialog that looks like one if there is a field. Their order and looks come from the role of each button (`AcceptRole`, `RejectRole`, `DestructiveRole` or `ActionRole`). The icon is the one that the
  app wants if the theme has it (`fd:`), or else the one of Qt: a warning if something can be destroyed, a question if there are several buttons, or else information. As everywhere in Qt, `title` isn't bold.
- **Files** are chosen in a `QFileDialog`, which is the one of KDE, GTK or the portal if Qt has a plugin for that. If the name has no ending of the filter, we add one. Whether to replace a file is only asked by us if nobody has
  asked about exactly that name: the dialog closes for this, and opens again at “Cancel”. For one for files that changes while it is open, another one opens.
- **Dialogs never stop us**: they open with `open()` or `show()`, which don't wait. Only the file dialog of Qt itself shows some errors in a loop of its own, and ours goes on in that, too, as it is made of timers of Qt. So such a dialog
  is only deleted once that loop has ended (`dispose`), even if its window is gone.
- **Menu bars** are a child of the window, and the engine only knows what is below them (`Window::above`). If the desktop has one bar for all windows, Qt puts it there, and it takes no space. Alt goes there as in all programs with Qt, if
  the style wants that, but no letters with Alt do: they are for the engine.
- **Dark or light** is what the engine says. If the colors of the platform fit, they are used as they are. Otherwise, there are those of Breeze, with the accent of the platform. Before Qt 6.8, title bars can't be told.

## What is missing

- `switch`, `spinner`, `hyperlink`, `help-button` and `status-light`: Qt has none that a style draws, so we do. A `dial` turns to where the pointer is, as a `QDial` does.
- `variant=danger` looks like an ordinary button, and `from` of a slider or dial and `size` of most controls do nothing, as no style has anything for these.
- `tone` of a button in a toolbar does nothing, as no style has anything for it. With `solid`, it has a frame, and the toolbar has no background.
- `multiple` does nothing in dialogs for folders, as Qt can only choose one.
- `danger` and pictures such as `$img(3)` in menus do nothing. In a menu bar outside of the window, items don't show their keys.
- Lines between things in a toolbar are ours, as they aren't widgets.
- `decorations=overlay` has an ordinary title bar above the content, as Qt 6.4 can't put anything below it. So nothing ever covers the content, and `Covered` isn't sent.
- What an input method hasn't finished is `compose`, and shown by the text daemon. Its panel is at the `caret` of `typing`.
- Keys go to the engine first. What nobody there wants comes back in `keys`, for the widget with the focus.
- Roles and states for screen readers come from `aria`, see `access.cpp`.
- Screen readers get widgets and texts one after the other. The engine doesn't say what other views are, such as lists.
- If someone chooses another style or font while an app runs, widgets are drawn with it, but keep their sizes until they change.
