# Controllers

`byo-controllers` is for gamepads, joysticks and other things that games are played with. It knows the real ones, draws one on the screen, and takes
phones of people as others. Games say what suits them and get what is pressed under names of their own. While no game is
played, a controller goes through everything else, as on a console.

It is an ordinary client, with the profile `controllers`. What is on a controller, and how it is laid out and drawn, is in [`libs/pads`](../../libs/pads), which the app
Trackpad uses, too.

## For games

```
+game-controls pad for=board window=w kind=custom place=split {
  +game-control move on="left-stick dpad"
  +game-control jump on=south label=Jump
  +game-control gas on=right-trigger2 analog icon="sf:flame.fill"
}
```

All of it can be changed at any time, such as with `@game-control jump label=Swim` once someone is below water, and is different on the screen at once.

### `game-controls`

| Prop | |
|---|---|
| `window` | The window that it is for. It only gets something while that is active |
| `for` | The view that the game is in. What covers it is said from its corner |
| `kind` | What suits the game, see below. What is in it takes the place of what the kind has there, and the rest stays, unless it is `hidden` |
| `players` | How many can play, up to 8. With one, all controllers are that one |
| `place` | Of the one on the screen: `docked`, `split` or `overlay`. People can choose another one |
| `paused` | There is nothing to play now, such as in a menu. Until then, a controller goes through what is on the screen |
| `optional` | The game can also be played with fingers, so there is only one on the screen if people always want it |
| `raw` | What is pressed, without what people have changed. Only the settings need that |

| `kind` | |
|---|---|
| `gamepad` | Two sticks, a D-pad, four buttons, four triggers and so on. This is the default |
| `one-button`, `two-buttons`, `three-buttons`, `four-buttons` | Those of older consoles, with the letters that were on them |
| `six-buttons` | A B C and X Y Z, in two rows |
| `c-buttons` | A stick, A, B, Z, and four small buttons for the camera |
| `arcade` | A stick and two rows of three buttons |
| `trackball` | A ball and three buttons |
| `flight` | A stick, a throttle and a rudder |
| `custom` | Only what is in it |

### `game-control`

| Prop | |
|---|---|
| `on` | Where it is on a controller. If there are several, separated by spaces, any of them will do, and the first is where it is on the screen |
| `label`, `icon` | What is on it on the screen. Otherwise, it is what is on the controller of whoever plays |
| `analog` | How far a button is pressed matters. Otherwise, it is 0 or 1 |
| `digital` | `4` or `8`: a stick only knows that many directions |
| `kind` | How it looks on the screen, if not as usual: `button` or `slider`, and for sticks `stick`, `dpad` or `buttons`. `trackball` makes it a ball |
| `size` | `small` or `large` |
| `hidden`, `disabled` | There is no use for it now: it isn't there, or can't be pressed |

Buttons have the names that Bevy has for them: `south`, `east`, `north` and `west`, `c`, `z`, `left-trigger` and `right-trigger` (the upper ones), `left-trigger2` and `right-trigger2` (the
lower ones), `select`, `start`, `left-thumb` and `right-thumb` (pressing a stick), and `dpad-up` and so on. What is written on them depends on the controller: `south` can be A, B or ✕. There are also `left-stick`, `right-stick`, `dpad`, `left-z`, `right-z`, `trackball`, `tilt` (holding the controller at an angle, as two numbers like
a stick), `gyro` (radians per second) and `accelerometer` (m/s²).

`mode`, the button with the logo, always belongs to the system.

### What games get

```
!game-input 3 pad player=1 values="jump=1 move=0.5,-0.25"
```

`values` only has what is different now, by the names of the game. Sticks have two numbers from -1 to 1, to the right and up. A ball says how far it was
rolled since the last time. Buttons come at once. Sticks wait for the `!ack`, so a game that is slow gets fewer of them, and never old ones. If a game doesn't get anything any more, such as because
another window is active, it hears that everything was let go of. What was held before it began doesn't count.

```
!game-layout 1 pad players=1 lettering=kyoto labels="south=B\neast=A" on-screen place=overlay safe-area="0 180 0 180" shapes="jump circle 812 300 64 64\n…"
```

This comes whenever it changes: the kind of `lettering`, and what is written on each button, for hints such as “Press B”. With `on-screen`, there is one on the screen. `safe-area` is how much of each edge of `for` it covers (top, right, bottom,
left), and `shapes` is where each control is, from the corner of `for`: `<name> circle|pill|cross <x> <y> <width> <height>`.

`.rumble pad strong=0.8 weak=0.3 time=200 player=1` has it vibrate, for at most 5 seconds.

In Rust, `byo_kit::controllers` has `put` for these objects, `values` for what comes, and `Steps` for going from one thing to the next while a direction is held, as `byo-minefield` does.

## On the screen

It comes if a game wants a controller, there is no real one, and the device is a phone or was touched. `docked` is below the game, which gets smaller, as with a
[`screen-inset`](../../system/compositor/SCREENS.md). `split` is at both sides, and the game in the middle. With `overlay`, the game fills the screen, and the controls are
on top of it, with Start and Select at both sides if it is wide enough. `floating` is a small panel that people can move, resize and close, and that covers nothing by itself. On a phone that is upright, `split` is the same as `docked`.

Several fingers can be on it, and slide from one button to the next. A stick follows the finger that touches it. Tapping a stick twice and holding it is pressing it.

Themes have their own look for it, with the [skins](../../assets/themes/THEMES.md) `controller-button`, `controller-well`, `controller-cross` and so on, and others for
when it is on top of the game (`-over`). The arrows and symbols such as △ are drawn ([`symbols.rs`](../../libs/pads/src/symbols.rs)), as those of fonts are rarely in the middle. Ours has a D-pad that is one bubble in the shape of a [cross](../../system/compositor/RELIEF.md#crosses).

## Real ones

On Linux, they are read from `/dev/input`, with the buttons that the [SDL database](https://github.com/mdqinc/SDL_GameControllerDB) knows
([`data`](data)), which `SDL_GAMECONTROLLERCONFIG` can add to. Without an entry there, what the kernel says counts. They can vibrate, and some have gyroscopes. On a Mac and on Windows, `gilrs` reads them.
If a controller has no sensors and the device itself does (`iio`), as with handhelds, those count.

There is a `game-controller` object for each:

| Prop | |
|---|---|
| `name` | What it says it is called |
| `lettering` | What is written on it: `redmond` (A is at the bottom), `kyoto` (A is on the right), `tokyo` (✕ ○ □ △) or `generic`. Like our themes, they have the names of towns, not of brands |
| `kind` | The numbers of the maker and the product, as `045e-028e` |
| `player` | From 1. Whoever comes back is the same player again |
| `buttons`, `sticks` | What is on it |
| `rumble`, `motion` | It can do that |
| `battery`, `charging` | In percent |
| `from-device` | It is a phone or so somewhere else |

## Without a game

It has a [`keyboard` with `directional`](../../system/compositor/INPUT.md#without-a-pointer), whose arrows go to what is next in that direction and scroll it into view.

| | |
|---|---|
| D-pad | Go there |
| Left stick | The pointer, which is slower on what can be clicked and snaps to it. On a phone, or with `left-stick=focus`, it is the same as the D-pad |
| Right stick | Scroll |
| South, east | Confirm, and go back. With `swap-confirm`, or on a controller with `kyoto`, it is the other way around. After moving the pointer, confirming is a click |
| West | The context menu |
| North | The menus of the window |
| Upper triggers | The tab before or after this one |
| Lower triggers | Switch apps. Pressing them again goes on, and the switcher closes by itself after 0.9 seconds, or when someone confirms or goes back |
| Start | All apps |
| The button with the logo, Select | All windows, or the Home Screen of a phone |

The left stick of the controller on the screen has a [pointer of its own](../../system/compositor/INPUT.md#several-people), `stick-pointer`, like the trackpad of the keyboard. Otherwise, a mouse that holds
the stick would be what the stick moves. Confirming clicks with that one, too. It is hidden while the D-pad is used, and goes away once a real controller moves the mouse.

Sliders, steppers and text fields get the arrows once someone has confirmed on them, and until they confirm again or go back.

In a text field, this opens the [keyboard on the screen](../keyboard/KEYBOARD.md), which says with the flag `steered` of its `keyboard` that it wants all buttons. They then come as keys such as `GamepadWest`:
the D-pad or the left stick chooses a key, south presses it (and has its accents if held), west deletes, north is a space, Start is Return, the upper triggers move the caret, L2 is Shift, and R2 goes to
digits and signs.

## Apps that don't know this

For a window of `byo-wayland`, with Wayland, X11 or Wine apps, we make an ordinary controller with `/dev/uinput`, which looks like the one that most games know. Real controllers stay as
they are for these apps, unless people have changed something about them for that app. The one on the screen comes if the app has opened ours.

That needs permission for `/dev/uinput`, which nobody has by default: with it, every program that isn't in a sandbox could also make a keyboard, type into other apps, and agree to what
[only people](../../system/orchestrator/PERMISSIONS.md) may. Those who want it anyway can copy the udev rule `/usr/share/byo-os/70-byo-controllers.rules` to `/etc/udev/rules.d`. Without it, a controller is the keyboard and mouse: W A S D, arrows, space and so on, and the right stick moves the
pointer. If a mouse holds that stick on the screen, it is the pointer of its own, which apps can't lock.

## Phones as controllers

The app Trackpad has a controller, too, which looks like what the game on the other device wants. [`byo-reach`](../reach/REACH.md#a-controller-of-a-game) brings what is pressed here:

```
.hold controllers:all from=<who> name=<device> state="south=1 left-stick=0,-1"
.leave controllers:all from=<who>
```

It has to be said again and again, and the controller is gone after 1.2 seconds without it. The prop `wants` of `controller-system all` is what the game wants, as text. Programs need the profile
`controller-links` for this.

## Settings

In the domain `controllers`:

| Key | |
|---|---|
| `show` | The one on the screen: `auto`, `always` or `never` |
| `place`, `size`, `opacity` | `auto` is what the game wants. `floating` is only for people to choose |
| `moved` | Where the floating one is: `120 400` |
| `labels` | `auto`, or a `lettering` |
| `rest` | How far a stick has to go until it counts, from 0 to 0.5 |
| `navigate`, `swap-confirm`, `speed` | Without a game |
| `left-stick`, `pointer-speed` | The same: `auto`, `pointer` or `focus` |
| `rumble` | How much of it, from 0 to 1 |
| `others` | For apps that don't know this: `auto`, `controller`, `keys` or `off` |
| `changes` | What does something else, with a line for each controller |

Lines of `changes` are such as `045e-028e app=org.example.Game south=east left-stick=dpad flip=left-y rest=0.2`. `*` is for all controllers, and without `app` it is for all apps. The one that says the most counts. What is on the left
then does what is on the right does otherwise, and `none` is nothing. *Settings › Controllers* makes those for all apps.

## Files

| | |
|---|---|
| [`service.rs`](src/service.rs) | Brings everything together |
| [`games.rs`](src/games.rs) | What games want and hear |
| [`screen.rs`](src/screen.rs) | The one on the screen |
| [`navigate.rs`](src/navigate.rs) | Without a game |
| [`foreign.rs`](src/foreign.rs) | For other apps |
| [`real`](src/real) | Real ones |
| [`setup.rs`](src/setup.rs) | The settings |
