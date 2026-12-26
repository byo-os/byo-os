# Settings

`byo-settings` keeps what people have chosen, and tells everyone when it changes. It works much
like `defaults` on a Mac: every setting has a **domain** and a **key**, any program can have its
own domains, and there is a command to look at them and change them. Programs can also ask to be
told about single settings.

## Files

Each domain is a TOML file:

```toml
# ~/.config/byo-os/settings/appearance.toml
color-scheme = "light"
accent = "#ec4899"   # as pink as it gets
```

They can be edited by hand, which counts at once. When a program changes something, only that
value is different afterwards: comments, order and spaces stay. A file with a mistake in it
changes nothing until it is fixed.

If a file doesn't have a key, the next of these places counts:

1. `$XDG_CONFIG_HOME/byo-os/settings/`, or `~/.config/…`. Only this one is ever written to.
2. `/etc/byo-os/settings/`, for whoever runs the machine
3. `byo-os/settings/` in each of `$XDG_DATA_DIRS`, for whoever makes the system
4. the same places again, for the same key in the domain `global`
5. what `byo-settings` has built in

Domains and keys have letters, digits, `-`, `_` and `.`. Values are texts, numbers, booleans and
lists of texts. Anything else in a file is given to programs as it is written there.

## The command

```sh
byo-settings read appearance                    # all of a domain
byo-settings read appearance accent
byo-settings write appearance color-scheme light
byo-settings write notes recent -list a.txt b.txt
byo-settings delete appearance accent           # as it was by default
byo-settings domains
```

The type of a value is that which it had before, or else `write` finds out what it looks like.
`-string`, `-number`, `-bool` and `-list` say it. It works without BYO/OS running, too.

## For programs

Who wants to know a setting makes a `setting` object for it, and is told what it is at once, and
then each time that it changes:

```
→ +setting size domain=org.notes key=font-size default=14
← !change 0 size value=14 unset
← !change 1 size value=18 type=number
→ .set size value=20
→ .unset size
```

| Prop      | Meaning                                                         |
|-----------|-----------------------------------------------------------------|
| `domain`  | Which one, or else that with the name of the program            |
| `key`     | Which setting in it                                             |
| `default` | What to say if nobody has chosen anything. It isn't written anywhere |

`!change` has the `value`, and its `type`: `string`, `number`, `bool` or `list`, which has an
entry in each line. With `unset`, there is no such setting, and `value` is the `default`, if any.

`.set` changes it. `type` is optional, as for the command. Whoever sends it isn't told about it
again, but all others are. If it can't be written, or isn't of that type, `!change` says what it
is instead.

## What everyone needs

Some domains are also ordinary objects that anyone can observe, with a prop for each key:

| Domain       | Object                        | Keys                                       |
|--------------|-------------------------------|--------------------------------------------|
| `appearance` | `appearance settings:look`    | see [Appearance](../DESKTOP.md#appearance) |
| `keys`       | `key-bindings settings:keys`  | `style`, see below, and `text-editing`     |

`.set settings:look color-scheme=light ~contrast` changes them: `~` goes back to the default.
Booleans are flags, which aren't there if they are `false`.

The logo at the start of the menu bar has the color of text. `byo-settings write panel logo color`
gives it its own colors. `windows` has the
[buttons and the bar](../windows/WINDOWS.md#our-buttons-on-your-content) of windows.

## Keys as on a Mac, or not

With `style = "mac"`, which is the default, ⌘ (the Super or Windows key) does what Control does on
a PC. `style = "pc"` leaves everything as it is there.

| Keys              | With `mac`                                                      |
|-------------------|-----------------------------------------------------------------|
| ⌘C, ⌘V, ⌘Z, ⌘S …  | Copy, paste, undo, save …                                       |
| ⌘← and ⌘→, ⌘↑ and ⌘↓ | To the start and end of the line, and of the text            |
| ⌥← and ⌥→, ⌥⌫     | By words                                                        |
| ⌘[ and ⌘]         | Back and forward                                                |
| ⌘Tab, ⌘Q, ⌘H, ⌘M, ⌃⌘F | [Windows](../windows/WINDOWS.md#keys)                       |
| ⌘Space            | Search. With `pc`, ⌘ alone does it as well                      |

Programs for BYO/OS get the keys as they are, with `mod-meta`, and should treat it like
`mod-ctrl`. Those for Wayland and X11 don't know anything about that, so
[`byo-wayland`](../wayland/WAYLAND.md) gives them the keys that they expect instead: Ctrl+C for
⌘C, or Home for ⌘←. In terminals, ⌘C is Ctrl+Shift+C. Control itself stays what it is, so Ctrl+C
works, too.

Menus say `shortcut="Ctrl+Shift+N"`, as always. Whoever draws them shows ⇧⌘N.

`text-editing` is `standard`, `emacs` or `vim`. See
[`INPUT.md`](../../system/compositor/INPUT.md#which-keys).
