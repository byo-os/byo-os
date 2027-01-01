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
| restic | [`byo-backup`](backup/BACKUP.md) | a download for Linux and macOS, or a package |
| ffmpeg | `byo-video-editor`, `byo-capture` for videos, `byo-audio-recorder` for other formats than WAV, `byo-camera` for videos | a package |
| Git, Jujutsu, Mercurial | [`byo-versions`](versions/VERSIONS.md), whichever a folder is made with | a package |
| man | [`byo-help`](../apps/help/HELP-APP.md) for manual pages | macOS and most Linux systems have it. Otherwise, a package |
| libmpv | [`byo-media`](media/MEDIA.md) | a package |
| Piper, eSpeak NG and voices | [`byo-speech`](speech/SPEECH.md) on Linux. macOS has its own | downloads, and a package for eSpeak NG |
| whisper.cpp and models | [`byo-dictation`](dictation/DICTATION.md) | a package, and downloads for the models |
| sherpa-onnx and live models | [`byo-dictation`](dictation/DICTATION.md#live), to write while someone speaks | downloads: a library from PyPI, and files from Hugging Face |
| Dictionaries | [`byo-input`](input/INPUT_METHODS.md) for Japanese and Chinese | a download |
| Dictionaries to look up words | [`byo-dictionary`](dictionary/DICTIONARY.md). `byo-lexicon` offers them | downloads, one for each |
| Lists of common words | [`byo-keyboard`](keyboard/KEYBOARD.md#words), to suggest and correct words | a download, one for all languages |
| A language model for typing | [`byo-inference`](inference/INFERENCE.md), for suggestions of the keyboard that fit the sentence | a download from Hugging Face |
| Dictionaries for spelling | the text daemon. [`byo-preferences`](../system/compositor/INPUT.md#spelling) offers them | downloads, one for each language |
| libarchive | [`byo-archives`](archives/ARCHIVES.md) for RAR and CAB | macOS and most Linux systems have it. It only says that it is missing |
| OpenSSH Server | [`byo-remote-shell`](remote/REMOTE.md#linked-devices) | a package |
| firewalld, OpenSnitch | [`byo-rules`](network-firewall/NETWORK-FIREWALL.md) on Linux | a package. `byo-network-firewall` installs it, as the app is in a sandbox |
| Fonts of themes, such as Roboto for “Paper” and Go for “Cupertino Pinstripe” | the compositor and [`byo-fonts`](fonts/FONTS.md) find them in `~/.local/share/byo/fonts`. The page Appearance in Settings offers them | downloads |
| libfido2, fprintd | [`byo-lock`](lock/LOCK.md#other-ways-to-unlock) for security keys and fingerprints | a package |
| Models for faces | [`byo-lock`](lock/LOCK.md#face-recognition), with [`byo-faces`](../libs/faces/FACES.md) | a download |
| WenQuanYi Bitmap Song | the compositor, for small Chinese text [without smooth edges](https://github.com/byo-os/tuned-fonts/blob/main/tuned/TUNED.md#chinese-japanese-and-korean) | a download |
| Xwayland | `byo-wayland` on Linux, for X11 apps | a package |
| Coding agents | [`byo-agents`](../apps/agents/AGENTS-APP.md) | they have a list of their own, which people can add to |

## Describing one

All of them are in one list: the files in [`components/list`](components/list), with one file for each, or several `[[component]]` with an
`id`. They become a part of the programs, so nobody can change what is downloaded, or what runs as root. The name of the file is the
ID. To add one, write the file, and add its name to `FILES` in `libs/kit/src/component/list.rs`. Tests check what is in it.

```toml
name = "Transmission"
to = "download torrents"            # “Install Transmission to …”
why = "It runs separately."         # behind More Info, can be left out
from = "transmissionbt.com"
license = "GPL 2 or 3"
used-by = ["Torrents"]              # names of our apps
kind = "program"                    # or dictionary, voice, model, font: where it is in the settings
systems = ["linux"]                 # if it makes no sense on others
keep = true                         # a part of the system, which we never remove
programs = ["transmission-daemon"]  # it is there if one of these is,
not-of = ["macos"]                  # but not that of the system itself there, if we can't use it,
libraries = ["libmpv.so.2"]         # or one of these

[packages]                          # apt, dnf, pacman, zypper, apk, brew, nix
apt = "transmission-daemon"
brew = { name = "transmission-cli", note = "What else to know" }
dnf = { name = "for-others", arm = "for-64-bit-arm" }
```

**Files** with checksums that only have to be downloaded, such as a dictionary or a voice, need no script. They go into a folder of their
own in `~/.local/share/byo`. Put the license next to them, as one more file:

```toml
[download]
to = "voices/amy"
files = [
    { url = "https://example.org/amy.onnx", sha256 = "…", bytes = 63201294, name = "amy.onnx" },
    { url = "https://example.org/LICENSE", sha256 = "…", bytes = 1071, name = "LICENSE" },
]
```

`list::own_folder().join("voices/amy")` is where they are then, all of them or none.

**Anything else** has a script for `sh` (`script = "name"`, from `SCRIPTS` in `list.rs`), with the addresses and a SHA-256 for each. It gets
the `arguments`, writes `progress <done> <all>` in bytes, and puts everything into the folder of the user, only once it is complete and
checked. If it is stopped, it removes what is there. `systems = ["linux x86_64"]` in `[download]` says what there are downloads for,
`there` is the file or folder in `~/.local/share/byo` that says that it is installed, and `files` is all that belongs to it there. Only what
the project offers itself is downloaded, never builds of others.

**Fonts** can also come with the system, such as with a distribution that has more licenses than we do: those in `/usr/share/byo/fonts` count as well, with the
same folders as in `~/.local/share/byo/fonts`. They can't be removed here.

If there is a download for this computer, it counts first, and then the first package whose package manager is there, in the order above.
One that we can start counts more than one whose command has to be typed.

In a program:

```rust
pub static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("transmission"));
let installer = Installer::new(&COMPONENT, APP);
```

`list::find("transmission")` has the rest, such as `is_there()`.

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
   taken from the folders of the system, and only if nobody but root can change them. All arguments are from tables in our
   programs, without a shell. How far it is, only apt says.
3. **Nix** needs no such rights, and runs as it is.
4. Otherwise, there is only the command.

No checks of a package manager are turned off anywhere, also not after something failed. Once packages are being installed, it can be too late
to stop that. What runs as root doesn't listen to us at all, and the button says so.

## For everyone on the computer

What is a download can also be in `/usr/local/lib/byo` and `/usr/lib/byo`, or `byo` in a folder of `$XDG_DATA_DIRS`. Our programs look in the folder of the
user first, and then in these (`list::all_folders()` and `list::place()`), so a distribution can come with them. Settings shows those as part of the system,
and can't remove them. If someone gets a newer version, it is in their own folder, and is used instead.

Whoever makes a system asks `byo-components` what belongs into it, so the list here is the only one:

```sh
byo-components --list                                    # the ID, the kind, and the ways to get it
byo-components --packages apt opensnitch                 # names of packages, without those for opensnitch
byo-components --download /tmp/image/usr/lib/byo piper   # what has no package, with the same checks as always
```

[`distro`](../distro/README.md) does that.

## The service

`byo-components` knows which of them are there, how large they are, and what would still need them. **Settings > Components** shows that, by kind and
with sizes, and is where they can be removed. Pages such as “Spelling” or that of an app show those that they use, too. An app that offers something itself runs the same code of `byo_kit`, and tells the service when it is done.

The object is `components:components`, of type `components`. Its `version` is another one whenever something has changed, and while something is
on its way, it has `busy=<id>`, `doing=install` or `remove`, `progress` from 0 to 100 if that is known, and `status`.

| Request | |
|---|---|
| `?components 0 components:components` | Looks at the computer, which can take a second, and answers with one line for each in `ids`, `names`, `kinds`, `to`, `used-by`, `from`, `licenses`, `sizes`, `bytes`, `versions`, and with those below |

| | |
|---|---|
| `states` | `missing`, `installed`, or `old` if there are only files of an older version |
| `by` | Who has installed it: `download`, `apt`, `brew` and so on, `system` if it came with the system as above, or `other` if that isn't known, such as something that was built here |
| `removable` | `yes` or `no` |
| `ways` | How a missing one can be installed: `install`, `type` if someone has to type the command, or `none` |
| `commands` | The command for that |

| Message | |
|---|---|
| `.install components:components id=ffmpeg` | One after the other, each with a `task` |
| `.remove components:components id=ffmpeg` | Asks first. `parent` is the window that the question is about |
| `.stop components:components id=ffmpeg` | Ends the installation, or takes it out of the queue |
| `.show components:components id=ffmpeg` | Opens the page in Settings, at this one. The ID can also be a kind, such as `voice`. The address is `byo-settings:components/ffmpeg` |
| `.look components:components` | Something may have changed. Everyone may send this and `.show`, the others need the profile `components` |

### What isn't in the list

People can have others, such as a dictionary that they have copied into its folder. Whoever uses them says so with an object of the type
`installed-items`: `+installed-items installed kind=dictionary used-by=Dictionary ids="mine" names="My Words" sizes="1200000"`, with a line for each,
and the size in bytes. `byo_kit::component::items` writes that. `byo-components` puts them into its answer, with IDs such as
`from-dictionary-mine`. After it has asked, it sends `?remove 0 dictionary:installed id=mine` to the owner, which removes it, or answers with an
`error`. `byo-dictionary` and `byo-speech` have such objects, which needs `allow make installed-items`. Fonts of people are in Font Book.

## Removing

- A **download** is a folder of our own in `~/.local/share/byo`. What is removed is exactly what is in `files`, also of older versions.
- A **package** is only removed if its package manager says that nothing else needs it: `apt-get -s remove`, `rpm -q --whatrequires`,
  `pacman -Qi`, `apk info -r` or `brew uses --installed`. That is asked again right before the question, and if something needs it, the
  answer says what. Without an answer, nothing is removed.
- What does it then is a command that refuses as well if something needs the package, so nothing can go wrong in between:
  `dpkg --remove`, `rpm -e`, `pacman -R`, `apk del`, `brew uninstall`. They run like those that install, with `pkexec`.
- Only the package itself is removed. What was installed along with it stays, as others may use it by now without saying so.
- What has `keep`, or isn't from a package manager that we know, can't be removed here.

To try it without installing anything: `target/debug/byo-install-package bash` says that it is there already, by ending without an error.

## Using it

An `Installer` has what is shown, and what goes on:

- `installer.tell(…)` says who gets the news from its thread. The main loop gives them to `hear`, which says whether it is there now.
- `installer.shown().draw("", page)` draws all of it into a view with `flex-col items-center gap-3`.
- Events go to `event` first, and `do-get-component`, `do-stop-component`, `do-component-info` and `do-show-components` to `act`. The last one is
  “Manage Components…”, which opens the page in Settings. Elsewhere, `component::show(id, out)` does that. `do-again` is for the program itself: it
  calls `look_again` and tries once more.

In a list, each row has what `shown().status()` says and `shown().draw_button("-3", page)`. As there is one task for each program, only
one of them can be on its way.

Where there is only space for a sentence, `COMPONENT.hint()` is one. `component::Job` runs a script like that without the rest.
