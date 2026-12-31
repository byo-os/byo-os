# Sandboxes

An app in a sandbox only gets to files of the system, its own folder, and us. There are profiles for them, in
[`firewall.toml`](src/firewall.toml) or `system.toml`:

```toml
[sandbox.small]
read = ["$ASSETS", "$SHARE", "$DATA/byo-os/games"]
write = ["$DATA/byo-os/$NAME"]

[[match]]
process = "app-byo-calculator*"
sandbox = "small"
```

`$HOME`, `$DATA` (`$XDG_DATA_HOME`), `$SHARE` (`share` next to the folder of the program) and `$ASSETS` (`$BYO_ASSETS`, or `assets` where the
program was built) can be at the start of a folder, and `$NAME` anywhere in it: what
the program is called without `byo-`. Folders in `write` are made before it starts.

A `[[process]]` can have `sandbox = "small"`, and `?start` too, which is for an entry `X-BYO-Sandbox=small` in
`.desktop` files. A `[[match]]` counts more. It is on for Calculator, Solitaire, Minefield, Character Map and
Reminders, which only use that folder or no files at all.

In Settings, people can turn the sandbox of an app off, and allow “All files” and “Internet and local network”. Both are
for the next start. There is an `app-sandbox` object for each app that has one:

```
+app-sandbox orchestrator:sandbox-app-byo-calculator app=app-byo-calculator program="…" wanted=true state=partly lacks=network
```

`state` is `on`, `partly`, `none`, or `off` if someone wants it that way. `lacks` is what it can't hold here: `files`,
`network` or `programs`. The log says the same. If a program can't be started in its sandbox, it starts without one, and that
is `none`. The others still have theirs.

What programs start themselves is in the same sandbox. Programs that don't use our protocol have none, as they need the
socket of a display, nor do Flatpak and Snap, which bring their own.

## Linux

Neither of these needs any rights, and both stay for as long as the process and its children live:

- **Landlock** (`files`): it can read and run what is in `/usr`, `/etc`, `/nix/store` and so on, read `/proc` only about
  itself, and use `/dev/null` and `/dev/urandom`. It needs Linux 6.2 to count here, as files could still be made empty before
  that. From 6.7, it also forbids TCP, and from 6.12, signals to others.
- **seccomp** (`network`, `programs`): no new sockets, or only those for the internet if that is allowed. So it doesn't
  reach D-Bus, Wayland, X11 or PipeWire, either. No `ptrace` and the like, `io_uring`, `bpf`, keys of the kernel, mounts,
  namespaces, or typing into a terminal. On x86-64 and ARM64.

There are no namespaces of our own. Some distributions only allow them for some programs, containers often don't, and
they would hide what Landlock forbids already. A process in a namespace has more of the kernel to attack, not less.

`memfd` still works, which is how large data goes to others.

## Files that someone has chosen

A path from a file dialog or the command line is of no use in a sandbox, as Landlock rules can't be widened once a
process has them. So for now, **only apps that don't open files have one**. These would be ways to change that:

| Way | |
|-----|---|
| Hand over an open file | The orchestrator has a socket to each app, made before it starts. When it routes `!open`, or the answer of a `file-dialog`, it opens those paths, and sends the descriptors along. The app gets `/proc/self/fd/7`, which Landlock allows, as the file is open already. Saving over a file by renaming doesn't work with that, and folders need a way of their own |
| A helper that opens | seccomp can ask the orchestrator about each `openat`, which then opens the file and puts the descriptor into the app. Apps don't have to change, but a mistake there is one in all sandboxes |
| Portals | A folder of its own, as Flatpak has, where chosen files appear. It needs FUSE, and names aren't the real ones |

The first is what we should do next: only `kit` and the file dialogs would have to know. It is important that it is about what the
daemon has shown in the dialog, not what the app says.

## macOS

| | |
|---|---|
| `sandbox-exec` | Takes rules as text, for any program, without signing it. Apple has called it deprecated for years, and doesn't document its language, but its own programs use the same, and so do browsers |
| App Sandbox | The one that Apple supports. It is an entitlement that a program is signed with, so it can't be chosen by whoever starts it, and needs a bundle. Files from Apple's own dialog work, ours wouldn't without a security-scoped bookmark |
| TCC | The questions of the system about the camera, contacts and so on. They are about the app that is responsible for a process, which is the terminal or the orchestrator, so one answer is for all of ours |

So we use `sandbox-exec`, only with `mac-sandbox = true` at the top of `system.toml`. It denies files in the home folder
and other disks, writing anywhere but in its own folder, networks and sockets, Apple events, and signals to others. Many services of
the system can still be reached, so its state is never more than `partly`. Without the setting, it is `none`.

Without a sandbox, macOS itself still asks for what TCC is about, but for the whole desktop.
