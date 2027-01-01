---
title: BYO Native
description: Build an app for Linux, macOS, Windows, iOS, Android and the web from one source.
---
An app for BYO/OS only says what it wants to have on the screen. Who draws that is none of its business. So it can also run alone, without our desktop, on other systems, and there can have either our look or that of the platform.

```sh
byo-native run gtk notes             # with the controls of GNOME
byo-native run gtk notes --look byo  # with ours
byo-native run android notes         # on the phone that is connected
```

## Platforms

| Name | Controls | Runs on |
|---|---|---|
| `byo` | ours, with Bevy and wgpu | Linux, macOS, Windows |
| `gtk` | GTK 4 and libadwaita | Linux |
| `qt` | Qt 6 | Linux |
| `macos`, `ios` | SwiftUI, with AppKit and UIKit | macOS, iOS |
| `win32`, `winui` | common controls, or those of Windows 11 | Windows |
| `android` | Jetpack Compose with Material 3 | Android |
| `web` | HTML and CSS | browsers with threads |

## Begin

```sh
cargo build -p byo-native
byo-native doctor gtk       # what is missing here, and how to get it
byo-native run gtk calculator
```

## Your own app

An app needs two things:

1. An [`app.toml`](/developers/native/apps/), with its name, the services it uses, and what a platform has to allow:

```toml
id = "org.example.Recipes"
program = "recipes"
name = "Recipes"
comment = "Keep your recipes"
services = ["files"]
needs = ["own-files"]
```

2. For phones and the web, a library with `pub fn run(io: byo::pipes::Io, args: Vec<String>) -> i32`, as programs there are threads of one process. That is why BYO Native builds apps in Rust today. Apps in other languages run in the desktop, and from afar.

`byo-native apps ios` lists what can be built for a platform, and says why the rest can’t.

## How far it is

It is young. Each platform has a page in the repository that lists what is still missing there, such as the [web](https://github.com/byo-os/byo-os/blob/main/platforms/web/README.md#what-is-missing), [GTK](https://github.com/byo-os/byo-os/blob/main/platforms/gtk/README.md#what-isnt-there) and [Android](https://github.com/byo-os/byo-os/blob/main/platforms/android/README.md).

## Read on

- [How it works](/developers/native/platforms/): one engine, and a small backend for each platform
- [The tool](/developers/native/tool/)
- [Native widgets](/developers/native/widgets/), for those who write a backend
