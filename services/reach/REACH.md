# Reaching other devices

`byo-reach` is for devices that are used together: one is the trackpad and keyboard of another, the pointer goes from one to the next over the edge of the screen,
and sound plays on the loudspeakers of another. It talks to the same program there, over streams of [`byo-devices`](../devices/CONNECTED.md), and only does what
was allowed there: `control` for input, `play` for sound.

It is an ordinary client, with the profiles `input` and `reach`. All of it is in one thread, which hears of commands, streams and programs from others.

## Objects

| Object | |
|---|---|
| `reach main` | Takes the requests below |
| `reach-device <id>` | One that can do any of it: `device` (the ID), `name`, `kind`, `state`, and the flags `own`, `control` and `sound` |
| `screen-neighbor <id>` | One that is next to a screen: `device`, `name`, `side`, `of` (the screen), `offset`, `width`, `height`, and `state`: `ready`, `offline`, `far`, `locked`, `denied`, `connecting`, or `off` if the setting is |
| `sound-link <id>` | Sound that goes somewhere: `device`, `name`, `kind` (`play` or `microphone`), `state` (`connecting`, `asking`, `on`, `lost`), `latency` in milliseconds, and `ours` if someone here has wanted it |

### Controlling a device

A program with the profile `trackpad` makes a `remote-control`, and tells it what the hands do:

```
+remote-control pad device=<id>
.move pad dx=3 dy=-1.5
.press pad button=left
.release pad button=left
.scroll pad dx=0 dy=12 phase=start
.down pad code=KeyC key=c mod-meta
.up pad code=KeyC
.type pad text="Hello 🙂"
.do pad what=next-space
```

`dx` and `dy` are logical pixels, with whatever acceleration there is. Scrolling is to the right and down. `.do` knows `next-space`, `previous-space`, `show-windows`
and `show-desktop`. Text can have up to 4096 bytes. Keys are held until `.up`, and repeat by themselves there.

`!state 0 pad state=…` says how it is: `connecting`, `asking` (someone there is), `on`, `lost` (nothing arrives), `locked`, `failed` or `ended`. The last two have a `why`, such as
`denied`, `stopped`, `busy` or `taken`, and nothing happens until `.retry pad`. `slow` is a flag for a long way, and `missed` counts what was too late to be done.

### Requests

| To `reach:main` | |
|---|---|
| `?arrange device= side= of= offset=` | Put it next to a screen (the main one without `of`), or nowhere with `side=none` |
| `?play device= profile= anyway` | Play sound there → `link=<sound-link>`. `profile` is `music` for fewer gaps or `cable` for little delay. If it isn’t in the same network and this one is metered, the error is `metered` unless there is `anyway` |
| `?microphone device=` | The same for its microphone. Someone there is asked each time |
| `.stop` | End everything, in both directions |

`.end <sound-link>` ends one. Errors have a `text` for people.

## Input

What goes over the network is how things *are*, and not what has happened ([`wire.rs`](src/wire.rs)): how far the pointer and the scrolling went in all, which keys and buttons are held, and
the last events that weren't confirmed yet. So a datagram that is lost doesn't matter, as the next one says the same and more.

- Events happen once, and in order, also if they arrive several times. Those older than a second are left out, except for releases.
- Whoever holds a key or a button has to say so again and again. After 500 ms without a word, everything is released, and keys only repeat while there was something in the last 250 ms.
- At most 500 events in a second are done, and moving is limited, whatever the other side says.
- The size of datagrams doesn't say what someone types: small ones are always as large as others.
- Control and ⌘ change places if only one of both devices has keys as on a Mac.
- Longer text goes over the stream, and an event says when it is its turn.

The tests of both sides have a network between them that loses, delays, doubles and reorders ([`session_tests.rs`](src/session_tests.rs)).

### A controller of a game

With `kind=controller`, a `remote-control` is the [controller](../controllers/CONTROLLERS.md) of a game instead, and is only told one thing, whenever something is pressed or let go of:

```
+remote-control pad device=<id> kind=controller
.hold pad state="south=1 left-stick=0,-1"
```

`!game 0 pad wants=…` says what the game there wants, as `Wants::text` of `byo-pads` has it, so that this one can look like it. Several devices can be controllers at the same time, and someone else can have
the pointer. What goes over the network is all that is held, every 25 ms after something has changed and then every 150 ms ([`pad.rs`](src/pad.rs)). Without news for 1.2 seconds, the controller is gone there, and without an answer
for a second, the state is `lost` here. Stop in the menu bar there ends these, too, until `.retry`.

### The other side

It has a `keyboard` of its own and moves the pointer of the compositor, both with the flag `remote` (see [`INPUT.md`](../../system/compositor/INPUT.md#a-mouse-somewhere-else)). So nothing gets through while the
screen is locked, and nobody can answer what only people there may. The session ends when the screen is locked.

While someone has control, there is an icon in the menu bar with Stop in its menu, and a notification as well if the device isn't one's own. One device at a time has control. Another one
gets `busy`, unless the first hasn't done anything for 5 seconds.

## Over the edge

With the setting `one-pointer`, each `screen-neighbor` that is `ready` has a [`screen-edge`](../../system/compositor/INPUT.md#edges-of-the-screen). Whoever pushes the pointer 40 px against it within 300 ms gets to the other
device ([`cross.rs`](src/cross.rs)):

- Not in the 32 px next to a corner, while a button is held, while an app fills the screen, or while someone else controls this device.
- Only in the same network, with less than 30 ms there and back. The stream is open before, so it is immediate.
- Here, there is then a view with `pointer-lock` and `all-keys`, which gets everything. Its events go there.
- Pushing against the same edge there brings the pointer back to the same height. So does losing the connection, locking either device, sleep, and ⌃⌥⌘⌫ in any case, which nobody else gets.
- Text that was copied is there as well, but that is [`byo-together`](../together), not this.

Where the devices are is `arrangement` in the domain `devices`, a list with a line for each: `<device> side=right of=dp-1 offset=120 size=1512x982`. `offset` is how much further down,
or to the right, it begins than the screen `of`, and `size` is what it had last. Each device has a list of its own: one that should also get here has to be told so there.

## Sound

Linux only, as it needs PipeWire. On a Mac, `?play` says why not, as there is no way to be a loudspeaker for others without a driver.

For each direction, `byo-reach` runs a `pipewire` with a config of its own ([`conf.rs`](src/sound/conf.rs)), in a private folder. On this side, that is a loudspeaker with the name of the device, which people choose like any other. It
sends RTP to a port of this computer only, and we carry that in datagrams. On the other side, a second one gets them from us and plays them.

- Opus in packets of 10 ms. If one side can't do that, it is uncompressed, in packets of 5 ms.
- Whoever plays keeps 60 ms ready, 20 for `cable`, 200 for `music`, and at least 150 over a long way. If there are gaps, it goes one step up, through 20, 60, 150, 200 and 400 ms, and stays there.
- `latency` of the `sound-link` is how long it takes until one hears it, so that players can show the picture later.
- If nothing is heard of the other side for 2 seconds, whatever plays is paused, and goes on once it is back. After 30 seconds, the loudspeaker is gone.
- The microphone is only used after someone there has said yes, each time, and the icon in the menu bar says so.

Several loudspeakers at the same moment need clocks that agree, which Snapcast does. That isn't here.

## Settings

In the domain `devices`: `arrangement` and `one-pointer` (`true`).

## Files

| | |
|---|---|
| [`service.rs`](src/service.rs) | Brings everything together, and makes the objects |
| [`arm.rs`](src/arm.rs), [`sender.rs`](src/sender.rs) | A device that is controlled from here |
| [`guest.rs`](src/guest.rs), [`receiver.rs`](src/receiver.rs), [`hands.rs`](src/hands.rs) | This one being controlled |
| [`pad.rs`](src/pad.rs) | Controllers of games, on both sides |
| [`side.rs`](src/side.rs), [`cross.rs`](src/cross.rs) | Where devices are, and getting there |
| [`sound/`](src/sound) | Sound |
| [`peers.rs`](src/peers.rs), [`outside.rs`](src/outside.rs) | Streams and programs, which tests have others for |
