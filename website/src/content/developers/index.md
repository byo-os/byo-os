---
title: Developer Documentation
description: Write apps, daemons and themes for BYO/OS, in any language.
---
A BYO/OS app is a program that writes text to stdout and reads text from stdin. What it writes describes a tree of objects, and the desktop draws them. That is the whole interface: there is no library that you have to link, and no socket that you have to find.

```sh
printf '\e_B
  +view hello class="p-6 bg-surface" {
    +text words content="Hello" class="text-2xl text-fg"
  }
\e\\'
```

## Learn it in this order

1. [Your first app](/developers/first-app/): a window with a button that counts, in Python, without a library.
2. [How it works](/developers/how-it-works/): the orchestrator, the compositor, and daemons.
3. [Layout and style](/developers/layout-and-style/): flexbox, classes and colors.
4. [Events](/developers/events/): input, answers and the focus.

Then choose what you need: [Rust](/developers/rust/), [your own controls](/developers/daemons/), [drawing pixels yourself](/developers/drawing/), or [running on other platforms](/developers/native/).

## Look things up

- [Commands](/developers/reference/commands/): every kind of command on one page
- [Grammar](/developers/reference/grammar/): the formal one
- [Colors and classes](/developers/reference/theme/)
- [Controls](/developers/reference/controls/), [lists](/developers/reference/lists/) and [windows](/developers/reference/windows/)

Most reference pages are the documents that lie next to the code. They describe the version that they were built from, and each has a link to its source.

## For coding agents

Each page of both manuals is there as Markdown, too: put `.md` at the end of its address instead of the slash, such as [`/developers/events.md`](/developers/events.md). [`/llms.txt`](/llms.txt) lists all of them, and [`/developers/llms-full.txt`](/developers/llms-full.txt) is this manual in one file. To give a page to an agent yourself, choose *Copy Page* at the top of it.

## Before 1.0

The protocol still changes. Nothing is removed without a reason, but there is no promise yet that an app for 0.1 works in 0.2 without changes.
