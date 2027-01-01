# The host for WinUI 3

`byo-host-winui` shows our apps with the windows and controls of Windows 11. The [engine](../../system/compositor/ENGINE.md) does all of the layout. What widgets are told and what they answer is in
[`WIDGETS.md`](../WIDGETS.md). It uses [the host for Win32](../win32/README.md) as a library: for drawing, text, symbols, keys, and dialogs for files and fonts.

It needs the Windows App Runtime 2, which isn't a part of Windows. If it is missing, the host offers to download it. There is no XAML, no C# and no Visual Studio: it is built with `cargo` and MinGW, also on other systems.

| File | |
|---|---|
| `start.rs` | Finds the runtime, and starts the application with the styles of WinUI |
| `host.rs`, `deeds.rs`, `waker.rs` | When the engine is updated, and what is done then |
| `window.rs`, `holder.rs`, `title.rs` | A window, and what is around its content: a title and a `MenuBar` |
| `plan.rs`, `order.rs`, `view.rs` | Which elements there are, in which order, and how to get there with few changes |
| `sheet.rs`, `tiles.rs`, `ink.rs` | What we draw, as tiles of a composition surface between controls |
| `widgets/`, `signs.rs` | The controls, one file for each kind, and their icons |
| `menus.rs`, `menus/` | `MenuFlyout` and `MenuBar` |
| `dialogs.rs`, `dialogs/` | Questions and colors as `ContentDialog`, and all others |
| `input.rs`, `keyboard.rs`, `typing.rs` | Pointers, fingers and keys |
| `writer.rs`, `draft.rs`, `pane.rs` | Input methods, and the keyboard on the screen |
| `access.rs` | What screen readers get to know of what we draw |
| `shot.rs` | `BYO_HOST_SHOT` |
| `ask.rs`, `draft.rs`, `order.rs`, `plan.rs`, `tiles.rs`, `typing.rs`, `values.rs` | What can be tested without Windows |

- **XAML calls back** in the middle of calls. So what listens only puts something on a list, and a step takes it from there. Nothing else may be done while XAML lays out or
  draws (`Loaded`, `Rendering`): as soon as something there has an event for others, it ends the program with 0xc000027b.
- **Drawing**: controls are elements of XAML. All that we draw between two of them shares one element with tiles, so things are in the right order, and only tiles with something new are drawn again. The color of the window is left out, so one
  sees Mica there, as also behind the title bar, of which Windows only draws the buttons.
- **The focus** is the engine's. XAML gets it on the same control, or else on the content.
- **Keys**: the engine gets all of them first. What nobody used opens a `select`, or is for Windows.
- **Input methods**, the emoji panel and dictation of Windows only write into fields of XAML. So each window has a `TextBox` that nobody sees. It is where the caret is, and has the focus while something takes text that isn't a password.
  What is written there goes to the app, which shows it, and then the field is emptied.
- **The keyboard on the screen** comes by itself with that field. For passwords, we ask Windows for it after a finger has touched one.
- **Menus** change in place, also while they are open. A mark is always as the app says. What destroys something is red. Icons are symbols of Windows or pictures of ours, but menus in a bar have none, as in other apps. A window with a menu bar has a title bar, also with
  `decorations=overlay`, and the window makes space for both. In the full screen, there is none. Alt and the first letter of a menu that no other has open it.
- **Questions** are a `ContentDialog`, with buttons in the order of Windows: the one for Enter first, and Cancel last. If there are more than it has places for, those are below the text. Buttons that destroy something are red. If a question is about no window,
  or the window is too small, it is that of the Win32 host instead. The same goes for colors, but not with `alpha`, which those of Windows don't have.
- **Files and fonts** are the dialogs of Windows, each in a thread of its own.
- **Screen readers** know controls, menus and dialogs from WinUI. The grid around the content is a class of ours, whose automation peer has all that is in the window, in the order in which it is drawn: our own peers for what we draw,
  and between them those of the controls. What something is, is called and can do is in `access/what.rs` of the host for Win32, for both. XAML gives the focus to the content or the hidden field, so both have `EventsSource` set to that peer, which knows
  what really has it. The ID of an element is that of its object, such as `save`. Changes are only said at the end of a step, and only if someone listens.
- **Arrows of a stepper** are called what those of a `NumberBox` are, in the language of Windows. One that nobody sees is asked for that once.
- **Pictures for tests**: with `BYO_HOST_SHOT=<path.png>`, there is one of the first window once nothing has changed for a moment, also with the title bar. `BYO_HOST_SHOT_EXIT=1` ends the host after that.
- New windows are never larger than the free part of their screen, and don't stick out of it.

## Bindings

`bindings/` is made from the metadata of the Windows App SDK, with only the classes in `types.txt`. After a change there, run `./generate.sh`, which downloads the metadata. The version is in that file, and the one of the runtime in
`start.rs`.

## When something is wrong

Whatever doesn't work is said on stderr, and the host goes on. At the start, it says `runtime: …`, `WinUI has started`, `a window of … pixels is shown` and `controls can be measured`.

## Not there yet

- Of a field that we draw, screen readers know the text, but not where the caret is. The host for Win32 doesn't say that, either.
- Asked what is at a place, Windows App SDK 2.6 says its own frame, also for its buttons in the title, and never asks us. So that only works by going through the tree.
- The message about a missing runtime is only in English, as it comes before there is any WinUI that could have words for it.
- `tabs` and rows of lists are ours.
