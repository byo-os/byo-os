---
title: How It Works
description: The orchestrator, the compositor, daemons, and the tree of objects between them.
---
BYO/OS is made of separate programs that talk through one in the middle.

```text
   app ──stdout──▶ ┌──────────────┐ ──────▶ compositor
       ◀──stdin─── │ orchestrator │ ◀────── input events
                   └──────────────┘
                     ▲  ▲  ▲  ▲
                     │  │  │  └── windows
                     │  │  └───── text
                     │  └──────── controls
                     └─────────── icons, files, sound …
```

## The orchestrator

It starts programs, and passes on what they say to each other. It also keeps the **tree**: every object that exists, with its current props. From that follows most of what makes BYO/OS robust:

- If the compositor crashes, it starts again and gets the current tree. Apps don’t notice.
- If a daemon crashes, its parts are drawn again when it is back.
- If an app crashes, its objects are gone, and nothing else is affected.

Every program has its own names. What an app calls `save` is `notes:save` for everyone else, so two apps can’t get in each other’s way. [Rules](/developers/reference/firewall/) say what a program may do to others.

## The compositor

It draws `view`, `text`, `layer` and a few other types, does the layout, runs transitions, and sends input. It is built with [Bevy](https://bevy.org) and wgpu, and has a second renderer that needs no GPU.

To the orchestrator, it is a client like any other. There can be two of them, and one can come later.

The tree is **retained**. An app describes an object once and then only sends what changes. Scrolling, hovering, springs and transitions run in the compositor, so they stay smooth while the app is busy.

## Daemons

An app that wants a button writes `+button save label="Save"`. The compositor doesn’t know what that is. The controls daemon has said that it owns the type:

```byo
#claim button
```

So the orchestrator asks it what this button consists of:

```byo
?expand 0 notes:save kind=button label="Save"
```

and it answers with things that the compositor knows:

```byo
.expand 0 {
  +view root class="skin-button px-control h-control" {
    +text label content="Save"
  }
}
```

The app never sees any of this. It is how all apps look alike, and how one program can change the look of every button. Anyone can do the same for [types of their own](/developers/daemons/).

Windows, text fields, icons, lists, file dialogs and menus work like that, too.

## Batches

Everything in one escape sequence happens at once. If a window gets another size and another content in the same batch, nobody ever sees only one of the two. If a batch has types of daemons in it, the orchestrator waits for their answers, and then sends all of it to the compositor.

## Why escape sequences?

- **Every language can do it.** Writing to stdout is the first thing that one learns in any of them.
- **It goes wherever a terminal goes**, which includes SSH, containers and serial lines.
- **You can read it.** To see what an app does, look at its output.
- **It is easy to test.** An app is a function from text to text.

Terminals have shown for years that this carries further than one would think: the [Kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/) sends images in the same way, and BYO/OS understands it next to its own.

What is large, such as frames of a video, doesn’t go through stdout. Programs share [memory](/developers/drawing/) for that, and only say where it is.
