# Several devices as one

`byo-together` makes ordinary objects of someone's other devices appear on this one: what was copied there, notifications, what plays, what
one was doing, settings and printers. So nothing else has to know that there are other devices.

`byo-devices` knows the devices, and makes the connections ([`CONNECTED.md`](../devices/CONNECTED.md)). For each device that is online, and each
feature that it has allowed us, we open a stream of the service `objects`. That is an ordinary client of the orchestrator *there*, with a profile
that allows only this feature, such as `peer-clipboard`. So we write `#observe notification` there, and `+notification` here, and send what
someone does with it back as the event or request there.

What comes from there is only data. Everything has a limit, unknown props are left out, and what is shown is made anew from what we know.
`byo-devices` also removes all props with paths, so they have other names between devices.

## What is opened by itself

A stream may make the other device ask someone (“Let “Laptop” see your notifications?”). Nobody should be asked about something that nobody has begun, so we
only open what is in `granted` of its `linked-device`: what this device may do there without a question. `may` isn't enough, as it also has what someone would be asked
about first. Without `granted`, nothing is opened. This is the same for all features, and for the printers of a family. If a grant is given later, the stream is opened then,
and if it is taken away, it is closed.

The only exception is *Use Settings from “Laptop”*. Someone has chosen that, so that device may ask about it.

## Settings

Domain `together`. All but `notifications` are on, and each of the others also stops what this device gives to others.

| Key | Meaning |
|---|---|
| `clipboard` | Shared Clipboard |
| `notifications` | Show the notifications of this device on the others. Off at first. It says nothing about those of others here |
| `notifications-off` | Apps whose notifications stay where they are, by name or ID, one per line |
| `players` | What plays on other devices |
| `continue` | Continue on Other Devices |
| `settings` | The same settings and themes on all devices |
| `printers` | Printers of other devices |

Who may do what at all is a grant of `byo-devices`. A device that is `lost` is treated as if it were offline. These settings themselves are never synchronized.

## Shared clipboard

Each device says that something was copied on it, and never passes on what it has from others, so nothing goes in circles:

```
+shared-clipboard c1a2-7 types="text/plain,text/html"
?age 0 together:c1a2-7                    → .age 0 seconds=3.200
?paste 1 together:c1a2-7 type=text/plain  → .paste 1 type=text/plain size=900000 data=… copy=5
?part 2 together:c1a2-7 copy=5 at=262144  → .part 2 data=…
```

The newest counts, by how long ago it was, not by a clock. If two were copied within a second, the ID of the device decides, everywhere in the same way.
Here, it is a `clipboard` with `remote` and `from=<name of the device>`. Its data is only fetched when someone pastes, and then it gets the flag `pasted`.
Nobody should ask for it before, such as a history: with `remote`, `?paste` means that someone pastes.

- After 2 minutes, it is gone, and what was copied here before is back. For that, `byo-clipboard` gets `?keep` before ours appears, and offers its
  own again with the flag `again`, which means that it isn't something new.
- What has `secret`, or a type by which password managers say so, isn't even mentioned to others.
- Files aren't offered, as a path means nothing elsewhere. Use *Send to Device* for them.
- Up to 100 MB. Text with `inline` is up to 32 MB.
- Before the computer sleeps, up to 64 KB of text is sent along (`leaving`), so it can still be pasted elsewhere. That needs logind, so not on macOS.

## Notifications

One from another device is a `notification` with `from-device`, the same buttons, and the icon by name. The device that it is from owns it: whatever someone does
here is done there, and then it is gone everywhere. If that device isn't online, dismissing it is made up for later, up to 7 days, unless
it has changed since.

| Prop | Meaning |
|---|---|
| `from-device` | The name of the device. Those with it are never passed on |
| `same` | Set by apps: what it is about, such as the ID of a message. If two devices have a `notification` with the same, only one is shown, and dismissing one dismisses both |
| `sensitive` | Set by apps: while others can see the screen, there is only “New message” |
| `quiet` | Only in the list, not on the screen |

They stay on their device until someone turns on *Show notifications on my other devices* there (`notifications`). That takes two things:

- The switch. While it is off, nothing leaves the device: its `byo-devices` reads the same setting, refuses the feature `notifications` to everyone whatever the grants say,
  and ends the streams that are open. The others then remove what they have shown. `gives` in `device-use` says that it is on.
- The grant `notifications` of `byo-devices` for each device, which is *Ask the first time* at first. We can't change grants, as whoever may do that could also allow a terminal. When someone
  turns the switch on, we look with `?grants` which own devices don't always have it, and open the page of that device in Devices. If there are several, a notification has a button for each.
  For a device that is linked while it is on, the same notification comes once (`giving.json` has those that were mentioned).

Turning the switch off doesn't change the grants, so they count again once it is on. As `device-use` goes over the same streams, a device only knows whether someone
uses another one if the switch is on there, too. Otherwise, its own notifications also pop up while someone uses the other one.

Each device says whether someone uses it:

```
+device-use use state=active|idle from="<IDs of devices whose notifications it shows>" [gives] [elsewhere]
```

It is `idle` after a minute without input. While someone uses another device that shows ours, there is `elsewhere`, and `byo-panel` doesn't let any but
critical ones pop up. What arrives here is `quiet` while someone uses another device and not this one. If nobody uses any, all show it.

What is older than 10 minutes when a device comes is only in the list.

## What plays

A `media-player` with `from-device`, title, artist, position and what it can do. `play`, `pause`, `play-pause`, `stop`, `next`, `previous`, `seek`
and `set-volume` go there. Covers don't, as they are files. Keys of the keyboard should prefer players without `from-device`.

## Continuing on another device

An app says what someone does in a window:

```
+activity a1 window=w type=org.byo.Maps.view title="Lisbon" state="geo:38.72,-9.14?z=12"
+activity a2 window=w-3 type=org.byo.Browser.page title="BYO/OS" url="https://example.org"
+activity a3 window=w1 document="/home/ana/a.txt" title=a.txt
```

| Prop | Meaning |
|---|---|
| `window` | The app's window. Only the activity of the active window counts |
| `type` | What only apps that know it can go on with. They list it in `X-BYO-Continue` |
| `url` | `http`, `https`, `geo` or `mailto`, which any app can open instead |
| `state` | Where exactly, for the app itself, up to 3 KB. It isn't a place for content |
| `document` | The path of a file |
| `title` | For people |

At least one of `type`, `url` and `document` has to be there. An app must not say anything about private windows, or what is locked. It changes the object
as often as it wants, as nothing of it is sent before someone asks.

Other devices only hear of the app (`shared-activity` with `app-id`, `app`, `program`, `icon`, `type`, `has-url`, `has-document`), and for 10 minutes after its window
was active. Not while the screen is locked. There, it is

```
+continue-item o4 from-device="Ana’s Phone" from-kind=phone app=Maps app-id=org.byo.Maps icon="app:byo-maps"
```

at the end of the dock. `!activate` with a `seat` (and `token` or `from`, see [Tokens](../windows/WINDOWS.md#tokens)) goes on with it: we ask the other device
with `?continue` what it is, and then try, in this order,

1. an app here with that type: `?continue 0 apps:byo-maps type=… state=… url=… title=…` to `byo-apps`, which starts it if necessary, and sends it
   `!continue 0 main …` with the same props. `handled=false` means that it can't
2. the `url`, with `?open`
3. the `document`, with the app of the other device in a window here: `?launch 0 remote:c-office app=byo-editor paths="remote://office/home/ana/a.txt"`. So the
   file itself is changed, and not a copy. That needs a `remote-computer` of
   `byo-remote`, which connects when it is asked to

An app must take these like any link from the web. If nothing works, a notification says so, and whether it is this device or the other one that can’t.

## Settings and themes

`src/classes.rs` says for each key whether it is the same for everyone's devices (`Person`), only on devices of the same kind and system (`Kind`), or never leaves this
one (`Device`). What isn't listed stays here. That is also so for everything about who gets data, what is asked before something is done, commands,
folders and hardware. A test compares the list with that of `byo-config-editor`.

```
+shared-settings settings state=alone|joining|joined protocol=1 epoch=… changed=42 [kept="<IDs of devices>"] [status=…] [problem=…]
?changes 0 together:settings after=17 epoch=… from=<device> [joining]  → epoch= upto= clock= values=<JSON> [more], or error=wait|off
?part 1 together:settings name=<hash>.jpg at=0                         → size= data=, or error=unknown|off
```

- Each value has a stamp of time, a counter and the device. The later one wins, everywhere, in whatever order they arrive. Stamps from more than 5 minutes in the future are refused,
  and `problem` says whose clock is wrong.
- Removing a setting is a change as well.
- They are written with `?edit` of `byo-settings` and what was there before (`was`), so a change of someone at the same moment isn't lost.
- A device that joins others that have settings already takes theirs. If someone has set something up here, they are asked first. What was here before is in
  `~/.local/state/byo-os/together/backups` for 30 days.
- Two new devices both ask whose settings should count, and one answer is enough. After *Use Settings from “Laptop”*, the laptop hears of it with `joining`. After *Keep Settings of This Computer*,
  `kept` has the devices that were there, and those don't ask any more. One that is added later asks again. So there is a stream for this also before anybody has chosen anything, but no values go over it.
- Themes and the pictures of the desktop go along by the hash of what is in them, up to 64 MB each. Those above 5 MB wait for a network that isn't metered.
- Of fonts, only the names are the same. One that isn't installed is shown as another, as always.
- If a key changes more than 5 times in a minute, two programs may be fighting over it. It is left alone for an hour then.

`status` and `problem` are texts for Settings.

## Printers

A printer of another device is a `shared-printer p3 name="Office" from-device="Ana’s Laptop" state=idle`. It isn't a `printer`, as nothing about it can be changed here.

```
?print 0 together:together printer=together:p3 path=/run/…/a.pdf title=Letter copies=2 sides=one|long|short [gray] [collated] paper=A4
```

The answer has `taken`, and the file may be removed then, or `error` with a text for people. `byo-pickers` does that for its dialog. How far it is, is a `task`.

There, the job goes to `together:printing`, a `shared-printing`: `?print-begin`, `?print-part`, `?print-end` and `?print-cancel`. A job has an ID that can't be guessed. So it goes on after the
connection was cut, and is never printed twice, also not after a restart: if it isn't known whether it was, we say so instead of trying again. Only PDFs are
taken, up to 200 MB, and only the options above are passed to `lp`. Jobs that still wait are gone if this program ends.

## Files

In `~/.local/state/byo-os/together`, only for this user: `settings.json`, `notifications.json`, `giving.json`, `printed.json`, `print/` with jobs of others until they are printed, and `backups/`.
Pictures from other devices are in `~/.local/share/byo-os/together/files`, and themes with all others in `~/.local/share/byo-os/themes`.

## How it is made

Each feature is a state machine in its own file, which gets commands and says what should be done (`Cx`), without files, threads or a clock. `disk.rs`, `streams.rs`, `lp.rs` and
`sleep.rs` do that. `src/tests` has a world of several devices with orchestrators, cut connections, restarts, wrong clocks and
messages that arrive in random order.
