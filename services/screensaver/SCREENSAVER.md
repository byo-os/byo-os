# Screen savers, and sleep

`byo-screensaver` does three things while nobody uses the computer, each after a time of its own:

1. It shows a screen saver on all screens.
2. It turns the displays off.
3. It lets the computer sleep.

It asks the compositor with `?idle compositor:seat after=…` when that is, and with `?active` when someone is back. What keeps the computer awake, such as a
video (`keep-awake`), counts as use, so nothing happens then.

## Screen savers

They are drawn by [`byo-scenes`](../../libs/scenes/SCENES.md) in a thread, into a `buffer` that views on all screens show. So another screen costs nothing. At the
beginning it measures how long a picture takes, and uses fewer lines if that is too long. `?frame` says when the next one is due. The pointer is hidden.
Any key, click or movement ends it, and the program below doesn’t hear about that one.

`pictures` shows those in a folder, and `random` is another one each time.

Most have settings of their own, such as how fast they are. `byo-scenes` says which there are, and Settings shows them. What someone has changed is a line in
`options`, such as `pipes.speed=1.5`.

Cards and emoji are the same as elsewhere: `byo_kit::scenes::furnish()` gives them to those that have some, with texts in the language of the person and the letters for them.

## With the lock screen

`byo-lock` decides when the screen is locked, and nothing here can open it. While it is locked, the saver goes on: `byo-lock` shows the buffer that
`screensaver:now` names, instead of only black. Someone who touches something sees the lock screen, and after a minute the saver comes back. If
`byo-screensaver` ends, there is black.

## Sleep

`systemctl suspend` or `pmset sleepnow` does it. `byo-lock` locks the screen before that, if it should. Displays are turned off with what there is for the
compositor around ours: `wlopm` (Wayland), `xset` (X11) or `pmset`. If there is none, the screen is only black. There is a time for sleep with a battery and one
with power, which is never at first. Not each computer is there again after it has slept.

## Objects

```
+screensavers all state=off saver=aurora
+screensaver now buffer=pixels-3 width=1920 height=1080
```

`state` is `off`, `on` or `dark`. `now` is only there while one is shown.

| Message | |
|---|---|
| `.start screensaver:all` | show it now. With `saver`, it is that one, and with the flag `dark`, the display goes off instead |
| `.stop screensaver:all` | end it |

A `screensaver-view` is a small one for others, such as in Settings: `+screensaver-view v saver=pipes options="speed=1.5" class="w-64 h-40"`. `text` is
for `message`.

A corner of the screen can start it, too: `corner-bottom-left=screensaver` or `display-off` in the domain `windows`, see
[`WINDOWS.md`](../windows/WINDOWS.md).

## Settings

In the domain `screensaver`. All times are minutes, and `0` is never.

| Key | Default | Meaning |
|---|---|---|
| `saver` | `aurora` | the ID of one, or `random` |
| `after` | `5` | when it starts |
| `text` | | what `message` shows |
| `options` | `[]` | what was changed about savers, such as `pipes.speed=1.5` |
| `folder` | | where `pictures` are from, or else the folder for pictures |
| `display-off` | `15` | when the displays are turned off |
| `sleep-battery` | `20` | when the computer sleeps if it runs on its battery |
| `sleep-power` | `0` | when it sleeps otherwise |
