# Starting and ending programs

The orchestrator starts what is in [`system.toml`](config/system.toml). While it runs, programs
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
| `env`     | Variables for it, such as `"LANG=de A='b c'"`                              |
| `folder`  | Where to start it                                                          |
| `foreign` | A flag: it doesn't use the protocol, as with Wayland apps. What it writes to stdout goes to the log |

It doesn't start again if it crashes. The answer has an `error` if it can't be started, such as
`not-allowed`.

```
?end 0 orchestrator:session process=orchestrator:app-notes
?end 1 orchestrator:session
```

The first one ends a program, or with `force`, doesn't give it any time. It works for all that
have a `process` object, even those that would start again if they crashed. Without `process`,
everything ends, which is how one logs out.

Only programs that have `can-start = true` in `system.toml` may do any of this. Others can run
on another machine, and shouldn't be able to run programs on this one then.

## Variables for everyone

An `environment` object has variables that all programs get that start after it. `byo-wayland`
uses that to say where to connect to:

```
+environment display WAYLAND_DISPLAY=byo-0 DISPLAY=:1
```

They are gone when the object is, or the program that made it ends. This takes `can-start`, too.
`env` in `system.toml` and `?start` counts more:

```toml
[[process]]
name = "notes"
command = "byo-notes"
folder = "/home/ana"
env = { LANG = "de" }
```
