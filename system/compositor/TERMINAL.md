# Terminals

A `tty` shows text as a terminal does. There are two kinds.

## For what a program itself writes

Whatever a client writes outside of escape sequences of the protocol goes to its `tty`, as
`#redirect` says. That is for its own output. Never pass on that of others this way: they could
write commands of the protocol, which would be done in the client's name.

## For other programs

With `interactive`, there is a program on the other side that the client runs, or is connected
to. What it writes goes into a request:

```
+tty t interactive class="w-full h-full" scrollback=10000
?write 0 t data=G1szMW1yZWQ=
.write 0
```

`data` is base64 of any bytes. It goes to the emulator, and nowhere else. Commands of BYO/OS or
Kitty graphics in it do nothing, however they are written. The answer comes once it is there. A
client that waits for it, and doesn't have more than about 512 KB on the way, never gets ahead of
the screen.

Each frame shows all that has arrived, so send what belongs together in one request. If a program
begins an update with `ESC [ ? 2026 h`, nothing of it is seen until it ends that with
`ESC [ ? 2026 l`, or for 150 ms at most.

### What the owner is told

| Event     |                                                                                |
|-----------|--------------------------------------------------------------------------------|
| `grid`    | `cols`, `rows`, `cell-width` and `cell-height`, at first and if it changes     |
| `title`   | The program wants this `title`, or none                                        |
| `bell`    |                                                                                |
| `copy`    | It wants to copy `text`, with OSC 52. The flag `primary` is for the middle button. Reading the clipboard is never answered |
| `progress` | A program says how far it is, with OSC 9;4, as cargo and systemd do: `state` is `running`, `paused`, `failed` or `none`, and `value` how much of it is done in percent, if it knows |
| `reply`   | `data` in base64, to give to the program. It is the answer to a question of it |
| `mode`    | How it wants keys and the mouse. These flags are all that is on: `app-cursor`, `app-keypad`, `bracketed-paste`, `sgr-mouse`, `focus-events`, `alternate-screen`, `alternate-scroll`, `disambiguate`; and `mouse=click`, `drag` or `motion` |

Keys and pointers are ordinary events for the view around it. The owner turns them into what
programs expect.

### What the owner can say

| Message                                  |                                                 |
|------------------------------------------|-------------------------------------------------|
| `.select t column=2.6 row=0`             | Begin to select there. `by` is `word`, `line`, `block`, `all` or `none` |
| `.extend t column=9 row=3`               | Up to there                                     |
| `.scroll t lines=5`                      | Into the past, or back with less than 0. Or `to=top` and `to=bottom` |

`?selection 0 t` is answered with the `text`, or `error=empty`. `caret` is `block`, `outline` or
`none`. `font-size` and `font-family` are as for text, and `cols` and `rows` make the size fixed.

## byo-terminal

[`apps/terminal`](../../apps/terminal) has windows and tabs of these. Its settings (Ctrl+,) are in the domain `terminal`, and all but the last
three change all tabs at once:

| Key | Default | |
|---|---|---|
| `font-family` | | one of those with the category `monospace`, or that of the system |
| `font-size` | `14` | from 6 to 48, also changed with ⌘+ and ⌘- |
| `scrollback` | `10000` | how many lines are kept to scroll back to, at most 10,000 |
| `folder` | | where new windows start, if it isn't the home folder. New tabs start where the last one is |
| `shell` | | the shell, which can have arguments. Without one, it is `$SHELL` |
| `confirm` | `true` | whether there is a question before something is closed that still runs |

- **Output** is gathered for a moment, 2 ms after each piece and 8 ms in all, so that a line isn't
  seen after it was erased and before it is written again.
- **Passwords**: while a program reads a line without showing it, as `sudo` and `ssh` do, the view
  has `input-purpose=password`. Neither input methods nor anyone who has a `#tap` get what is typed
  then. "Secure Keyboard Entry" in its menu turns that on for everything.
- **Pasting** never has control characters in it, so that it can't press Enter after a trick to
  end the pasting. Line breaks are left, so shells without bracketed paste do run lines.
- **Files** that are pasted or dropped are paths, quoted for shells. Whoever has copied a text file
  offers what is in it, too, but that would run as commands.
- **Copying** by programs (OSC 52, as in tmux and Neovim, also over SSH) only works in the terminal
  that has the focus.
- Programs in it have `BYO_SOCKET`, so `byo-attach ./app` shows windows from there, and `xdg-open`
  opens files. These get in through the front door, with the rules for all apps. See
  [`FIREWALL.md`](../orchestrator/FIREWALL.md).
- Images of the Kitty protocol don't work in it yet. They need IDs of their own for each terminal,
  and may not name files.
