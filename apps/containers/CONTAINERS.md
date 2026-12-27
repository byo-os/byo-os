# Containers

`byo-containers` shows and changes containers, images, volumes and networks. The engine that runs them is another program, such as
Docker or Podman, which the app only talks to. If there is none, the window offers to
[install Podman](../../services/COMPONENTS.md). If one is installed but doesn't run, it offers to start it.

## Engines

`engines.rs` looks for them at these places, and every ten seconds again while none runs:

- `DOCKER_HOST`, and the contexts in `~/.docker/contexts`
- the sockets of Docker (also rootless), Docker Desktop, OrbStack, Colima, Rancher Desktop and Podman (rootless, of the system, and `podman machine`)
- the program `container` of Apple, on a Mac

The one that was chosen in the sidebar is saved in the setting `engine`. Otherwise, it is the one that `docker` would use if that runs,
or else the first one that does. Other computers are only asked once someone has chosen them.

All of them are a `Backend` (`backend.rs`), and `Can` says what one doesn't have:

| | How | What is missing |
|---|---|---|
| `docker.rs` | the API of Docker, version 1.44 or what the engine has, which Podman has as well. `http.rs` is a small client for it, with chunks, streams and upgrades | |
| `apple.rs` | the program, with its JSON | pausing, restarting by itself, times in logs, Compose |

Contexts with `ssh://` get a tunnel from `ssh` to the socket (`link.rs`), in a folder that nobody else may open. It can't ask for a
password, so there has to be a key. Connections with TLS aren't supported.

## Threads

The main loop never waits for an engine. `worker.rs` asks for containers every two seconds, and for the rest every ten, or as soon as something
has changed. What someone does has a thread of its own, which says `Said` in the end. News have the number of the engine that they
are of (`generation`), so nothing of the last one gets into the next.

Without a window, only pulling, Compose and what was begun goes on, and then the app ends. Logs and terminals end with the window.

## Logs and terminals

Both are an `interactive` `tty`, which gets everything with `?write`, see [`TERMINAL.md`](../../system/compositor/TERMINAL.md). Of logs, only text and
colors are left before that (`logs.rs`). Programs in a terminal can do in it what they want, but nothing outside: their titles, and what they want to
copy, are ignored. There is a limit for what is on its way, so a container that writes too fast has to wait.

The keys and the terminal for Apple's program are those of `apps/terminal`, whose files are used from there.

## What isn't trusted

- **Names, labels and output** can be anything. Those that are shown have no invisible characters (`shown`), and IDs of objects are
  made of them with `safe`.
- **Compose labels** say which files a project has. Before Compose reads them, people see their paths, and have to say yes. Stopping and deleting
  projects needs no files.
- **Environment variables** are often passwords. They aren't sent to the window before someone presses “Show Values”.
- **Ports** of new containers are only open for this computer, unless someone checks “Allow connections from other devices”. Docker's own
  default is everyone.
- **Programs** are started without a shell, with `--` where that exists.

## Deleting

Everything asks first. A container says whether it runs, which volumes stay, and has a checkbox for those without a name. What
is in use can't be deleted.

“Clean Up” lists the names of all that nobody uses, and deletes exactly those, one by one, not with the engine's own `prune`, which could
find others by then. Right before, it looks whether each of them still is unused. Volumes and stopped containers have to be checked by hand.

## Settings

In the domain `containers`: `engine`, `log-lines` and `timestamps`. The font is that of the terminal.

## What there isn't

Files in containers, passwords for private registries (images there have to be pulled with `docker` or `podman`), building images, and sorting by
columns.
