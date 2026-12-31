# The host for Windows

`byo-host-win32` shows our apps with windows and controls of Windows. The [engine](../../system/compositor/ENGINE.md) does all of the layout, and this only draws and passes on input.

- **Windows** (`window.rs`, `messages.rs`): one `HWND` for each, without windows in it. All of it is drawn together, so controls and everything else can be in any order. `decorations=overlay` has the buttons of the DWM on top of
  the content, except in Wine, which has none. There, it is an ordinary title bar.
- **Drawing** (`draw.rs`, `gpu.rs`, `text.rs`): Direct2D into a swap chain, with the graphics card or WARP, or else into an `ID2D1HwndRenderTarget`. `BYO_HOST_RENDERER=warp` or `hwnd` tries out the others. Shadows are blurred by us
  (`blur.rs`). DirectWrite gets the bytes of our fonts, and puts letters where the engine says. In the look of Windows, the engine uses the font of its messages, usually Segoe UI.
- **Controls** (`theme.rs`, `widgets/`): UxTheme draws their parts, on black and on white, which gives their transparency. They fade as the visual style says. Without visual styles, they look as in Windows 95. What they do is the same for
  all of them, in `widgets/act.rs`. Those that can't be drawn aren't in `types`, and there is no `switch`, as Win32 has none.
- **Keys** (`input.rs`): the engine gets all of them. What nobody used comes back, and opens a `select`, or is for Windows (Alt+F4 and Alt+Space). A press gives the focus to a control as Windows does: not to buttons in toolbars, nor to
  arrows without a field. The dots of the focus only come once someone uses Tab, arrows or Alt, unless people always want them.
- **Input methods** (`ime.rs`): IMM32, only while something takes text that isn't a password. The app shows unfinished text itself, and the list of words is below the field.
- **Screen readers** (`access.rs`, `access/what.rs`): UI Automation with all text, controls, and what we draw that has a `role`, one in the other. What we draw only knows pointers, so using it is a press on its middle, if nothing covers it.
- **Loop** (`host.rs`): what Windows says is put on a list, `wake` posts a message, and only windows with something new are drawn.

It needs Windows 10 (1703) or later. `build.rs` puts `app.manifest` into the program, with `windres` of MinGW, also on other systems.

## Tests

`BYO_HOST_SHOT=<path.png>` saves a picture of the first window once nothing has changed for 700 ms, or after 10 seconds. With `BYO_HOST_SHOT_EXIT=1`, the program ends then.

## In Wine

Wine 9 has no layers in Direct2D, so groups are drawn into pictures of their own. Edges aren't smooth, gradients don't repeat, and variable fonts can only be made bold.

## Not there yet

- A `select` has no pictures (`icons`).
- Buttons with only an `icon` show a sign for the usual ones, and otherwise their name.
- For screen readers: nothing can be scrolled. Of what we draw, only the text field that has the focus is a field, without its caret or selection, and the focus on other things isn't known, as the engine doesn't say it.
