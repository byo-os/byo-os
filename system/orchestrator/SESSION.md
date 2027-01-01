# Starting and ending programs

The orchestrator starts what is in [`system.toml`](config/system.toml). `byo-orchestrator <command> …` starts that, too. If one of the processes there has
`takes-arguments = true`, as in a session for one app, all arguments are for that one instead. While it runs, programs
can ask it to start and end others. It does that itself because it is who they talk to: through
their stdin and stdout.

```
?start 0 orchestrator:session name=notes command="byo-notes 'my notes.txt'"
.start 0 process=orchestrator:app-notes
```

| Prop      | Meaning                                                                    |
|-----------|----------------------------------------------------------------------------|
| `command` | The program and its arguments, with quotes and `\` as in a shell. There is no shell that runs it, though |
| `name`    | What to call it, or else what the program is called. It gets `app-` in front, and a number at the end if there already is one |
| `env`     | Variables for it, such as `"LANG=de A='b c'"`. `byo-apps` gives the [token](../../services/windows/WINDOWS.md#tokens) of its first window to it in `BYO_TOKEN` |
| `folder`  | Where to start it                                                          |
| `background` | A flag: nobody waits for it, so it only gets the time of the processor and of disks that others leave. It can't get more later |
| `foreign` | A flag: it doesn't use the protocol, as with Wayland apps. What it writes to stdout goes to the log |
| `sandbox` | The name of its [sandbox](SANDBOX.md), unless there is another one for it by its name |

A program that isn't one of ours can't have a name that begins with `byo-`. It is called `app-other-byo-…` then.
What people have decided about an app, and `?decide`, are in [`PERMISSIONS.md`](PERMISSIONS.md). `?rules`, `?change-rules`,
`?try-rule` and `?refused` are in [`FIREWALL.md`](FIREWALL.md#for-the-app).

It doesn't start again if it crashes. The answer has an `error` if it can't be started, such as
`not-allowed`.

```
?end 0 orchestrator:session process=orchestrator:app-notes
?end 1 orchestrator:session
```

The first one ends a program, or with `force`, doesn't give it any time. It works for all that
have a `process` object, even those that would start again if they crashed. Without `process`,
everything ends, which is how one logs out.

Only programs whose rules allow it may do any of this, such as with `profile = "launcher"` in
`system.toml`. Others can run on another machine, and shouldn't be able to run programs on this
one then. See [`FIREWALL.md`](FIREWALL.md).

## Consoles

What a program that someone has started this way writes for people goes to a terminal that nobody
sees at first, and to the log, there without colors and the like. For those that are `foreign`,
that is stdin, stdout and stderr, and one can type there. For others, it is only stderr, as the
rest is for the protocol. Their `process` object has the flag `console`.

```
?output 0 orchestrator:session process=orchestrator:app-notes from=0
.output 0 data=aGVsbG8K next=6
?output 1 orchestrator:session process=orchestrator:app-notes from=6
.output 1 ended=done
.type orchestrator:session process=orchestrator:app-notes data=Aw==
.size orchestrator:session process=orchestrator:app-notes cols=80 rows=24
```

- `from` is how much one has already, so 0 is for all that there is. The last 256 KB are kept. If
  there is nothing new, the answer comes once there is.
- `data` is base64. It is never commands of the protocol, so show it with `?write` as in
  [`TERMINAL.md`](../compositor/TERMINAL.md).
- `ended` is `done`, or how it crashed. The last 8 that have ended can still be read.
- With `read-only`, one can't type.

If one has crashed, there is an object for it as long as its console can be read, for anyone who
observes them. `process` can be the ID of that, too, as another one may have the name by now:

```
+crash crash19 process=orchestrator:app-notes pid=1377 signal=11 reason="signal: 11 (SIGSEGV)" time=1798372800
?output 2 orchestrator:session process=orchestrator:crash19 from=0
```

If `systemd-coredump` is there, the console also gets where the program crashed: the stack of that
thread. It takes a moment to find out, so `ended` only comes after that. Where a script has started
the program, and stays, only the script is known here, so there is no stack.

Instead of `signal`, there is a `code` if it ended itself, with something else than 0. It isn't a
crash if someone has ended it with `?end`. `time` is in seconds since 1970.

The programs of `system.toml` have no console, as what they write goes to the log. The last 64 KB of that are
kept, though (`log.rs`). If one crashes, there is such an object for it, too, with the flag `service`, and `restarts` if it is
started again. `?output` with the ID of the crash then has what it wrote. The last 8 are kept, as with consoles.

This takes the profile `console`, see [`FIREWALL.md`](FIREWALL.md), as anything can be written
there. [`byo-apps`](../../services/apps/APPS.md#consoles) shows and hides them.

The program isn't controlled by this terminal, as it wouldn't survive the end of a script that has
started it otherwise. So `/dev/tty` doesn't work there. Ctrl+C does.

## Variables for everyone

An `environment` object has variables that all programs get that start after it. `byo-wayland`
uses that to say where to connect to:

```
+environment display WAYLAND_DISPLAY=byo-0 DISPLAY=:1
```

A program with the profile `compositor` doesn't get them, as it would open its window in its own display after a crash.
They are gone when the object is, or the program that made it ends. This takes a rule, too,
such as `allow set *DISPLAY`. `env` in `system.toml` and `?start` counts more:

```toml
[[process]]
name = "notes"
command = "byo-notes"
folder = "/home/ana"
env = { LANG = "de" }
```

## Attaching

Programs can also join by themselves, for example from a terminal, where stdin and stdout are for
people. The orchestrator listens on a socket, and says where in `BYO_SOCKET`. What goes over it is
the same as over stdin and stdout otherwise. `byo-attach` runs a program with it as both:

```
byo-attach ./my-app
byo-attach ssh server ./my-app
```

These clients are called `attached-1` and so on, and are gone when they close the connection.
They have a `process` object with the flag `attached`, and their `pid`. `?end` closes the
connection. They don't start again, and may do what any app may, see
[`FIREWALL.md`](FIREWALL.md).

Only programs of the same person can connect. `attach = false` in `system.toml` turns it off, and
`attach = "screen"` gives them that profile.
