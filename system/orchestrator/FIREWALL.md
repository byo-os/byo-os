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

What is its own is never restricted: its objects, and those of others that it renders, as it has
claimed their type.

## Rules

`allow` or `deny`, what it is about, and what it is done to:

| Rule                             | About                                                        |
|----------------------------------|--------------------------------------------------------------|
| `make ime`                       | Having an object of this type                                |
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
  `hardware` and `focus`, and one can add others.
- `to` is whose object it is, by the name of the process. Without it, it is anyone's.

## Profiles

[`firewall.toml`](src/firewall.toml) has those that are there. One by the same name in
`system.toml` replaces them, even `app`:

| Profile      | For                                                                              |
|--------------|----------------------------------------------------------------------------------|
| `app`        | Everyone. Has windows, menus, notifications, the clipboard and types with a dot. Doesn't type, click or take the focus for others, see what they show, or start programs |
| `input`      | Input methods, keyboards on the screen, remote control                           |
| `screen`     | Screen readers and recorders                                                     |
| `launcher`   | Starts and ends programs, and tells apps what to open                            |
| `calendar`   | Knows what is in calendars, and changes them                                     |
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
- Events get `!ack … handled=false`, and requests `error=unhandled`, as if nobody was there.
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
- Some things are open to everyone in `app`, as apps need them: pasting (`clipboard?paste`),
  opening files and apps (`opener?open`, `application?launch`), global `shortcut` objects, and
  putting views into objects of others. A rule such as `deny ask clipboard?paste` is for a
  program that shouldn't.
- Wayland and X11 apps are one client here: `wayland`.
