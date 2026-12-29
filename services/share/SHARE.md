# Sharing

`byo-share` shows what someone can do with a file, a link or a text: give it to another app, send it to a person, copy,
save or print it. An app only says what there is. The person in front of the screen decides who gets it.

```
+share share parent=main paths="/home/ana/a.png\n/home/ana/b.png"
!done 0 share
-share share
```

| Prop | Meaning |
|---|---|
| `text` | A text |
| `url` | A link. `file:` is a file, and `javascript:` or `data:` aren't shared |
| `paths` | Files and folders on this computer, one absolute path per line |
| `title` | What to call it. Otherwise that is the name of the file, the site, or the first line |
| `name` | The text is a file with this name, such as `Ana.vcf`. That is also how an app in a [sandbox](../../system/orchestrator/SANDBOX.md) shares a file of its own |
| `name` with one file in `paths` | They get a copy with this name, up to 100 MB. That is for files with names that mean nothing to people |
| `type` | What is in that file, or in the only one in `paths`, if its name doesn't say it |
| `parent` | The window that it is a [sheet](../windows/WINDOWS.md#sheets) of |
| `anchor` | Without a window: the view, such as a button, that a panel is next to. Without that, too, the panel is in the middle |
| `seat` | Who shares it |

It has to be at the top level. A text and a link can be shared together.

On a [phone](../PHONES.md), it comes from below, as wide as the screen, also without a window. If that has a monitor, it is
on the screen with its `anchor`.

| Event | Meaning |
|---|---|
| `!done` | Something was chosen |
| `!close` | Nothing was, or there was nothing to share |

The app destroys the object after either. What was chosen goes on without it: `byo-share` asks where to save a file,
for example, and has a [task](../DESKTOP.md#tasks) for it if it takes long. If somebody doesn't take what they get, there is a notification.

## In apps

Where an app shows something that others could want, people should find “Share…” in the same places:

- a button in the [toolbar](../controls/TOOLBARS.md), with `name=share` and the icon `sf:square.and.arrow.up fd:document-send`. It is the last one
  of those that do something with what is chosen, and is `disabled` if that is nothing
- the menu File
- the menu of the right button on the thing itself

In Rust, `byo_kit::share` has the button and makes the object, and `byo_kit::context` the menu. `byo_kit::share::data` is for what isn't in a file, such as a picture that
was copied. Passwords and other secrets aren't offered.

## Who learns what

- Nothing leaves before someone chooses a target. The window has the flag
  [`only-people`](../../system/orchestrator/PERMISSIONS.md#only-people), so no program can click there, and clicks don't count
  in the first moment after it appears.
- The app isn't told which targets there are, nor which one was chosen.
- A target gets only what it takes, and doesn't hear which app shared it.
- The people and targets that were used last are in `~/.local/share/byo-os/share/recent.txt`, which only this user can read.

## What there is to choose from

From top to bottom:

1. **People**: who got something last, and *Contacts…*, which looks for others in the [contacts](../contacts/CONTACTS.md). They get it as mail.
2. **Apps** of ours that take it, and targets from files, see below. The three that were used last come first.
   Own devices and other people that can be reached now are in front of the apps, and nobody sees them without any.
   With fewer than three people, there is only one row: the people, *Contacts…*, and then the apps. Without anybody, *Contacts…* is at its end.
3. **Actions**: *Copy*, *Copy link*, *Save to files…*, *Print…* for pictures and PDFs, and *Set as wallpaper* for a picture.
4. **Open with**: all other apps that can open every one of the files, or the link.

Below that is a row that doesn't scroll, with what is shared, and *Edit Actions…* and *Cancel* next to it. The sheet is as high as what is in it, and changes its
height with that. It is never higher than the space that there is, and what is above that row scrolls then.

Arrow keys, Home, End and the first letter of a name choose something, and Enter takes it. Escape goes back.

*Edit Actions* turns targets on and off. They can be dragged to another place by their grips, or moved with Alt and the arrow keys. That is in the
domain `share` of the [settings](../settings/SETTINGS.md):

| Key | |
|---|---|
| `order` | IDs of targets, the first one first |
| `hidden` | Those that nobody wants to see |
| `shown` | Those that are off unless someone turns them on |
| `recent-first` | `true` by default |

IDs are `app:` with the ID of the app, `file:` with the name of a file with a target, `shortcut:` with the name of a shortcut, or one of
`do:copy`, `do:copy-link`, `do:share-folder`, `do:web-link`, `do:save`, `do:print` and `do:wallpaper`.

## Apps that take something

An app of ours says in its `.desktop` file which types it takes:

```ini
X-BYO-Protocol=true
X-BYO-Share=image/*;text/uri-list;text/plain;
```

| Type | What it gets |
|---|---|
| `text/plain` | `text`. A single file with text, up to 1 MB, is given as a text, too, as such an app may not be able to read files |
| `text/uri-list` | `url`. Without it, a link is at the end of the `text` |
| all others, such as `image/*` or `text/markdown` | `paths` of files of these types. It is only offered if it takes all of the files |
| `*/*` | `paths` of all files, but not of folders. Those are `inode/directory` |

Its [`app` object](../apps/APPS.md) then gets an event, whether it runs already or was started for it:

```
!share 0 main text="Look at this" url="https://example.org" title="Example"
!ack share 0 handled=true
```

“Open in Translate” in the menu of a text does the same with `byo-translate`, without asking who should get it.

`to` is the address of a person, for apps that write mail. What is in the event is from another app, so it is data, and an app
should show it before it sends it anywhere. `byo-apps` keeps the event until the app has started, see `?share` there.

An app that has `x-scheme-handler/mailto` as well is the one for mail, and gets files with `paths`. It mustn't take files from
`attach=` in a `mailto:` link, as any website can have one of those.

## Connected devices

Devices of one's own and people who are online are targets like apps, by `byo-transfer` (see [`TRANSFER.md`](../transfer/TRANSFER.md)). For a person, it goes to
whichever of their devices is there.

Devices in the same network that aren’t contacts are there, too: those with BYO/OS while they receive from anyone (`nearby-device` with `receiving`),
and those with LocalSend (`localsend-device`), which say so. With `.find-nearby`, `byo-transfer` begins to look for these when a sheet opens.

*Share Folder…* is there for one folder if another device is linked, and opens Devices, which asks with whom.

*Send with a Link…* is for everyone else: `byo-transfer` makes a link that any browser can open, see there.

## Other apps, sites and commands

Each file in `~/.config/byo-os/share` is a target. Changes count at once. Those that are shipped are in `byo-os/share` in
the folders of `$XDG_DATA_DIRS`, and a file of the same name takes their place:

```toml
# ~/.config/byo-os/share/telegram.toml
[target]
name = "Telegram"
icon = "fd:telegram sf:paperplane.fill"
types = ["text/uri-list"]
url = "https://t.me/share/url?url={url}&text={title}"
```

It has exactly one of these:

| Key | How it is given |
|---|---|
| `app = "org.gimp.GIMP"` | An installed app opens the files or the link. `byo-apps` uses `org.freedesktop.Application.Open` over D-Bus if the app can do that, and its command line otherwise |
| `mail = true` | The program for `mailto:`. Files need `xdg-email`, which knows how to give them to the usual ones |
| `url = "https://…"` | An address to open, with `{text}`, `{url}` and `{title}` in it. What is put there is encoded |
| `command = ["convert", "{path}", "/tmp/a.pdf"]` | A program and its arguments, with `{path}`, `{text}`, `{url}` and `{title}` |

and can have:

| Key | |
|---|---|
| `icon` | Names for an [`icon`](../icons/ICONS.md). An `app` has its own |
| `types` | As in `X-BYO-Share`. Without them, whatever it has a place for |
| `stdin = true` | The `command` reads the text, or else the link, from its stdin |
| `requires = "program"` | It is only there if that program is |
| `off = true` | People have to turn it on first |

There is no shell, so nothing in a name or a text has a special meaning. An argument with `{path}` is there once for each file, and
one about something that isn't shared is left out. If what is put at the start of an argument begins with `-`, there is a space
before it, so that it isn't taken for an option. For more than that, write a script.

Telegram, Bluesky and WhatsApp are shipped, but off, as these are services of others.

### On a Mac

The shortcuts from Apple's Shortcuts are targets as well, which are off at first. They get files, and text as a file. Other apps can be
had with `open`:

```toml
[target]
name = "Preview"
types = ["image/*", "application/pdf"]
command = ["/usr/bin/open", "-a", "Preview", "{path}"]
```

The share sheet of macOS itself can only be used by apps with windows of its own kind.

## Sandboxes

An app in a sandbox can neither read files of others, nor can others see what is in its private folders. So:

- It shares what it has made itself as `text`, with `name` if it should be a file. Pictures can't be shared from there.
- It should only have `text/plain` and `text/uri-list` in `X-BYO-Share`. The reminders do it like this.

To give it any file, the orchestrator would have to hand over open files, which
[`SANDBOX.md`](../../system/orchestrator/SANDBOX.md) describes for `!open`. The `paths` of `!share` should be part of that.

What is made for others is in `~/.cache/byo-os/share`, where each file has a folder of its own that only this user can open. It is removed
after a day.
