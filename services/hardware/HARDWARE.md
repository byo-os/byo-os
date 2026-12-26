# Sound, networks, Bluetooth, power

`byo-hardware` has an object for each device, network and so on. Others show them and say what should
be different: the panel has the ones that are needed often, with the keys for volume and brightness,
and Settings has pages for all of it. Neither knows PipeWire or NetworkManager, and another program could take the place
of either side.

| Type | Props |
|---|---|
| `audio-device` | `name`, `direction=output` or `input`, `volume` from 0 to 1, and the flags `muted` and `chosen`, if it is the one that is used |
| `audio-stream` | an app that plays something: `name`, `app-id`, `volume`, `muted` |
| `radio` | `kind=wifi` or `bluetooth`, `name`, and the flags `on` and `scanning` |
| `network` | `name`, `kind=wifi`, `wired` or `vpn`, `state=available`, `connecting` or `connected`, `strength` in percent, and the flags `secure` and `saved` |
| `bluetooth-device` | `name`, `state=available` or `connected`, `battery` in percent, `looks` (an icon's name such as `audio-headset`), and the flag `paired` |
| `battery` | all together: `level` in percent, `state=charging`, `discharging`, `full` or `holding` (plugged in, but it isn't charged to spare it), and `left`: how many seconds until it is full or empty |
| `power-profile` | `chosen`, one of `all`: `power-saver`, `balanced`, `performance` |
| `backlight` | `level` from 0 to 1 |

What isn't there has no object: a computer without Wi-Fi has no `radio` for it.

## Changing something

```
.set hardware:sound31 volume=0.4
.set hardware:sound31 muted=true
.set hardware:sound32 chosen=true
.set hardware:wifi on=false
.set hardware:profile chosen=power-saver
.set hardware:backlight level=0.7
.scan hardware:bluetooth
.disconnect hardware:net2
.forget hardware:net2
```

The object changes once it is so, which takes a moment. A slider should show what someone has chosen
until then.

Connecting is a request, as it can go wrong:

```
?connect 0 hardware:net3 password="correct horse"
.connect 0
?connect 1 hardware:net3 password=wrong
.connect 1 error=password
```

| `error` | |
|---|---|
| `password` | there is none, or it is wrong |
| `refused` | the other device or someone in front of it didn't want it |
| `timeout` | nobody has answered |
| `not-supported` | networks of companies that want a name and a certificate |
| `failed` | something else. The log says what |

A new Bluetooth device is paired first. If it shows a number, people are asked with a `notification` whether
that is the right one.

Which networks are near says where someone is, and passwords are nobody's business. So only programs with the
profile `hardware` see `network` and `bluetooth-device`, or may change any of this. See
[`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).

## Where it is from

| | |
|---|---|
| Sound | PipeWire, with `pw-dump` and `wpctl` of WirePlumber |
| Networks | NetworkManager, over the D-Bus of the system |
| Bluetooth | BlueZ, the same way |
| Battery and profiles | UPower and `power-profiles-daemon` |
| Brightness | `/sys/class/backlight`, or `logind` if one may not write there. `BYO_BACKLIGHT` is another folder, for tests |

Without one of them, its objects aren't there, and come if it starts later.

`python-dbusmock` has templates for all of the D-Bus services, so this can be tried without the hardware: start them on a bus of
their own, and set `DBUS_SYSTEM_BUS_ADDRESS`. PipeWire can have a null sink.
