# Help

`byo-help` (`org.byo.Help`) shows our pages about apps and topics, and the manual pages of the system. Both look the same, have links to each
other, and are found with the same search field. A page is shown by the engine of the browser, as a [`web-view`](../../services/webview/WEBVIEW.md#pages-of-an-app), so text can be selected
and copied as anywhere else.

(The pages about apps are called `HELP.md`, so this file has another name.)

## Pages

| Where | About |
|---|---|
| `apps/<app>/HELP.md` | that app |
| `apps/help/pages/<topic>.md` | everything else, such as windows and keys |

If you change what an app can do, change its page, too. A new app should have one. They are short, say how to do something and not how it is made,
and follow [`WORDING.md`](../../services/WORDING.md).

```markdown
<!-- org.byo.Notes | org.byo.Notes | write, text, list -->
# Notes

Write down ideas and lists, and keep them in folders.

## Write a note
```

The first line has the app ID, an icon, and words that people may look for. A topic has a number instead of the app ID, which is its place in the
sidebar. The icon is the name of an app's icon, or names as for [`icon`](../../services/icons/ICONS.md). After it come the title, and a first paragraph that is shown in results.

Shortcuts are written as on a Mac (⇧⌘N), in the order ⌃⌥⇧⌘. Of Markdown, all that `byo_kit::markdown` knows works. There are no images.

`build.sh` and `system/boot/install.sh` copy the pages to `byo-os/help/<name>.md` in a folder for data. Other apps can put theirs there as well, such as
`/usr/share/byo-os/help/org.example.App.md`. A program that runs from the folder it was built in finds them in the sources.

## Addresses

| | |
|---|---|
| `help:notes`, `help:org.byo.Notes` | A page, by its name or its app |
| `help:notes#write-a-note` | A heading in it: small letters, `-` for spaces, and without other signs |
| `man:ls(1)`, `man:ls` | A manual page |
| `/path/to/ls.1` | A file with one |

These work from anywhere, with `?open` or as an argument of the program. In pages, there can also be links with `https:`, `mailto:` and `byo-settings:`,
which others open. Nothing else is followed.

The first item of the Help menu, “Notes Help”, comes from [`byo-menus`](../../services/menus/MENUS.md) for each of our apps. If an app has a menu “Help”
of its own, its items are below that. For an app without a page, Help says so.

## Manual pages

`man` reads them, with everything it can do with compressed files, languages and `MANPATH`. It is started without a shell, and names
that begin with a dash aren't given to it. It is told that lines may be 10,000 characters long, so that each paragraph is one line, and we wrap it ourselves.

`man.rs` makes headings, paragraphs, options, lists and examples of that, by how far lines are indented and what is bold. That is guessing, as
nothing else is left of the source: in doubt, lines stay as they are, in a box with letters of one width. It knows the output of groff and mandoc.

What `man` writes is only data. It is limited in length and time, and control characters are left out.

Which pages there are comes from the names of the files, and what they are about from `man -k .`, in threads of their own. If there is no `man`, the
page for it offers to [install it](../../services/COMPONENTS.md).

## How a page is shown

`web.rs` writes a page as HTML, with the colors of the theme, and Help gives it to a `web-view`. There are no scripts in it, and a policy says that it can't load
anything. All text is escaped, as manual pages come from others. Links are only followed if they are [addresses](#addresses) that Help knows.

Without the engine, which is a download, Help draws the same page with ordinary views. That happens as soon as the `web-view` says `error`, and until Help is
started again. On Windows, iOS, Android and the web, there is no `web-view` at all, so it is always that way. There, text can't be selected, and only the first 120 pieces are there at first, and more come as one scrolls, as some manual pages have thousands.

## Files

| File | |
|---|---|
| `lib.rs` | what happens |
| `draw.rs` | what one sees |
| `web.rs` | a page for the engine |
| `pages.rs` | our pages |
| `manual.rs`, `man.rs` | which manual pages there are, and reading one |
| `content.rs` | what a page consists of, whichever it is, and finding something in it |
| `search.rs`, `place.rs` | searching everything, addresses, and going back |

## What isn't there

- The icon of an app at the top of its page, if the engine shows it
- Translations of our pages
- Info pages of GNU
