# `byo-native`

Builds and starts one of our apps on its own, on any [platform](../PLATFORMS.md).

```sh
cargo run -p byo-native -- run gtk notes          # or `byo-native run gtk notes`, once it is built
byo-native build win32 notes editor --release
byo-native build winui notes                      # with the controls of Windows 11
byo-native run byo notes -- ~/list.md             # with a file for the app
byo-native run macos notes --look byo
byo-native run android gallery -- /buttons        # on the phone or emulator that is connected
byo-native apps ios       # what there is, and why the rest isn't
byo-native doctor qt      # what is missing here to build it, and how to get it
byo-native check          # mistakes in app.toml and platform.toml
byo-native entries        # write the .desktop files again
```

## What it makes

`target/native/<platform>/<app>` has everything in it:

| | |
|---|---|
| `bin` | The orchestrator, the host, the app and the services it needs |
| `share` | Fonts, icons, themes and so on. Programs find it next to their own folder. |
| `system.toml` | What the orchestrator starts |
| `notes` or `notes.cmd` | Starts it |

What is made for `winui` needs the Windows App Runtime on the computer where it runs. It isn't in the folder: the app offers to download it if it is missing, see [there](../winui/README.md).

On Apple platforms, this is in an app such as `Notes.app`. For the web, there is an `app.json` for the page, with a list of all files. On Android, it is in `Notes.apk`, see [below](#android). With `--release`, the folder can be moved to another
computer. Without, `share` only has links, which is faster.

`system.toml` is made from [that of the desktop](../../system/orchestrator/config/system.toml), so rules are written only once. The app is called `app-<program>`, as in the desktop, and gets the
same rules and sandbox. Everything ends with it. Services that behave differently for one app are told so with `args` in [`platforms.toml`](../platforms.toml), such as
`byo-windows --alone`. The host has the look in `BYO_LOOK`. The app gets what its start file was started with, such as `gallery/gallery /lists` or the path of a file.

Settings, notes and so on are the same files as those of the desktop. Services that shouldn't run twice, such as `mail`, `messages`, `devices` and `calendar`, do so if the desktop runs at the same time.
So end it before you start an app that has one of them.

## Platforms

`platforms/<name>/platform.toml` describes one:

| Key | |
|---|---|
| `title` | As people know it |
| `builds-on`, `runs-on` | `linux`, `macos`, `windows` |
| `start` | Commands of `run` where it doesn't run by itself, such as in a simulator. `{args}` are the arguments for the app, and `{args-list}` all of them in one, with commas and quoted for a shell. Words in a list of their own are only there if there are some. |
| `target`, `toolchain`, `[env]` | For cargo |
| `[[folder]]` | One that can be in different places: the first that is there of `variables` of the environment and the `usual` ones. Its `name` stands for it in commands, `[env]`, `[[requires]]` and the next of these. |
| `[device]` | `ask`, a command that says what processor the connected device has, and in `targets` what `run` builds for each. Their names are also those of the folders in an APK. |
| `bundle` | `folder`, `app-bundle`, `apk` or `web`, each is a file in [`src/bundle`](src/bundle) |
| `icon` | Where the icon of the app goes, as an `.ico` or `.icns`, which is made from ours |
| `programs` | `processes`, or `threads` of one program |
| `looks` | `native`, `byo`, the usual one first |
| `provides`, `[lacks]` | See [`APPS.md`](APPS.md#needs) |
| `without` | Services that the host does itself |
| `[host]` | `package`, `features`, `program`, `args`, and `made` if a step makes the program |
| `[[step]]` | `run`, a command `in` a folder, before cargo or `after` it |
| `[[file]]` | More files, `from` somewhere `to` a place in the folder of the app |
| `[[requires]]` | A `program`, `library` (for pkg-config), `folder` or `target` (of Rust) for `doctor`, with packages in `get` |
| `[info]`, `[reasons]` | For `Info.plist`. `[info-with.<need>]` is only for apps with that need |
| `[permissions]` | What the system calls them, for needs of apps |
| `[gradle]` | For an APK: its version, the sums of what is downloaded, and where the host is |

In commands and `from`, these stand for something: `{app}`, `{id}`, `{name}`, `{out}` (the folder of the app), `{bundle}`, `{built}` (where cargo puts programs), `{work}`, `{profile}` and `{target}`.

### Threads

Where programs can't start others, the tool makes a crate next to the folder of the app that has all of them in it, see [One process](../PLATFORMS.md#one-process). Each needs a library with
`pub fn run(io: byo::pipes::Io, args: Vec<String>) -> i32`. The host is one, too:

```rust
/// Starts the orchestrator with `byo_orchestrator::threads::run`, and draws. `session` is what is in `system.toml` otherwise.
pub fn run(session: &str, programs: &'static [(&'static str, byo::pipes::Program)], look: &str) -> i32
```

Without a `package` in `[host]`, the compositor is whoever has started the program, on stdin and stdout. In a browser, that is the page.

With `bundle = "apk"`, all is in a library that Java loads, and the host has this instead. `vm` is a pointer to its `JavaVM`:

```rust
pub fn loaded(vm: *mut JavaVM, session: &'static str, programs: &'static [(&'static str, byo::pipes::Program)], look: &'static str) -> i32
```

The tool says which programs have no `run` yet.

### Android

`byo-native doctor android` says which parts of the SDK are missing, with the command that gets each. It installs nothing itself, as whoever does that has to agree to the licenses.
If several devices are connected, `ANDROID_SERIAL` says which one is meant, as always with `adb`.

The tool writes a project for Gradle into `target/native/android/<app>-build/project`, which Android Studio can open, too. It has the manifest, the icon, the library and `share` of the app.
The code in Kotlin is a module that stays where it is, in [`platforms/android/host`](../android). Gradle itself is downloaded with a checked sum. So is the small program that does this, which
is kept in `target/native/downloads`.

`assets/share.txt` has a hash of everything in `share`, and then a line for each file.

With `--release`, these variables say what to sign it with. Without them, it is signed with the key for debugging, and only good for trying it out.

| | |
|---|---|
| `BYO_ANDROID_KEYSTORE` | The path of the keystore |
| `BYO_ANDROID_KEYSTORE_PASSWORD` | |
| `BYO_ANDROID_KEY` | The name of the key in there |
| `BYO_ANDROID_KEY_PASSWORD` | If it isn't the same |

`--release` also removes code of Kotlin that nobody seems to use, so what Rust calls by its name has to be in the rules of the host.
