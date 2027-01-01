---
title: Over a Network
description: Run an app on one computer, and use it on another.
---
Everything that an app says and hears goes through stdin and stdout. So whatever can connect these is a way to run it from afar, and SSH does exactly that:

```sh
byo-attach ssh server ./my-app
```

The app runs on the server. Its window is an ordinary window here, drawn here, in your theme and with your fonts. What goes over the network are objects, not pictures of them.

## What to keep in mind

- **Motion belongs into the compositor.** A transition takes one message. A loop that moves something takes sixty per second.
- **Paths mean nothing elsewhere.** Send an image as data, not as a file name.
- **Buffers need the same computer.** With `byo-remote`, which Remote Apps uses, they are sent as tiles or as a video. With plain SSH, they stay empty.
- **Answers take time.** Use the types of daemons, such as `text-field`, instead of answering each key.

## Rules for what comes from afar

A program on another computer shouldn’t be able to do everything that one here can. Attached programs get the rules of any app. For less, start them from `system.toml` with a [profile](/developers/reference/firewall/):

```toml
[[process]]
name = "office"
command = "ssh office ./dashboard"
profile = "guest"
```

## More than one app

[Remote Apps](/docs/apps/remote-apps/) has all apps and files of a computer, and keeps them running if the connection is lost. [Remote Desktop](/docs/apps/remote-desktop/) has whole sessions. If both sides have BYO/OS, these are sent as objects, too, and are as sharp as if they were here. [Remote sessions](/developers/reference/remote-objects/) says how.
