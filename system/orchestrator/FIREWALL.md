# What programs may do to others

Everything that programs do to each other goes through the orchestrator, so it can say no. Each
program has a list of rules for that, like in a firewall. They are read in order, and a later one
overrides those before it, so the last one that fits counts. If none does, it isn't allowed. So one
can block a category, and then allow something in it:

```toml
[[process]]
name = "remote"
command = "ssh server ./editor"
profile = "guest"
rules = ["allow observe clipboard"]

[profile.guest]
include = ["screen"]
rules = [
  "deny  observe *",
  "allow observe appearance,theme",
  "deny  event   *!*",
  "allow event   tray-*!*",
  "deny  event   *!scroll",
]
```

They come in this order:

1. the profile `app`, which is for everyone
2. those of each `[[match]]` for its name
3. its `profile`, or several, each after those that it has in `include`
4. `rules` of the process in `system.toml`

A profile that is there several times only counts the first time.

People can allow apps more than that, or less, see [`PERMISSIONS.md`](PERMISSIONS.md). A rule after those of
`app` that says no still counts more. What a program can reach without us is up to its
[sandbox](SANDBOX.md).

What is its own is never restricted: its objects, and those of others that it renders, as it has
claimed their type. The only exception is `?screenshot`: what is on the screen where a view is
belongs to others, even if the view is its own.

What is in an object with the flag `only-people` is nobody else's business, whatever the rules say: only the
compositor sends events there. See [`PERMISSIONS.md`](PERMISSIONS.md#only-people).

## Rules

`allow` or `deny`, what it is about, and what it is done to:

| Rule                             | About                                                        |
|----------------------------------|--------------------------------------------------------------|
| `make ime`                       | Having an object of this type. `on-top` isn't one, but an `order` of 2 000 000 000 or more |
| `claim button`                   | `#claim`. It can answer requests for them then, too          |
| `handle view?capture`            | `#handle`                                                    |
| `observe clipboard`              | `#observe`. `G` is the images of everyone                    |
| `tap view!scroll`                | `#tap`                                                       |
| `event view!keydown to notes`    | Sending an event to an object of someone else                |
| `ask tty?selection to terminal`  | Requests and messages to one                                 |
| `start foot`                     | `?start`, by what the program is called, without its folder  |
| `end orchestrator:app-foot`      | `?end`. Without a process, it is an empty name that `*` fits  |
| `set LANG`                       | A variable in an `environment`                               |
| `all`                            | Everything                                                   |

- Names can be lists, as in `view,text!keydown,keyup`, without spaces.
- `*` is any part of a name: `app-*`, `*.*` for all types with a dot, `*!click`.
- `@typing` is a list from `[sets]`. There are `devices`, `typing`, `pointing`, `shown`,
  `hardware`, `focus`, `controls`, `contents` and `decisions`, and one can add others.
- `to` is whose object it is, by the name of the process. Without it, it is anyone's.

## Pasting

Whoever pastes into a field of an app gives the app what someone has copied. So an app may have that done only where it may ask for
`clipboard?paste` itself, which [people decide about](PERMISSIONS.md), unless they have just done something in the app. The
orchestrator makes these count as `clipboard?paste`, although they are for an object of the app itself, which is free otherwise:

| What it sends to its own object        | What it would get                                                    |
|----------------------------------------|----------------------------------------------------------------------|
| `.paste`, also to a `web-view`         | What was copied                                                      |
| `.yank`                                | What someone has cut last with the keys of Emacs, in any field       |
| `.do name=paste`, `.do name=move-here` | Copied files, in a folder that it shows in a `file-view`             |
| `.drop drag=…`                         | What is dragged, or anything else that has such an ID                |
| `?paste`                               | What the daemon that draws the object has copied under the same name |

Daemons aren't asked about what they draw themselves. A key, the middle button and something that is dropped go to the daemon that
draws the field, which pastes by itself. So none of this is in the way of people. For fields of others, there is no exception: `deny ask @shown?*` and
`deny ask @contents?*` are for all of their verbs.

`.copy` and `.cut` stay free for one's own fields. They only have what the app knows anyway, and it could just as well make a
`clipboard`. It can replace what someone has copied that way, but not read it, and `byo-clipboard` still has what was there before.

### From a menu

The [standard menu Edit](../../services/DESKTOP.md#edit-and-window) can paste into whatever has the focus, and the menus of fields,
websites and folders can, too. If an app could choose something there, it could paste into a field of its own. So there are rules in
`app` that only our own menus are excepted from:

| Rule                                        | Who may do it anyway                                     |
|---------------------------------------------|----------------------------------------------------------|
| `deny ask application?share`                | `byo-share`, once someone has chosen the app            |
| `deny event app-actions!*`                  | `byo-menus`, which tells the owner of the focus what was chosen, and only `activate-action` |
| `deny event shortcut!*`                     | The compositor, when someone presses the keys |
| `deny event menu-item!activate`             | `byo-popups` and `byo-commands`, where people choose it, and `byo-menus`, for items of the app that are in its menus |

Another program that shows menus needs `allow event menu-item!activate`, too.

### What everything looks like

`deny make skin,palette,desktop-theme,display-settings` is for everyone but `byo-settings`, as they also change what asks for permissions and
passwords. It takes only [what can't hide anything](../../assets/themes/THEMES.md#what-a-skin-can-have) from the files of themes.

The flag [`only-people`](PERMISSIONS.md#only-people) is of no use here, as it is not the compositor that sends these. What someone
presses in `byo-popups` comes from there. An app that gets such an event may paste right after it without being asked, as after a
click.

## Profiles

[`firewall.toml`](src/firewall.toml) has those that are there. One by the same name in
`system.toml` replaces them, even `app`:

| Profile      | For                                                                              |
|--------------|----------------------------------------------------------------------------------|
| `app`        | Everyone. Has windows, menus, notifications, the clipboard and types with a dot. Doesn't type, click or take the focus for others, see what they show, or start programs |
| `input`      | Input methods, keyboards on the screen, remote control                           |
| `screen`     | Screen readers and recorders                                                     |
| `color-meter`| Gets the few pixels around the pointer, with `capture-tool?pixels`               |
| `launcher`   | Starts and ends programs, and tells apps what to open                            |
| `calendar`   | Knows what is in calendars and lists of reminders, and changes them              |
| `weather`    | Shows the weather, and changes for which places                                  |
| `contacts`   | Knows who is in address books, and changes them                                  |
| `people`     | Only finds whom someone means, their pictures and birthdays                      |
| `clipboard-history` | Shows what was copied before                                               |
| `permissions`| Asks people what apps may do, and changes that                                   |
| `passwords`  | Gets to know passwords once their file is unlocked, and changes them             |
| `fonts`      | Installs, removes and disables fonts                                             |
| `file-source`| Shows files of other places in Files, such as what is in archives                |
| `hardware`   | Changes the volume, brightness and so on, and knows and joins networks           |
| `lock`       | Locks the screen, and opens it again                                             |
| `console`    | Shows [consoles](SESSION.md#consoles) of apps, and types there                  |
| `compositor` | May do everything                                                                |

Programs that others start with `?start` aren't in `system.toml`, but can be in a `[[match]]`,
by the name of the process:

```toml
[[match]]
process = "app-org_example_Kana*"
profile = "input"
```

Those that attach themselves (see [`SESSION.md`](SESSION.md)) are called `attached-1` and so on.
`attach = "screen"` gives all of them a profile.

## What happens to the rest

It is in the log: `'notes' may not: ask view?capture to mail`. To see what a program needs,
`log-only = true` at the top of `system.toml` allows everything, and only writes that. Mistakes
in rules are found at the start, and nothing starts then.

- Pragmas do nothing.
- Events get `!ack … handled=false`, and requests `error=unhandled`, as if nobody was there. If it was a person
  who said no, it is `error=not-allowed`.
- Objects are of the type `not-allowed.ime` instead, which means nothing to anyone.
- `?start` and `?end` get `error=not-allowed`.

## Passwords

What is typed into something with `input-purpose=password` (or `purpose=password` for a
`text-field`), or something in it, isn't tapped by anyone, whatever the rules say. The compositor
doesn't give it to input methods either. Terminals do this while a program asks for a password.

## What this doesn't do

- Programs of the same person on this machine can get around it in other ways, such as with a
  debugger or by changing `system.toml`. It holds for programs on another machine, in a sandbox,
  or of someone else.
- Some things are open to everyone in `app`, as apps need them: opening files and apps (`opener?open`,
  `application?launch`), and putting views into objects of others. Daemons and programs from a terminal can also paste
  (`clipboard?paste`, and into their own fields) and have a `shortcut` without anyone being asked. A rule such as `deny ask clipboard?paste` is for a
  program that shouldn't.
- Wayland and X11 apps are one client here: `wayland`.
