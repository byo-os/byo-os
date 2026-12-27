# Audio Mixer

`byo-mixer` shows and changes what [`byo-hardware`](../../services/hardware/HARDWARE.md) says about sound, in one of two modes. It
doesn't know PipeWire itself.

## Mixer

A list with the default output and input, and a row for each app: volume, mute, and which device it uses. If an app plays several
things at once, such as a browser with two tabs, the row is for all of them, and opens to show each.

The bars show how loud something is. The app asks for that some 15 times a second with `?level`, together with a `?frame`, which isn't
answered while nobody can see the window. That of the input is off at first (`input-level`), as it turns on the microphone.

## Switchboard

What gives sound is at the left, what takes it at the right. People drag from one socket to another to connect them, in either direction.
A cable goes away with a click on it and Delete, or with the right button. “Show Channels” has a socket for each channel. Once an app records
something, the loudspeakers are at the left, too, so that it can also record what they play.

Cables are sent as `.link` and `.unlink`. WirePlumber still decides about new streams, and may connect one again that it has connected
itself. An app that should always play somewhere else is better set in the list, as that is remembered.

| | |
|---|---|
| `model.rs` | what the objects mean |
| `board.rs` | where cards, sockets and cables are, and what the pointer is on |
| `cables.rs` | draws the cables into a `buffer` |
| `draw.rs` | everything else that one sees |

## On macOS

There are the devices with their volume, and which apps play or record something. The rest needs a process tap, see “Where it is from” in
`HARDWARE.md`. There is no switchboard, as nothing says `links`.

## Settings

In the domain `mixer`: `mode`, `channels`, `levels` and `input-level`.
