# Sound, networks, Bluetooth, power

`byo-hardware` has an object for each device, network and so on. Others show them and say what should
be different: the panel has the ones that are needed often, with the keys for volume and brightness,
and Settings has pages for all of it. Neither knows PipeWire or NetworkManager, and another program could take the place
of either side.

| Type | Props |
|---|---|
| `audio-device` | `name`, `direction=output` or `input`, `volume` from 0 to 1, and the flags `muted` and `chosen`, if it is the one that is used |
| `audio-stream` | an app that plays or records something: `name`, `app-id`, `direction=output` or `input`, `detail` (such as the title of a song), `icon`, `volume`, `muted`, the `device` it uses, and the flag `device-chosen` if that isn't just the default one |
| `audio-port` | one channel of a device or stream: which one it is `of`, `direction=output` if it gives sound or `input` if it takes it, `name`, `channel` such as `FL`, `number`, and the flag `monitor` if it gives what a loudspeaker plays |
| `audio-link` | a connection `from` one port `to` another |
| `audio-system` | what all of these are from: `name`, and what it can do, with the flags `streams`, `links` and `levels` |
| `radio` | `kind=wifi` or `bluetooth`, `name`, and the flags `on` and `scanning` |
| `network` | `name`, `kind=wifi`, `wired` or `vpn`, `state=available`, `connecting`, `connected`, `away` (a known one that isn't near) or `unplugged`, `strength` in percent, and the flags `secure`, `saved` and `metered` (what goes over it may cost something, if NetworkManager knows) |
| | also what it has got: `address` with the length of its prefix, `address6`, `router`, `router6`, `dns` and `search` (one per line), `interface`, `hardware-address`, `speed` in Mbit/s, and for Wi-Fi `security` (`none`, `open`, `wep`, `wpa2`, `wpa3`, `wpa2-wpa3`, `enterprise`), `channel` and `band` in GHz |
| | and with the flag `configurable`, what is saved about it: the flag `auto`, if it is connected to by itself, and `metered-setting=auto`, `yes` or `no` |
| `network-system` | what all of these are from: `name`, and the flags `join`, `configure` and `import` for what it can do |
| `bluetooth-device` | `name`, `state=available` or `connected`, `battery` in percent, `looks` (an icon's name such as `audio-headset`), and the flag `paired`. Those that are paired have an `address`, and `auto` if they may connect by themselves |
| `battery` | all together: `level` in percent, `state=charging`, `discharging`, `full` or `holding` (plugged in, but it isn't charged to spare it), and `left`: how many seconds until it is full or empty |
| `power-profile` | `chosen`, one of `all`: `power-saver`, `balanced`, `performance` |
| `backlight` | `level` from 0 to 1 |
| `orientation-sensor` | which side of a phone is `up`: `top`, `right`, `bottom` or `left`. Without `up`, it doesn't know, such as on a table. It is only there while a `screen` is that of a phone, and the sensor only runs then |
| `system-clock` | the time zone as `zone`, and the flags `sync` (it is set automatically), `can-sync` and `changeable` |
| `system-language` | `language`, such as `de_DE.UTF-8`, those that are `available` (one per line), and the flag `changeable` |
| `print-system` | is there if printers can be asked for |
| `printer` | `name`, `printer` (what programs call it), `state=ready`, `printing` or `paused`, `place`, and the flag `default` |
| `print-job` | `job`, the `printer` it is for, `user`, and `size` in bytes |
| `user-account` | `name`, `login`, `picture`, and the flags `own` and `changeable` |
| `storage` | a disk: `name`, `path`, `size` and `free` in bytes, and the flag `system` |
| `host-settings` | only on macOS: the program that changes what we can't |

What isn't there has no object: a computer without Wi-Fi has no `radio` for it. An `audio-device` with the flag `fixed` has no volume that
could be changed, and with an `audio-stream` like that, nothing can be done at all.

## Changing something

```
.set hardware:sound31 volume=0.4
.set hardware:sound31 muted=true
.set hardware:sound32 chosen=true
.set hardware:sound40 device=hardware:sound32
.set hardware:sound40 device=""
.link hardware:sound40 to=hardware:sound32
.unlink hardware:port55 to=hardware:port60
.set hardware:wifi on=false
.set hardware:profile chosen=power-saver
.set hardware:backlight level=0.7
.scan hardware:bluetooth
.disconnect hardware:net2
.forget hardware:net2
.set hardware:net2 auto=false metered=yes
.set hardware:blue4 name="My headphones" auto=true
.set hardware:clock zone=Europe/Lisbon sync=true
.set hardware:clock time=1798000000
.set hardware:language language=pt_PT.UTF-8
.set hardware:printer-Office default=true
.cancel hardware:job-Office_12
.set hardware:user-1000 name="Ana Silva" picture=/home/ana/me.png
.scan hardware:printers
.show hardware:host-settings page=clock
```

The system asks for a password if one is needed for that. The time and the language can only be those that make sense, and nobody can
change the account of someone else. Printers, users and disks are only looked at every few minutes, unless `.scan` says that someone
wants to see them.

The object changes once it is so, which takes a moment. A slider should show what someone has chosen
until then.

Without a `device`, an app uses the default one again. `.link` connects something in addition to what it is connected to. Both ends are
devices and streams, whose channels are matched (left to left, and one channel to both sides), or single ports.
WirePlumber may connect again what it has connected itself, such as when the default device changes.

How loud something is right now is a question:

```
?level 0 hardware:sound40
.level 0 peak=0.4210
```

It is the loudest since the last time, from 0 to 1, or `error=not-supported`. The first question begins to listen, and that ends
3 seconds after the last one, so ask some 15 times a second for as long as someone looks at it. Only the peak leaves
`byo-hardware`. Asking about a microphone turns that on.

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
| `login` | networks of companies want a `user`, too |
| `domain` | which server may ask for the password isn't known, see below |
| `not-supported` | there is no way to do that here |
| `failed` | something else. The log says what |

Networks of companies (802.1X) take `user`, `password`, `method=peap` or `ttls`, `anonymous` (the name that everyone may see) and `domain`,
such as `example.com`: the certificate of their server has to be for that. Otherwise, anyone could name a network like theirs and get
the password, so without a `domain`, there has to be `unverified=true`. Certificates of people aren't supported.

A new Bluetooth device is paired first. If it shows a number, people are asked with a `notification` whether
that is the right one.

Which networks are near says where someone is, and passwords are nobody's business. So only programs with the
profile `hardware` see `network` and `bluetooth-device`, or may change any of this. See
[`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).

## Setting up networks

```
?join 0 hardware:networks name=Attic security=wpa2 password=…
?settings 0 hardware:net2
.settings 0 method=manual address=192.168.1.20 mask=255.255.255.0 router=192.168.1.1 method6=auto dns=9.9.9.9 search="" proxy="" auto
?configure 0 hardware:net2 method=auto method6=auto dns="9.9.9.9 2620:fe::fe"
.configure 0 trial=30
.keep hardware:net2
?import 0 hardware:networks path=/home/ana/office.conf
```

`?join` is for networks that don't say that they are there. `?configure` wants everything that `?settings` has. `method` is `auto`, `manual` or
`off`, `mask` can also be the length of a prefix, and `proxy` is the address of a script. All of it is checked first: `error=invalid`
says which `field` makes no sense.

A mistake could cut someone off from the computer that they are changing. So if the network is in use, it is connected to anew, and everything
is as before if that doesn't work (`reverted`), or if there is no `.keep` in the `trial` seconds. `.revert` goes back at once.
NetworkManager has a checkpoint for that, which also works if `byo-hardware` ends. Only one can be tried at a time (`busy`).

`?import` takes files of WireGuard and OpenVPN, with `nmcli`. Errors are `file` (it is something else), `file-name` (WireGuard names the
interface like the file, with up to 15 letters), `plugin` (NetworkManager can't do OpenVPN) and those above.

Passwords only go to NetworkManager: they are in no object, no log and no argument of a program.

## Feeling keys

`key-feedback` says what the computer can do when a key on the screen is pressed: the flag `sound` if it can click, and `haptics` if it can vibrate.
`.tap` does it, with the same flags. Only the [keyboard](../keyboard/KEYBOARD.md) may send that.

```
+key-feedback key-feedback sound haptics
.tap hardware:key-feedback haptics
```

The sound is a few milliseconds long, made here, and played with `pw-play`, `paplay` or `afplay`. Motors are those that `feedbackd` has, as on phones with
Linux. This was not tried with a real one yet.

## Where it is from

| | |
|---|---|
| Sound | PipeWire, with `pw-dump`, `pw-metadata`, `pw-link`, `pw-record` (for levels) and `wpctl` of WirePlumber. CoreAudio on macOS |
| Networks | NetworkManager, over the D-Bus of the system |
| Bluetooth | BlueZ, the same way |
| Clock and language | `timedated` and `localed` of systemd, and `locale -a` |
| Printers | CUPS, with `lpstat`, `lpoptions` and `cancel`, on both systems. Those in the network that need no driver appear by themselves |
| Users | `getent passwd`, and AccountsService for changes. `dscl` on macOS |
| Disks | `df` |
| Which side is up | iio-sensor-proxy (`net.hadess.SensorProxy`), over the D-Bus of the system |
| Battery and profiles | UPower and `power-profiles-daemon` |
| Brightness | `/sys/class/backlight`, or `logind` if one may not write there. `BYO_BACKLIGHT` is another folder, for tests |

Without one of them, its objects aren't there, and come if it starts later.

On macOS, there are the devices, with their volume, and which apps play or record something. Changing the volume or the output of an
app would need a process tap (macOS 14.2) with its permission, and playing its sound again ourselves. That isn't done yet, and would
go into `mac.rs` and `core_audio.rs`. Levels would need the permission for the microphone, so there are none.

The rest of macOS is in `host.rs`, from `networksetup`, `ifconfig`, `ipconfig`, `scutil`, `pmset` and `system_profiler`: networks with their addresses, VPNs,
which can be connected, the battery, Bluetooth devices and the time zone. Wi-Fi can be turned on and off. Joining networks, changing
addresses and pairing need an administrator, a password in the arguments of a program, or private interfaces, so
`host-settings` opens the page of System Settings instead. macOS only tells programs with the permission for locations what the Wi-Fi is called.

`python-dbusmock` has templates for all of the D-Bus services, so this can be tried without the hardware: start them on a bus of
their own, and set `DBUS_SYSTEM_BUS_ADDRESS`. PipeWire can have a null sink.
