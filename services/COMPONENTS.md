# Programs of others that something needs

Some things here are done by programs that aren't a part of BYO/OS. Whoever needs one says so in the same way everywhere, and offers
to get it: `byo_kit::component`.

| What | Who needs it | How it gets here |
|---|---|---|
| [Ladybird](webview/WEBVIEW.md#the-engine) | `byo-browser`, `byo-webview` | a download, for Linux and for macOS on Apple silicon |
| Transmission | [`byo-torrents`](../apps/torrents/TORRENTS.md) | a package |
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
    why: "Torrents uses this free program to download and share.",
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
- The first **package** counts whose package manager is there.

## What happens

- With a download, or with Homebrew, a button does it. What goes on is shown there, and as a `task`, which can be stopped.
- Any other package manager needs the rights of an administrator, and **we never ask for those**. People get the command, to type it
  themselves, and "Try again".
- Without Homebrew on a Mac, it says where that is from. Installing it needs a password as well.
- If the project has nothing for this computer, it says so.

## Using it

An `Installer` has what is shown, and what goes on:

- `installer.tell(…)` says who gets the news from its thread. The main loop gives them to `hear`, which says whether it is there now.
- `installer.shown().draw("", page)` draws all of it into a view with `flex-col items-center gap-3`.
- Events go to `event` first, and `do-get-component` and `do-stop-component` to `act`. `do-again` is for the program itself: it
  calls `look_again` and tries once more.

In a list, each row has what `shown().status()` says and `shown().draw_button("-3", page)`. As there is one task for each program, only
one of them can be on its way.

Where there is only space for a sentence, `COMPONENT.hint()` is one. `component::Job` runs a script like that without the rest.
