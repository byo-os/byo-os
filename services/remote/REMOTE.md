# Apps and files of other computers

`byo-remote` connects to other computers over SSH. Apps there have their windows here, as SSH is only another pipe for the protocol, and their files are
in Files. The app is Remote Apps (`byo-remote-apps`).

```
+remote all
+remote-computer c-office computer=office name=Office address="ana@office" state=connected latency=12 helper=installed
  home="remote://office/home/ana" files added
+remote-app s1 process=app-remote_office_org_byo_Notes app-id=remote.office.org.byo.Notes computer=office name=Office state=lost trying can-wait
```

## Programs

| Program | |
|---|---|
| `byo-remote` | The daemon: connections, questions, files, and which apps there are |
| `byo-remote-run` | One for each app that is open. To the orchestrator, it is the app. It passes on what that says, and [translates](#what-is-where) it |
| `byo-remote-shell` | Lets [linked devices](#linked-devices) sign in on this computer. Nothing else, so that a mistake elsewhere isn't one here |
| `byo-remote-helper` | On the other computer. It lists the apps there, and keeps them while the connection is lost |
| [`byo-buffer-feeds`](../feeds/FEEDS.md) | Around each app on the other computer, if it is there. It sends what is in a `buffer` |

Only the helper has to be installed there. Without it, files and single commands still work. `?install` puts it into `~/.local/bin`, see
[below](#the-helper).

## Computers

Those that people have added are in `~/.config/byo-os/remote.toml`. All names in `~/.ssh/config` that aren't patterns are there, too; only the names are read,
and `ssh` does the rest, so keys, agents and jump hosts work as in a terminal.

There is one connection for each, `ssh` with `ControlMaster`, that all else goes through. It runs `cat`, which sends back a line every 5
seconds. If it is lost, it is made again after 1, 2, 4 … 30 seconds. Servers allow 10 sessions in one connection if `MaxSessions` isn't
higher: that is about 8 open apps, or 4 that draw into a `buffer`, as those need two.

`ssh` asks through `SSH_ASKPASS`, which is `byo-remote` again. Each question is an `alert` that only people can answer. Passwords aren't kept.

- The key of a new computer is **never** accepted without a question, which shows its fingerprint. If the key is another one than before, there is no
  connection, and no button that would make one.
- Only what someone has just started may ask. If a connection is made again by itself and needs a password, it stays lost until someone
  presses Reconnect.
- Nothing of this computer is forwarded, neither the agent nor ports.

Keep-alives of `ssh` end a connection only after about 45 seconds without an answer. Before that, the flag `silent` says that nothing comes back.

`state` is `off`, `connecting`, `connected`, `lost` or `failed`, and `note` says why, for people. With `trying`, there is or will be another attempt. With `asking`, someone has to agree first, here or there. `helper` is
`unknown`, `missing`, `old` or `installed`. While it is being installed, `installing` says how far that is, for people.

| Request | |
|---|---|
| `?add 0 remote:all address= name= port=` | The answer has `computer` |
| `?connect`, `?disconnect` `remote:c-office` | |
| `?remove` | Takes one from the list, with its apps in the launcher |
| `?apps` | `apps` has a line for each: `kept` or `-`, ID, name, comment and icon, with tabs between, encoded as in a URI |
| `?refresh` | Have the helper look again |
| `?launch app=` or `command=` | Opens it, with the files in `paths` of that computer, such as `remote://office/home/ana/a.txt`. If nobody knows yet which apps there are, it connects first. `gone`, or `offline` if that fails |
| `?keep app= to=on` | Has it in the launcher, or with `off` not any more |
| `?install` | The helper. The answer comes once it is there. If it isn't, it has `error`, `message`, and in `details` what programs have written. If someone has stopped it, the `error` is `cancelled` |
| `?stop-install` | Ends that |
| `?add 0 remote:all device=<id>` | A linked device of someone else |
| `?reach 0 remote:c-laptop` | Exchanges keys with a linked device. The answer has `config` and `host` for `ssh -F <config> <host>`. With the flag `again`, an error could go away by itself |
| `?ssh-config 0 remote:all to=on` | See [terminals](#in-any-terminal) |

Errors can have a `message` for people. Only programs with the profile `computers` may see and ask all this.

## Linked devices

Devices from [Devices](../devices/CONNECTED.md) that have the service `shell` are there by themselves if they are one's own, with `device` instead of an `address`. Those of
others are only there if someone adds them. The flag `linked` of `remote all` says whether there are any.

```
byo-remote ── ssh, ProxyCommand=byo-devices-pipe <device> shell ── byo-devices ══ byo-devices ── byo-remote-shell ── sshd -i
```

There is no password, no address, and no question about a host key: `byo-devices` has already checked who is at the other end, and both sides tell each other their public
keys over a stream of it, with the service `shell-keys` (`keys.rs`). `ssh` then accepts only that key (`StrictHostKeyChecking=yes`, with a file for each device), and reads nothing
of `~/.ssh/config`.

**Confirming.** A device that hasn't been confirmed gets nothing. While someone is asked there, the `note` is “Waiting for confirmation…”, for as long as
`byo-devices` lets them. If it isn't confirmed, it says so and what to do, and doesn't ask again by itself. The key only goes over a stream with the feature `shell`, so the other
device neither gets nor saves it before that.

**The giving side** (`shell.rs`) starts one `sshd -i` for each stream, as the person who is logged in:

- It listens nowhere, and has no port. Its config and the file with the one key that counts are in a folder with mode 0700 that goes with the stream. So a key is worth nothing in
  the network, or for another device.
- The line of the key has `restrict,pty`, and the config `DisableForwarding`: no ports, no agent and no X11, in neither direction. So `ssh -L` and `-J` don't work with linked devices.
- If the grant ends, `byo-devices` ends the stream, and `sshd` with all that it has started for it ends within seconds. A key that is still saved can't be used, as nothing gets to
  an `sshd` without a new grant. Keys of devices that aren't linked any more are deleted within two minutes.
- Whoever signs in gets `XDG_RUNTIME_DIR`, the address of D-Bus and `XDG_DATA_DIRS` of the session, and in `BYO_PROGRAMS` the folder with our programs, where the helper is found.
- `sshd -t` tests the config before the first key is given out. Without `sshd`, the other side hears `no-sshd` and explains what to install.
- On a Mac, `sshd` has to be from Homebrew (`brew install openssh`). Apple's always makes a new audit session once someone has signed in, which only root may, and ends if that fails
  (“Could not create new audit session”). No option turns that off.
- 8 connections for each device, 32 in all, of which the last 8 are only for one's own (`Limits` of `byo_peers`). A device of someone else shows a notification while it is signed in.

What others may do can't be limited to certain apps: nearly every app has a dialog that shows all files, so that would only look safe. Whoever may use `shell` can do all that one
can do oneself.

Streams are asked for and taken with the `Asker` of `byo_peers`, which `peers.rs` makes. `byo-remote-host` and `byo-remote-desktop` use it, too, and `screens.rs` has what those two say to each other.

### In any terminal

`~/.config/byo-os/ssh_config` has a `Host` for each linked device that was connected once. If someone wants that, and only then, one `Include` for it is added at the beginning of
`~/.ssh/config`, so that `ssh laptop` works in any terminal. The rest of that file stays as it is. A name that is already in there keeps its meaning, and the device is
`byo-<id>` then. `?ssh-config 0 remote:all to=off` removes the line. The flag `ssh-config` of `remote all` says whether it is there.

## The helper

It has to be one for the system of the other computer, which `uname` says (`target.rs`). The first of these that runs there is taken (`install.rs`):

1. One **next to our programs**: `byo-remote-helper-linux-aarch64` and the like, or `byo-remote-helper` if it is the same system. `./build.sh --helpers` builds
   all of them ahead.
2. One that was **built before**, in `~/.cache/byo-os/remote-helper`. Each version of the source and each system has its own there.
3. It is **built here** (`making.rs`), if there is `cargo`. This happens once for each system.
4. It is **built there**, if that computer has `cargo`, and someone agrees. This also works for systems that aren't in our list.
5. Otherwise, a message says what is missing.

All of its source is in `byo-remote` itself, so nobody has to find the folder that it was built from, and it is always the version that fits. It has
no dependencies, and must not get any: so nothing is downloaded, and no C compiler is needed. For Linux, it is a static program with musl, linked
by Rust's own `rust-lld`, which runs on all distributions.

| Systems | Built on |
|---|---|
| Linux on x86-64, 64-bit ARM, and 32-bit ARM (ARMv7) | any computer with Rust |
| macOS on Apple silicon and Intel | only a Mac, with the tools of Xcode |

Rust needs its standard library for each of them. If that isn't there, someone is asked before `rustup target add` gets it. Without `rustup`, such as
with the Rust of a distribution, it can't be added here. The version of Rust is that of `rust-toolchain.toml`, if `rustup` has it, or else the default one.

It is a `task` that can be stopped, and what is built has the lowest priority. A build on the other computer ends if the connection does, and nothing of the source stays there.

The new helper is copied next to the old one, and has to answer `--version` with the same version as ours. Only then does it take the place of the old one, in one
step. Apps that are open go on with the old one until they quit. `~/.local/bin` counts before other folders, so an older helper of the system isn't in the way.

The commands for the other computer are fixed scripts. What it says is never a part of one, nor of one here: the name of its system only chooses a line of our list.

If the version (`VERSION` in `helper/src/lib.rs`) is another one than ours, `helper` is `old`, and Remote Apps offers to update it. If an app can't be opened because the
helper is missing or old, the alert has a button for that, too. Change the version if both ends wouldn't understand each other any more.

`byo-remote --helpers <folder>` only builds all of them, into a folder, without the desktop.

## Apps

An app of another computer is an app like any other: `byo-remote` writes `~/.local/share/applications/remote.office.org.byo.Notes.desktop`, which starts
`byo-remote-run office org.byo.Notes`. So `byo-apps` knows it, it can stay in the dock, and is found in the launcher if someone has added it there. Its
icon is copied. If there is no connection when it is started, one is made.

The helper lists apps that speak our protocol (`X-BYO-Protocol`). Others need `byo-wayland` and `byo-buffer-feeds` there, which a computer with BYO/OS has: each of them
gets a `byo-wayland` of its own, whose windows are shown here. Without these, or if an app needs a terminal, the helper only says how many there are.

## If the connection is lost

With the helper, the app goes on. Both ends keep what the other one hasn't confirmed: 8 MB there, and then the app has to wait when it
writes. When there is a connection again, both go on at the byte where they were, so nothing is lost or done twice. Meanwhile the windows
stay as they are, covered by “Connection to “Office” lost”, and `byo-remote-run` answers the pings of the orchestrator. After 12 hours without a connection, the
app is ended there. If it has ended, or the other computer was restarted, there is Open Again.

A command without the helper ends with the connection. Nothing of it can be resumed.

If `byo-remote` ends, the connections do as well, and are made again when it is back. If `byo-remote-run` or the orchestrator ends, the app
there is told to end; it can't be shown again, as the objects that it has made are gone.

## What is where

Controls, text, icons, fonts, windows, menus and the look are those of this computer. Files and programs are those of the other one. Paths and shared
memory of one mean nothing on the other, so `byo-remote-run` changes what goes through (`translate.rs`):

| What the app says | Here |
|---|---|
| Paths in `file-view`, `file-browser`, `file-dialog`, `file-icon`, `thumbnail` | Places, such as `remote://office/home/ana`. Views begin in the home folder there, and `within` keeps people from leaving that computer |
| Paths in anything else | Gone, as someone here would open a file of this computer |
| The folder of a `catalog` | Gone, but the translations in it are read and added as text, see [`LOCALIZATION.md`](../localization/LOCALIZATION.md#apps-on-other-computers) |
| `?open` and `?launch` with files | The app for them on the other computer, which the helper finds |
| `?open` with a website or `mailto:` | People are asked, and then it opens here |
| Its answer to `?paste` | Only the data itself, never a `path`. Lists of files become places |
| `app-id` | `remote.<computer>.<app>`, whatever it says |
| `setting` | In a domain of its own, `remote.<computer>.…` |
| `parent`, `@` and so on with an ID of others | Gone |
| Images (`G`) | Only with the data itself |
| `buffer` | Has memory of this computer. Only its colors are what the app says, see [`FEEDS.md`](../feeds/FEEDS.md) |

The other way around, places of its computer become its paths, and all other paths are left out. `?paste` always asks for the data
(`inline`), up to 32 MB. What was copied on this computer has no name for it. So files can be copied within its computer, but a file of this one can't be pasted into or
dropped on such an app. In Files, that works.

## Files

`byo-remote` is a [source](../files/FILES.md#sources) with the scheme `remote`. `remote://office/home/ana` is at the side in Files while there is a
connection. It uses SFTP, which nearly all SSH servers have, so it works without the helper. Folders that are shown are looked at every 5 seconds. Thumbnails are only
there if the other computer answers within 50 ms. To be fast over long ways, more and more parts of 32 KB are on their way at once (`window.rs`): 1 MB at first, and up to 8 MB
as long as that makes it faster. Nothing that is there is ever written over. Links in folders are left out when they are copied to
this computer, as they would lead to something else here.

## What an app there can't do

`byo-remote-run` has the profile [`remote`](../../system/orchestrator/FIREWALL.md#apps-of-other-computers), which lists what is allowed and denies everything else. The orchestrator
doesn't trust it although it is one of ours, and `byo-remote-run` refuses to run under another name. An app there is treated as if it were hostile, and so is the
helper: what they write is data, with limits for how much, and names of files are checked before anything is written here.

What it still can do is to look like something else in its own window. So `byo-windows` has a badge with the name of the computer in each of them,
which the app can neither hide nor change, except in the full screen.

## Not there

- Only certain apps for devices of others, see [above](#linked-devices)
- Videos in `media-view` and websites in `web-view`, as the daemons for these are here, and their files there. Their sound isn't sent either
- Sharing and printing from apps there, and their own fonts
- “Open With” for apps of other computers. They open files of theirs that are opened from there
- Saving passwords
