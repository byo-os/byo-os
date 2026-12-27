# Programs of others that something needs

Some things here are done by programs that aren't a part of BYO/OS. Whoever needs one says so in the same way everywhere, and offers
to get it: `byo_kit::component`.

| What | Who needs it | How it gets here |
|---|---|---|
| [Ladybird](webview/WEBVIEW.md#the-engine) | `byo-browser`, `byo-webview` | a download, for Linux and for macOS on Apple silicon |
| Transmission | [`byo-torrents`](../apps/torrents/TORRENTS.md) | a package |
| QEMU | [`byo-machines`](../apps/machines/MACHINES.md) | a package, and another one for `qemu-img` on some systems |
| Podman | [`byo-containers`](../apps/containers/CONTAINERS.md), if there is no other engine | a package |
| UDisks | [`byo-disk-utility`](../apps/disk-utility/DISK-UTILITY.md) on Linux | a package |
| ffmpeg | `byo-video-editor`, `byo-capture` for videos, `byo-audio-recorder` for other formats than WAV | a package |
| libmpv | [`byo-media`](media/MEDIA.md) | a package |
| Dictionaries | [`byo-input`](input/INPUT_METHODS.md) for Japanese and Chinese | a download |
| Dictionaries for spelling | the text daemon. [`byo-preferences`](../system/compositor/INPUT.md#spelling) offers them | downloads, one for each language |
| libarchive | [`byo-archives`](archives/ARCHIVES.md) for RAR and CAB | macOS and most Linux systems have it. It only says that it is missing |
| Coding agents | [`byo-agents`](../apps/agents/AGENTS-APP.md) | they have a list of their own, which people can add to |

## Describing one

```rust
pub static COMPONENT: Component = Component {
    name: "Transmission",
    // “Install Transmission to …”
    to: "download torrents",
    why: "It runs separately, and only for this app.",
    from: "transmissionbt.com",
    license: "GPL 2 or 3",
    size: "",
    download: None,
    packages: &[
        Package::new(Manager::Apt, "transmission-daemon"),
        Package::new(Manager::Brew, "transmission-cli"),
    ],
};
```

- A **download** has a script for `sh`, with the addresses and a SHA-256 for each, and the systems that there are downloads for. It
  gets the `arguments`, writes `progress <done> <all>` in bytes, and puts everything into the folder of the user, only once it is
  complete and checked. If it is stopped, it removes what is there. Only what the project offers itself is downloaded, never builds
  of others.
- The first **package** counts whose package manager is there. One that we can start counts more than one whose command has to be typed.

## What happens

- There is one line, “Install Transmission to download torrents”, and a button that does it. What goes on is shown there, and
  as a `task`, which can be stopped.
- What will be installed, from where, its license, and the command to type in a terminal instead are behind “More Info”. If
  nothing here could ask for a password, that is the only way, and the button is “Show Instructions”.
- Without Homebrew on a Mac, it says where that is from. Installing it needs a password as well.
- If the project has nothing for this computer, it says so.

## Packages on Linux

Installing them needs the rights of an administrator. **No app of ours has those, or ever sees a password**: the system asks for it, with
polkit, whose question [`byo-permissions`](permissions/POLKIT.md) shows, or that of another desktop. The first of these counts:

1. **PackageKit**, if it is there. `byo-install-package <name>` (`services/dbus/src/install.rs`) looks for the package with exactly this name, has
   PackageKit simulate what would happen, says how many packages that are and how large, and installs them. If others would have to be
   removed, or one isn't signed by someone whom the system trusts, it ends there.
2. **`pkexec`** with the package manager: `pkexec --disable-internal-agent /usr/bin/apt-get -y --no-remove … install <name>`. Both are only
   taken from the folders of the system, and only if nobody but root can change them. All arguments are from a table in
   `component.rs`, without a shell. How far it is, only apt says.
3. **Nix** needs no such rights, and runs as it is.
4. Otherwise, there is only the command.

No checks of a package manager are turned off anywhere, also not after something failed. Once packages are being installed, it can be too late
to stop that. What runs as root doesn't listen to us at all, and the button says so.

To try it without installing anything: `target/debug/byo-install-package bash` says that it is there already, by ending without an error.

## Using it

An `Installer` has what is shown, and what goes on:

- `installer.tell(…)` says who gets the news from its thread. The main loop gives them to `hear`, which says whether it is there now.
- `installer.shown().draw("", page)` draws all of it into a view with `flex-col items-center gap-3`.
- Events go to `event` first, and `do-get-component` and `do-stop-component` to `act`. `do-again` is for the program itself: it
  calls `look_again` and tries once more.

In a list, each row has what `shown().status()` says and `shown().draw_button("-3", page)`. As there is one task for each program, only
one of them can be on its way.

Where there is only space for a sentence, `COMPONENT.hint()` is one. `component::Job` runs a script like that without the rest.
