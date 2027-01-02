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
5. [those of people](#rules-of-people) for the process. Theirs for a profile come right after the ones of that profile

A profile that is there several times only counts the first time.

People can allow apps more than that, or less, see [`PERMISSIONS.md`](PERMISSIONS.md). A rule after those of
`app` that says no still counts more. What a program can reach without us is up to its
[sandbox](SANDBOX.md).

What is its own is never restricted: its objects, and those of others that it renders, as it has
claimed their type. The only exceptions are `?page-contents`, which says what is on a website, and `?screenshot`: what is on the screen where a view is
belongs to others, even if the view is its own.

What is in an object with the flag `only-people` is nobody else's business, whatever the rules say: only the
compositor sends events there. See [`PERMISSIONS.md`](PERMISSIONS.md#only-people).

## Rules

`allow` or `deny`, what it is about, and what it is done to. Profiles can also have [`usual`](#apps-of-other-computers).

| Rule                             | About                                                        |
|----------------------------------|--------------------------------------------------------------|
| `make ime`                       | Having an object of this type. `on-top` isn't one, but an `order` of 2 000 000 000 or more, nor `all-keys`, but that flag of a view, and `always` of a `shortcut` |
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
- `to` is whose object it is, by the name of the process. Without it, it is anyone's. For `observe`, objects that are denied so, and all that is in
  them, aren't there for the observer, also if a daemon has drawn it: `deny observe * to app-byo-keyring*`.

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
| `deny ask application?share`                | `byo-share`, once someone has chosen the app, and what has “Open in Translate” in its menus |
| `deny event app-actions!*`                  | `byo-menus`, which tells the owner of the focus what was chosen, and only `activate-action` |
| `deny event shortcut!*`                     | The compositor, when someone presses the keys |
| `deny event menu-item!activate`             | `byo-popups` and `byo-commands`, where people choose it, and `byo-menus`, for items of the app that are in its menus |

Another program that shows menus needs `allow event menu-item!activate`, too.

### What everything looks like

`deny make skin,palette,desktop-theme,display-settings,screen-settings` is for everyone but `byo-settings`, as they also change what asks for permissions and
passwords. It takes only [what can't hide anything](../../assets/themes/THEMES.md#what-a-skin-can-have) from the files of themes.

Only `byo-hardware` may say which side of a phone is up (`orientation-sensor`), and only `byo-windows` which way an app wants it to be
(`screen-orientation`), as all of the screen is turned then. `.turn` of a `screen-settings` object is for those with the profile `hardware`.

The flag [`only-people`](PERMISSIONS.md#only-people) is of no use here, as it is not the compositor that sends these. What someone
presses in `byo-popups` comes from there. An app that gets such an event may paste right after it without being asked, as after a
click.

`deny make native-widgets` is for everyone but the compositor. With that object, daemons [stop drawing controls](../../platforms/WIDGETS.md), and leave it
to the platform, so nobody would see any if there are none. Only the compositor says what someone does with one: `native`, `native-window` and `text-edit` are in `@controls`, and in
`@shown`, as one can read there what others show. Only it can say `!navigate`, too, which takes people to [another place](../../platforms/ROUTES.md) in an app.

### Floating panels

Everyone may make a [`floating-panel`](../../services/windows/WINDOWS.md#floating-panels), but `byo-windows` only shows those of apps in front of
their own windows. Those of daemons, such as the dictionary, are in front of everything. Only `byo-windows` says that someone has closed or moved
one. Apps on other computers can't have them.

### The end of the taskbar

`deny make status-area` and `deny ask status-area?*` are for everyone but `byo-launcher` and `byo-panel`. The clock and the icons go into the view
of whoever has [such an object](../../services/DESKTOP.md#the-end-of-a-taskbar), and it could put something else in their place.

### Where windows come from

`deny ask window-manager?opens` is for everyone but `byo-apps`, `byo-controls` (for tabs that become windows) and `byo-panel` (for notifications). An app
could have the next window of another one come from the wrong place, or open on another screen, otherwise. Apps say `from` and `screen` to `byo-apps`
instead, which only counts for what they open with that. A [token](../../services/windows/WINDOWS.md#tokens) can't be guessed, and is only of use for the
window that it is for.

### What works with language models

`deny make agent-sessions,writing-tools` is for everyone but `byo-assistant`. The text daemon, `byo-webview` and the browser send what
someone has selected to the `writing-tools` object, once they have chosen that in a menu, and `byo-agents` what they write to agents, so nobody else may have one.

### The firewall for the network

`deny make network-firewall`, `deny observe network-firewall` and `deny ask network-firewall?*` are for everyone but
[`byo-network-firewall`](../../services/network-firewall/NETWORK-FIREWALL.md) and `byo-rules`, as it says which program connects to what, and
opens ports.

### Speech

`deny make speech,dictation` keeps others from getting text that is meant to be read aloud. `deny ask dictation?*` keeps them from turning on the
microphone with [`byo-dictation`](../../services/dictation/DICTATION.md). Only the text daemon, `byo-webview` and the browser may do that, once someone has chosen it in a menu. Everyone may
have something [read aloud](../../services/speech/SPEECH.md).

### What is installed for apps

`deny make components` and `deny ask components?components,install,remove,stop` are for everyone but `byo-components` and Settings, see
[COMPONENTS.md](../../services/COMPONENTS.md#the-service). Our apps can say that they have installed something, with `.look`.

### What someone drags

`deny make hold,drag-watcher` is for everyone but `byo-shelf`. A [`drag-watcher`](../compositor/CLIPBOARD.md#holding) hears of all
that is dragged, wherever it is, and a `hold` keeps it from ending.

## Profiles

[`firewall.toml`](src/firewall.toml) has those that are there. One by the same name in
`system.toml` replaces them, even `app`:

| Profile      | For                                                                              |
|--------------|----------------------------------------------------------------------------------|
| `app`        | Everyone. Has windows, menus, notifications, the clipboard and types with a dot. Doesn't type, click or take the focus for others, see what they show, or start programs |
| `input`      | Input methods, keyboards on the screen, remote control                           |
| `screen`     | Screen readers and recorders                                                     |
| `screens`    | Has screens of its own, and sees what is on others, see [`SCREENS.md`](../compositor/SCREENS.md). Remote desktops need `input`, too |
| `screen-count`| Opens and closes screens that are windows                                       |
| `previews`   | Shows [what windows of others look like](../compositor/LAYERS.md#pictures-of-views), with `$view(id)`. That counts as `ask view?picture`. It doesn't get to know what is in them |
| `color-meter`| Gets the few pixels around the pointer, with `capture-tool?pixels`               |
| `together`   | Makes the clipboard, notifications and so on of [own devices](../../services/together/TOGETHER.md) appear here. Only for `byo-together` |
| `peer-clipboard`, `peer-notifications`, `peer-media`, `peer-continue`, `peer-settings`, `peer-print` | What `byo-together` of another device may do here, one for each thing that people allow it |
| `accessibility` | Sees and does all that the person in front of the screen can, see [`ACCESSIBILITY.md`](../../services/accessibility/ACCESSIBILITY.md). Only for `byo-accessibility` |
| `accessibility-inspector` | Hears what a screen reader has of each window. Only for `byo-accessibility-inspector`. Agents don’t see it, as it also shows windows that they may not see |
| `controllers`| Says what is pressed on [controllers of games](../../services/controllers/CONTROLLERS.md). Only for `byo-controllers` |
| `controller-links` | Brings what is pressed on the controllers of other devices |
| `reach`      | Controls other devices, is controlled by them, and has sound go there, see [`REACH.md`](../../services/reach/REACH.md). Needs `input`, too |
| `trackpad`   | Is the trackpad and keyboard of another device, with a `remote-control`           |
| `reach-settings`| Says which devices are next to the screens, and where sound goes               |
| `linked-shells` | Opens terminals on [linked devices](../../services/remote/REMOTE.md). Only for `byo-terminal` |
| `shared-settings` | Says [whose settings](../../services/together/TOGETHER.md#settings-and-themes) are used on this device as well. Only for Settings |
| `launcher`   | Starts and ends programs, and tells apps what to open                            |
| `calendar`   | Knows what is in calendars and lists of reminders, and changes them              |
| `weather`    | Shows the weather, and changes for which places                                  |
| `wallpapers` | Has another [picture from the web](../../services/wallpapers/WALLPAPERS.md) shown |
| `versions`   | Knows which files are under [version control](../../services/versions/VERSIONS.md), what has changed, and what was in them before |
| `agent-sessions` | Shows [what agents do](../../services/assistant/ASSISTANT.md#sessions) and says what they should do. Only for `byo-agents` |
| `computer-use` | Has [agents see and use apps](../../services/assistant/ASSISTANT.md#tools-for-agents), but never those with passwords or questions. Only for `byo-assistant` |
| `components` | Installs and removes [what our apps use](../../services/COMPONENTS.md). Only for Settings |
| `dictionaries` | Removes [dictionaries](../../services/dictionary/DICTIONARY.md), and says which count. Only for `byo-lexicon`. Everyone may look up words |
| `writing-tools` | Has text [rewritten, translated and so on](../../services/assistant/ASSISTANT.md#writing-tools) |
| `translations` | Gets [translations](../../services/assistant/ASSISTANT.md#translations-in-an-app) and shows them itself. Only for `byo-translate` and `byo-translations` |
| `dictation`  | Has someone [speak](../../services/dictation/DICTATION.md) instead of typing. Only for the browser |
| `dictation-settings` | Opens the window for [online services](../../services/dictation/DICTATION.md#online-services) that hear what someone says. Only for Settings |
| `contacts`   | Knows who is in address books, and changes them                                  |
| `people`     | Only finds whom someone means, their pictures and birthdays                      |
| `clipboard-history` | Shows what was copied before                                               |
| `permissions`| Asks people what apps may do, and changes that                                   |
| `rules`      | Shows all of these rules and what was refused, and asks for [changes](#rules-of-people). Also shows and changes the [firewall for the network](../../services/network-firewall/NETWORK-FIREWALL.md). Only for `byo-rules` |
| `passwords`  | Gets to know passwords once their file is unlocked, and changes them             |
| `fonts`      | Installs, removes and disables fonts                                             |
| `file-source`| Shows files of other places in Files, such as what is in archives                |
| `hardware`   | Changes the volume, brightness and so on, and knows and joins networks           |
| `lock`       | Locks the screen, and opens it again                                             |
| `lock-settings` | Has `byo-lock` set up or forget a PIN, a fingerprint and so on. Only for `byo-preferences` |
| `console`    | Shows [consoles](SESSION.md#consoles) of apps, and types there                  |
| `feedback`   | Reads what programs have written, for [reports](../../apps/feedback/FEEDBACK.md) about crashes. Only for `byo-feedback` |
| `computers`  | Shows the other computers of `byo-remote`, connects to them and opens their apps |
| `remote`     | [Apps of other computers](#apps-of-other-computers). Only what the profile says  |
| `device-links` | Is `byo-devices`: which [devices and people](../../services/devices/CONNECTED.md) there are, and what they may do |
| `devices`    | Shows those, and changes what they may do. Only for `byo-device-center` and `byo-preferences` |
| `peers`      | Opens streams to connected devices and takes theirs, with `?pass` and `?serve`   |
| `peer-nothing` | Nothing at all. Every other device begins with this, before the profile of a feature allows something |
| `device-mail` | Leaves sealed messages for devices that are off. Only for `byo-messages`       |
| `chat`       | Shows [messages](../../services/messages/MESSAGES.md) and sends them             |
| `send`       | Has files, texts and links [sent](../../services/transfer/TRANSFER.md) to devices |
| `shared-folders` | Shows and changes [shared folders](../../services/folders/FOLDERS.md)        |
| `backup`, `backups` | Backs up files, and shows and changes [that](../../services/backup/BACKUP.md) |
| `search`, `search-source`, `search-settings` | Finds [files and what apps have](../../services/search/SEARCH.md), has something that can be found, and says what is |
| `widgets`    | Shows [widgets](../../services/widgets/WIDGETS.md), and what tasks, notifications and icons draw themselves |
| `widget-backups`, `widget-mail`, `widget-messages` | What only the widgets about these need |
| `remote-desktop` | Shows screens of others, and this one on theirs                              |
| `compositor` | May do everything                                                                |

### Apps of other computers

Processes that are called `app-remote_…` have the profile `remote`: [`byo-remote-run`](../../services/remote/REMOTE.md), which passes on what an app of
another computer says. It isn't one of our apps then, whatever program it is. All other profiles add something to `app`. This one denies everything
first, and then allows what a window needs: views, controls, menus and dialogs, its own clipboard, and views of files, which only show those of its
own computer. So it can't start programs, open files or websites here, see other windows or apps, or claim or handle anything. It can have a `buffer`, but
`byo-remote-run` makes its memory, and leaves out whatever the app says about that, see [`FEEDS.md`](../../services/feeds/FEEDS.md).

For some things, it should be as for all other apps, so that people are asked. That is what `usual` is for, a third word next to `allow` and
`deny`: whatever the rules for everyone say, as if there were none after those.

```toml
"deny  make  *",
"usual make  notification,shortcut",
"usual ask   clipboard,clipboard-item,drag?paste",
```

A click in a window of such an app isn't an answer to whether it may read the clipboard, as it would be [for others](PERMISSIONS.md).
`remote`, `remote-computer` and `remote-app` are only for `byo-remote`, `byo-windows` and the app Remote Apps, as they say which computers someone uses.

Programs that others start with `?start` aren't in `system.toml`, but can be in a `[[match]]`,
by the name of the process:

```toml
[[match]]
process = "app-org_example_Kana*"
profile = "input"
```

Those that attach themselves (see [`SESSION.md`](SESSION.md)) are called `attached-1` and so on.
`attach = "screen"` gives all of them a profile.

## Rules of people

People can add rules with [Firewall](../../apps/rules/RULES.md) (`byo-rules`), or by hand. They are in
`~/.config/byo-os/rules.toml`, and `system.toml` stays as it is:

```toml
[[rule]]
process = "app-org_notes"
rule = "allow tap view!keydown"
program = "/usr/bin/notes"

[[rule]]
profile = "app"
rule = "deny make shortcut"
off = true
```

Each has a `process` or a `profile`. `process` can have `*` in it, and is the name of a process or that of an app without its number. With
`program`, what the rule allows is only for that program, and not for another one by the same name. What it denies is for both.

The file is read at the start. Mistakes in it never keep anything from starting: a rule that makes no sense isn't used, and is in
the log and in the app. Changes from the app count at once, also for programs that run: what they have claimed, observed, tapped or made
and may not have any more is taken away. What was refused before has to be asked for again, so most programs have to be reopened
to get more.

### Why no program can add one

Whoever could do that could give itself everything. So a request changes nothing by itself:

1. Only a program with the profile `rules` may send `?change-rules`, and only `byo-rules` has that.
2. The orchestrator reads the new rules with the same parser as those in `system.toml`. If one has a mistake, nothing happens.
3. It works out by itself what is different and what that can lead to, and makes a `rules-question` with it. So what people see
   doesn't come from the app.
4. `byo-permissions` shows it like the question for a [permission](PERMISSIONS.md), with [`only-people`](PERMISSIONS.md#only-people), so
   nothing can press the button or cover it.
5. Only an answer from the process `permissions` counts. This is not a rule, so neither `log-only` nor a profile changes
   it. Everything but `allow` is a no. The question is gone if whoever has asked ends.

What this depends on can't be given away either. A rule of people that says one of these by its name is a mistake, and one such as
`allow all` doesn't include them. Only `system.toml` can allow them:

| Not possible | As one could |
|---|---|
| `ask session?decide,rules,change-rules,try-rule,refused` | change rules, or know them |
| `make on-top,lock,all-keys`, `make` and `observe` of `@decisions` | cover the question, or make one |
| `claim` of types without a dot | draw the buttons in it |
| `handle` for `session` and `@decisions` | get what is meant for the orchestrator |

### Not locking oneself out

- What people deny doesn't count for what the desktop can't do without: `apps`, `compositor`, `controls`, `icons`, `launcher`,
  `menus`, `panel`, `permissions`, `popups`, `settings`, `text`, `windows`, all with the profile `compositor`, and `byo-rules`.
- `byo-orchestrator --safe`, `byo-session --safe` or `BYO_SAFE=1` starts without the rules of people. They are still in the app, to be corrected.
- `rules.toml.old` is what was there before the last change.

### For the app

These are for `orchestrator:session`, with the profile `rules`:

| Request | Answer |
|---|---|
| `?rules` | `content`: TOML with all programs, profiles, sets and rules of people, see [`report.rs`](src/report.rs), and `revision` in it |
| `?change-rules rules=… revision=…` | `revision` once someone has agreed, or `error`: `not-allowed`, `busy`, `changed` if it was made from an older `revision`, `nobody-to-ask`, `not-saved`, or what is wrong with a rule |
| `?try-rule process=… action=event what=view part=click to=…` | `allowed` (`true`, `false` or `ask`), `by` (`own`, `permission`, `process`, `profile`, `people` or `nothing`), and the `rule`, `profile` or `permission`. With `rules`, as if people had these |
| `?refused after=…` | `content`: TOML with what was refused after that number, see [`journal.rs`](src/journal.rs), and `last`. It comes as soon as there is something, once a second at most. With `allowed`, also what was allowed, which is only recorded while someone asks for it |

## What happens to the rest

It is in the log: `'notes' may not: ask view?capture to mail`, and in Firewall under “Activity”. To see what a program needs,
`log-only = true` at the top of `system.toml` allows everything, and only writes that. Mistakes
in rules of `system.toml` are found at the start, and nothing starts then.

- Pragmas do nothing.
- Events get `!ack … handled=false`, and requests `error=unhandled`, as if nobody was there. If it was a person
  who said no, it is `error=not-allowed`.
- Objects are of the type `not-allowed.ime` instead, which means nothing to anyone.
- `?start` and `?end` get `error=not-allowed`.

## Passwords

What is typed into something with `input-purpose=password` (or `purpose=password` for a
`text-field` or `combo-box`), or something in it, isn't tapped by anyone, whatever the rules say. The compositor
doesn't give it to input methods either. Terminals do this while a program asks for a password.

## What this doesn't do

- Programs of the same person on this machine can get around it in other ways, such as with a
  debugger or by changing `system.toml` or `rules.toml`, which count from the next start. It holds for programs on another machine, in a sandbox,
  or of someone else.
- Some things are open to everyone in `app`, as apps need them: opening files and apps (`opener?open`,
  `application?launch`), and putting views into objects of others. Daemons and programs from a terminal can also paste
  (`clipboard?paste`, and into their own fields) and have a `shortcut` without anyone being asked. A rule such as `deny ask clipboard?paste` is for a
  program that shouldn't.
- Wayland and X11 apps are one client here: `wayland`.
