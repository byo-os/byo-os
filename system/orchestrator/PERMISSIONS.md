# What people let apps do

The rules in [`FIREWALL.md`](FIREWALL.md) are for whoever sets up a computer. Permissions are for those who
use it: an app that wants to read their calendars has to ask them, and they can change their mind in
Settings, on the page “Privacy and Security”.

An app is what someone has started with [`?start`](SESSION.md), which `byo-apps` does for all that is
installed. For daemons, programs from a terminal and those that attach themselves, only the rules count.

## Which there are

| Permission      | What it is about                                                      | First use |
|-----------------|-----------------------------------------------------------------------|-----------|
| `screen`        | `#observe` for `view`, `text`, `buffer` and so on, `?screenshot`, `?capture`, `?color` and `?pixels` of the `capture-tool`, `#tap` for scrolling | asks |
| `control`       | Typing, clicking and taking the focus in others, and having an `ime`, `keyboard`, `pointer` or `seat` | asks |
| `calendars`     | `calendar` objects, and requests about events                          | asks |
| `reminders`     | `reminder-list` objects, and requests about reminders                  | asks |
| `codes`         | Having a `code-scanner`, which turns on the camera and gives the app the text of codes, but no pictures | asks |
| `contacts`      | `address-book` objects, and requests about people                      | asks |
| `mail`          | `mail-account` and `mail-folder` objects, and requests about mail       | asks |
| `writing-tools` | All requests to `writing-tools`, see [`ASSISTANT.md`](../../services/assistant/ASSISTANT.md) | asks |
| `passwords`     | All requests to `vaults` and `vault`                                   | asks, each time that the app starts |
| `notifications` | Having a `notification`                                                | asks |
| `shortcuts`     | Having a `shortcut`, which works wherever the focus is                 | asks |
| `clipboard`     | `clipboard?paste` and `drag?paste`, and [having it pasted](FIREWALL.md#pasting) into a field of its own, such as with `.paste` | asks, unless someone has clicked in the app or pressed a key with ⌘ or Ctrl in the last 5 seconds. [Apps of other computers](FIREWALL.md#apps-of-other-computers) always have to ask |
| `nearby`        | `network` and `bluetooth-device` objects. Their names say where someone is | asks |
| `widget-visibility` | Having a `widget-watcher`, so it gets to know [when someone sees its widgets](../../services/widgets/WIDGETS.md#who-sees-it) | asks |
| `files`         | Everything in the home folder, for apps in a [sandbox](SANDBOX.md)     | is off, only in Settings |
| `network`       | Internet and local network, for apps in a sandbox                      | is off, only in Settings |

Our own apps aren't asked. They may do what the rules allow, such as `calendar` for Calendar, and what that
is can be seen and taken away in Settings, too. Ours are those that are called `byo-…` and are in the
folder of the orchestrator, or where only `root` can write.

They are in [`firewall.toml`](src/firewall.toml), and `system.toml` can have more:

```toml
[permission.lamps]
label = "Lamps"
note = "It can turn them on and off."
question = "control your lamps"        # after “… would like to”
icon = "sf:lightbulb fd:preferences-desktop"
covers = ["observe org.home.lamp", "ask org.home.lamp?*"]
once = true                            # ask each time that it starts
by-hand = true                         # don't ask right after a click
```

Something that isn't there can't be enforced, so it isn't in the settings, either:

- **Microphone and camera**: apps get to PipeWire and `/dev/video*` without us. A sandbox without the network
  has no sockets, so nobody can record there. Our own apps say that a camera is on with a
  [`camera-use`](../../services/DESKTOP.md) object, for the green dot in the panel. Others may not.
- **Where someone is**: nobody here knows it yet. `nearby` is what gives it away.
- **Starting programs**: apps can't, whatever people say. Whoever starts one says what it is called, and
  could say that it is another. They can ask `application?launch` for those that are installed.

## What counts

1. A rule that is only for this app, in `system.toml` or a profile, and says no
2. What someone has said
3. A rule that is only for this app, and says yes
4. For our own apps, and if nobody can ask: the rules for everyone
5. Otherwise, someone is asked.

With `log-only`, nobody is asked, and everything is only written to the log.

## Questions

`byo-permissions` observes `permission-question`, and answers with `?decide`. Only it and Settings may,
with the profile `permissions`:

```
+permission-question orchestrator:question7 app=app-org_a_Notes program="/usr/bin/notes" permission=calendars
    question="use your calendars" note="…" icon="…"
?decide 0 orchestrator:session question=orchestrator:question7 answer=allow
```

`byo-devices` asks the same way if another device wants to use this one, so people see one kind of question. Its objects have the `name` and
`kind` of the device instead of an app, a `code` if both devices have to show the same number, and `?decide` goes to the question itself:

```
+permission-question devices:question4 device=devices:… name=Laptop kind=laptop question="use your files, apps and terminal" note="…"
?decide 1 devices:question4 answer=allow
```

Nobody else can have such objects, as `byo-permissions` ignores them, too. What was allowed is in Settings, on the page of the device.

`answer` is `allow`, `once` (until the process ends), `deny`, or `later` (no until it ends, and asked again
after that). While someone thinks about it:

- requests, messages and pragmas wait. If the answer is no, requests get `error=not-allowed`.
- objects are there as `not-allowed.notification`, and become what they should be.
- events get `handled=false` at once, as they are about something that has just happened. The app has to
  send them again.

There is one question for an app and a permission, however often and with however many processes it asks. If
all of those end, the question goes away.

It also shows `rules-question` objects, which are about [other rules](FIREWALL.md#why-no-program-can-add-one), and answers them in
the same way. Only its own answer counts for these, and there is no `once`.

An app can't answer it, or trick someone into that:

- The name and picture come from the installed app, by the name that the orchestrator has given to the process, and
  the path of the program is below them. Nothing that the app says is there.
- A program that isn't ours can't be called `app-byo-…`. It becomes `app-other-byo-…`.
- What was allowed is for one program. If another one gets the same name, all of it has to be asked again, and
  only a no stays.
- The question has the flag `only-people`, see below.
- An `order` above 1 999 999 999 is only for those who may `make on-top`. For others, it is less.
- Buttons don't work for the first 0.8 seconds, and Enter doesn't press any.

`byo-permissions` also asks for passwords, if polkit wants one. See [`POLKIT.md`](../../services/permissions/POLKIT.md).

## `only-people`

An object with this flag, and all that is in it or drawn for it, is only for the compositor, its owner, and those who
render it: nobody else can send events, requests or messages there (except for `?measure`), or put something into
it, also with the permission `control` or the profile `input`. The page in Settings has it, too.

Events with the flag `remote`, from the hands of someone at another device, don't get there either, unless somebody here has allowed that person to make changes: there is
`+elevation <id> seat=<their seat, such as remote:ana> until=<seconds since 1970>`, and it isn't over. Only `byo-devices` makes these. What has `only-people=here`, such as who may do that at all, is never for them.
See [Help and management](../../services/devices/CONNECTED.md#help-and-management).

## In Settings

`permission` objects say which there are, `permission-choice` objects what was decided:

```
+permission-choice orchestrator:choice-app-org_a_Notes-calendars app=app-org_a_Notes permission=calendars
    program="/usr/bin/notes" allowed=true used=1789000000
?decide 1 orchestrator:session app=app-org_a_Notes permission=calendars answer=deny
```

`allowed` is `true`, `false` or `ask`, and `used` is when it was used last, to the minute. `ours` is a flag for our
own apps. `answer` is `allow`, `deny` or `ask`.

Taking a permission away counts at once: what the app observes is destroyed for it, its objects are
`not-allowed.…` again, and answers that are still to come become errors. What it knows already, it knows.

What is about the sandbox can't change while the app runs. `?decide` gets `error=running` then. With `end`, it ends
the app first, and by force after 3 seconds. `permission=sandbox` is for the sandbox itself.

All of it is in `$XDG_DATA_HOME/byo-os/permissions.toml`, which only its owner can read and write. If it is broken, it is
renamed, and everything is asked again.

## What this protects from

It is for apps that take more than they should, not for programs that attack the system. **An app that isn't in a
sandbox runs as you**, and there are ways around all of the above for it:

| Way                      | Without a sandbox                                                    | In one, on Linux |
|--------------------------|----------------------------------------------------------------------|------------------|
| Files                    | It can read calendars, contacts and the clipboard's files where they are kept, and change `permissions.toml`, `system.toml` and `~/.profile`. Passwords are encrypted | Only its own folder |
| `ptrace`, `/proc/…/mem`  | It can read and change other programs, also the orchestrator, unless the system forbids it (`yama.ptrace_scope`, which only allows it for its own children) | No |
| `/proc`                  | It sees which programs run, and with which arguments and variables    | Only itself |
| D-Bus                    | It can use everything there: secrets, portals, `systemd --user`, which starts programs outside | No |
| `BYO_SOCKET`             | It can attach itself. As long as it is in the process group of the app, it is still that app. If it leaves that, it is a program without a name, for which only the rules count | No |
| Wayland                  | Clients of `byo-wayland` can't see others or type for them. They can all paste, and we can't tell them apart | No |
| X11                      | All X11 apps can see each other, type for each other, and read the clipboard, but only among themselves | No |
| PipeWire, `/dev/video*`  | It can record sound and pictures                                      | No |
| Network                  | It can send anything anywhere                                        | No, unless someone allows it |
| The keyboard of a terminal | It could type into the terminal that it was started from (`TIOCSTI`)  | No |

Then, there is what it protects from in any case:

- programs on another machine or in a container that only have their stdin and stdout
- output of others in a terminal, which is only data (see [`TERMINAL.md`](../compositor/TERMINAL.md))
- mistakes, and apps that do what they can as nobody asks

And what it doesn't, sandbox or not:

- mistakes in the kernel, the compositor or a daemon. They read what apps send.
- a window that looks like another app, or like Settings. Only questions are in front of everything, with
  everything else dark behind them.
- an app that covers a part of Settings with a view that lets clicks through
- what an app does with what it was allowed, such as calendars and the network together
- programs that are started in a terminal, or by a script. They can do what you can.
