# Wayland and X11 apps

To existing apps, this daemon is a Wayland compositor, made with
[Smithay](https://github.com/Smithay/smithay). To BYO/OS, it is a client like any other, that
only talks over stdin and stdout. The compositor and orchestrator know nothing about Wayland.

```sh
byo-wayland [socket=byo-0] [X11 display] [-- program…]
```

The program is started when everything is ready. Others need `WAYLAND_DISPLAY=byo-0`, and
`DISPLAY` for X11, which is in the log if it wasn't given. With the rule `allow set …` in
`system.toml`, all that the orchestrator starts afterwards have these, see
[`SESSION.md`](../../system/orchestrator/SESSION.md).

## What becomes what

| Wayland                   | BYO/OS                                                        |
|---------------------------|---------------------------------------------------------------|
| `xdg_toplevel`            | `app-window`. The window daemon decides where it is, and draws the frame unless the app wants to |
| Modal dialog (`xdg-dialog`, `gtk_shell1`, `_NET_WM_STATE_MODAL`) | A [sheet](../windows/WINDOWS.md#sheets) of its parent |
| `xdg-foreign`             | `handles` in the `window-bus`, and `parent`                   |
| `xdg_popup`               | A `view` in that of its parent                                |
| Layer surface             | A `view` at the top level, and `reserve` for its space. It keeps out of what our panels take |
| `wl_output`               | A `screen`, see [below](#several-screens)                     |
| `wl_surface`              | A `view`, whose background is its `buffer`                    |
| Turned or mirrored buffer | The view is turned (`rotate`, `scale-x`), so nothing is copied |
| Shared memory             | The same memory, through `/proc/<pid>/fd`. Nothing is copied before it gets to the GPU |
| Memory of the GPU (`linux-dmabuf`) | The same memory. Waiting for the GPU happens here, with explicit or implicit sync |
| Frame callback, `wp_presentation` | `?frame`, with the time at which it was shown         |
| `fifo`, `commit-timing`   | A picture is held back until it is time for it                |
| `color-representation`    | `color-matrix` and `color-range`                              |
| `color-management`        | `color`, `white-luminance` and `max-luminance`, see [`COLOR.md`](../../system/compositor/COLOR.md#buffers). Apps only see it once the main screen shows HDR. ICC profiles, and primaries or curves without a name aren't known |
| `wl_buffer.release`       | `.release`                                                    |
| `wl_seat`                 | A seat. Each person has their own focus, keyboard and pointer |
| `zwp_text_input_v3`       | `textinput` and `composition`, so all input methods work. `?text-context` tells them about the text |
| `zwp_text_input_v2`       | The same for older versions of Qt                                  |
| `zwp_input_method_v2`     | An `ime`, so that Fcitx and others work in all apps           |
| `zwp_virtual_keyboard_v1` | Types into Wayland apps, and is a `keyboard` for others       |
| `xdg-activation`, `_NET_STARTUP_ID` | The [`token`](../windows/WINDOWS.md#tokens) of a window, if it is the one that the program was started or told with. Tokens that apps make for each other only bring a window to the front |
| `xdg-toplevel-drag`       | Tabs that are torn off are windows at once, and move with the pointer |
| `idle-notify`, `idle-inhibit` | `?idle` and `?active`, and the `keep-awake` prop          |
| `gtk_shell1`, `org_kde_kwin_appmenu` | `window-bus`, which says where the [menu bar](../dbus/DBUS.md#menu-bars) is |
| Clipboard                 | [`clipboard`](../../system/compositor/CLIPBOARD.md)           |

A window has one `input` view in front of its surfaces that gets all events. The daemon finds
out which surface is meant.

## Several screens

Each [`screen`](../../system/compositor/SCREENS.md) is an output with its name, place and size. Apps hear which ones their window is on, and
one that asks for fullscreen on an output gets it there. Panels and wallpapers are on the output that they ask for, or else on
that with the active window. Menus stay on the screen of what they belong to, and pictures are only of the output that was asked for.

- All outputs have the same scale, that of the plane, as the compositor draws all screens into one picture. They also have the same
  refresh rate, as they are drawn at the same time.
- On the plane, 0 is the corner of the main screen, so others can have negative places. X11 can't have those. What apps hear
  starts at the left upper corner of all screens instead, also in Wayland.
- An output that is gone can still be asked for during 10 seconds, as an app may not have heard of that yet. Panels on it are closed.
- With one screen, its size is that of a view which fills it, and it is called `BYO-1`. It keeps the name if others are added later.

## Keyboards

Wayland apps get key codes and a keymap, but events have the character that was typed. So the
daemon starts with the keymap of the environment (`XKB_DEFAULT_LAYOUT`), and changes it when
a key turns out to mean something else. Characters that no key has get one of their own.

## Input methods

Those that were made for Wayland get all keys, and type those again that they don't want. The
`!ack` of a `!keydown` waits for that: `handled=false` if the key comes back, and
`handled=true` if the input method has changed something instead, or says nothing for a
quarter of a second. Its candidates are shown where `?text-context` and `?measure` say that
the caret is.

## X11

The daemon starts Xwayland, and again if it ends. It is the window manager, too: X11
windows are `app-window` as well, and menus and tooltips are views in front of everything.
Those of X11 say an `icon` for apps that aren't installed (`_NET_WM_ICON`), such as those in Wine.
X11 has no scales, so apps are told a resolution (`Xft.dpi`) and draw larger by themselves.

## Files

- `lib.rs`: the loop, and what the orchestrator says
- `state.rs`: windows, surfaces and frames
- `outputs.rs`: screens, and what is on which
- `turned.rs`: buffers that are turned or mirrored
- `root.rs`: how a window or popup looks to the compositor
- `content.rs`, `shm.rs`, `dmabuf.rs`: the buffer of a surface
- `input.rs`, `keys.rs`, `text_input.rs`: pointers, keyboards and text
- `input_method.rs`: input methods and virtual keyboards
- `timing.rs`, `color.rs`, `color_management.rs`: for video
- `taskbar.rs`: the list of windows, for panels
- `capture.rs`: screenshots and recordings of the screen
- `menus.rs`: where windows have their menu bar
- `sandbox.rs`: apps that may do less, such as those of Flatpak
- `idle.rs`: apps that want to know whether someone is there
- `handlers.rs`: what clients ask for
- `layer.rs`, `drag.rs`, `lock.rs`, `clipboard.rs`, `xwayland.rs`
- `xdnd.rs` and `from_x11.rs`: dragging between Wayland and X11 apps
- `bridge.rs`: dragging to and from the apps of BYO/OS. Wayland can't [hold](../../system/compositor/CLIPBOARD.md#holding) what is dragged, so others only get a copy
- `relay.rs`: lets X11 windows be see-through
- `x11.rs`: what Smithay's window manager for X11 leaves out

## What is missing

- Touch and tablets, as the compositor doesn't have them
- The mouse pointer in recordings apart from the picture (cursor sessions): `?screenshot` can only draw it into the picture, and nobody
  says what it looks like
- Mouse pointers that are turned or mirrored, and memory of the GPU that is upside down (`y_invert`)
- Menus that follow by themselves if their window moves (`set_reactive`), and keep away from panels
- For X11 apps: where they want a new window to be, `_NET_WORKAREA`, and that a window is minimized (`_NET_WM_STATE_HIDDEN`)
- Keeping the pointer inside a window (`zwp_confined_pointer_v1`), unless it fills the only screen
