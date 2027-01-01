# The browser

`byo-browser` shows websites. The engine is that of [Ladybird](https://ladybird.org), which is independent of Google, Apple
and Mozilla. Ladybird has a program without any windows, `ladybird-hub`, that starts all others: one per website, one for the
network, one for pictures and so on, each in a sandbox. Its own windows are only one of those that can talk to it. We are
another, so nothing of it is built here.

```
byo-browser  <--- socket --->  ladybird-hub  <--->  WebContent, RequestServer, ImageDecoder …
     |                                                   |
  protocol                                         shared memory
     |                                                   |
orchestrator --- +buffer path=/proc/… ---> compositor <--+
```

Ladybird is still an **early version**. Many websites work, some don't, and it has seen less attacks than others.

Everything about the engine itself, such as where it comes from, another version of it, and how all of this works on macOS, is in
[`WEBVIEW.md`](../../services/webview/WEBVIEW.md). `byo-webview` shows websites for other apps with it, as `web-view`, and the browser has
that code in common with it.

## The browser and `web-view`

The browser doesn't use `web-view` itself yet. It starts an engine of its own, with what is in `services/webview` as a library:
messages, frames, keys, questions, downloads and the clipboard are the same code. What is left to move are the pages in its
tabs. For that, `web-view` would need a few things that only the browser may have, so there would have to be a rule for them:

- the profile with people's cookies and logins, instead of one for each app
- the history, with visits and titles, and suggestions of the search engine
- typing a password into a field that is known to be one
- links that open in another tab, but keep where they are from, and its own items in the menu of the right button
- the settings for scripts and pop-up windows

Until then, no other app can get at any of these, as the daemon doesn't have them.

## What is where

| File          | What it does                                                                      |
|---------------|-----------------------------------------------------------------------------------|
| `browser.rs`  | Windows, tabs, and what happens in them                                           |
| `draw.rs`     | What they look like                                                               |
| `phone.rs`    | The address at the bottom on a phone, and what is at the edges for fingers        |
| `swipe.rs`    | Going back and forward with fingers, and pictures of the pages before             |
| `places.rs`   | History, bookmarks and open tabs, in `~/.local/share/byo-os/browser/*.jsonl`       |
| `tab.rs`      | What is known about a page                                                        |

The rest is in [`services/webview`](../../services/webview/WEBVIEW.md#what-is-where).

The engine keeps cookies and what websites store, in `ladybird` next to those files. Private windows have neither.

## Websites as apps

*File › Install as App…* makes an app from the website in front: with a window of its own, without tabs and an address, an icon in the
dock and among all apps, and its shortcuts in the menu of the icon. `byo-web-app` is what runs then, and the pages are in a `web-view`.

The engine doesn't tell us about manifests. So when someone chooses that, and only then, the browser gets the page and its
[manifest](https://www.w3.org/TR/appmanifest/) once more, with `curl` and without cookies. It has to be there, as for downloading the engine.

| In the manifest                                 | What we do with it                                                             |
|-------------------------------------------------|--------------------------------------------------------------------------------|
| `name`, `short_name`                            | The name, which can be changed before installing                               |
| `icons`                                         | The best one. Those that are `maskable` are cut to our shape, small ones are put on a square |
| `start_url`, `scope`, `id`                      | Only on the same website. Without a `scope`, it is the folder of the start page |
| `display`, `display_override`                   | `standalone`, `minimal-ui` (buttons to go back, forward and load again) and `fullscreen`. Everything else is `minimal-ui`, as such a website may have no way back of its own. With `window-controls-overlay`, the page fills the window |
| `theme_color`, `background_color`               | The top of the window, and what is there until the page is. Only as `#rrggbb` and the like. While everything is dark, a light color doesn't count, unless the page says that it is for that: `<meta name="theme-color" media="(prefers-color-scheme: dark)" …>` |
| `shortcuts`                                     | Actions of the app                                                             |
| `file_handlers`                                 | The app can open files of these types. The page gets them in `launchQueue`, to read |
| `protocol_handlers`                             | It can open `web+…` addresses, and `mailto:`, `tel:`, `sms:`, `geo:`, `im:`, `irc:`, `ircs:`, `magnet:`, `matrix:`, `webcal:` and `xmpp:` |
| `share_target`                                  | People can [share](../../services/share/SHARE.md) texts and links with it, and files with `POST` and `multipart/form-data` |

Websites without a manifest work, too. Everything on the same website belongs to the app then, and the icon is that for phones or tabs.

- **The top of the window** is as low as an ordinary title bar if there is only a title. *View › Show Navigation Buttons* adds buttons to go back, forward,
  load again and share, or takes them away. *View › Hide Title Bar* has the page fill the window, with our buttons on top of it. Both work for any app, count more than its
  manifest, and are remembered for each. Only one of them can be on.
- **While something else than the app is shown**, there is always the bar, with these buttons and the address. So it is with the bar for finding text, in windows that
  pages open, and in themes in which all windows have a title bar. How pages get to know what is covered, and how the window is dragged, is in
  [`WEBVIEW.md`](../../services/webview/WEBVIEW.md#pages-below-the-buttons-of-the-window).
- **Links** that lead out of the scope open in the browser. For logging in with another website, there is *Open Here* in
  the bar that appears then, until the app is back at its own pages, or *View › Open Other Websites Here* for good. While something else is
  shown, its address is at the top.
- **Cookies** are the app's own. It doesn't know that you are logged in with the browser, and the browser doesn't know what you do in the app.
- **Removing** it is in its menu, *File › Remove App…*, with or without what it has stored. `byo-web-app --remove <id>` only removes the app.
- What there is of it: `~/.local/share/applications/org.byo.WebApp.<id>.desktop`, `~/.local/share/byo-os/web-apps/<id>/`, and what it has stored in
  `~/.local/share/byo-os/webview/`. Installing it again gets a new icon and so on, but keeps that.

How the pages of an app get what the engine doesn't have, and why that is safe, is in
[`WEBVIEW.md`](../../services/webview/WEBVIEW.md#apps-from-websites). In short:

- **Badges** (`navigator.setAppBadge`) are at the icon in the dock and taskbar, and stay there when the app is closed.
- **Scripts know that they are in an app**, by `matchMedia("(display-mode: standalone)")` and `navigator.standalone`. Style sheets only do if the page fills the window.
- **Files** that someone opens are read by `byo-web-app`, up to 32 MB, and the website gets a copy. So someone has to agree first,
  each time or once for the app. It doesn't hear where they are, and can't change them.
- An app from a website is only used to open something if no other app can, or someone has chosen it in the settings.
- **Changes**: once a day at most, when an app is opened, its manifest is read again, also with `curl` and without cookies. Shortcuts, colors, the
  scope and what it can open are then those of the manifest. A new name or icon has to be agreed to, so that an app can't turn into another one, and a name that
  someone has typed stays. A website that asks to log in for its manifest, or gives the app another `id`, changes nothing.

A website can also offer to be installed (`beforeinstallprompt`). Nothing is shown until it calls `prompt()`, and that only works in the
first five seconds after someone has clicked or typed in the page, once each time, in the tab in front, and not in private windows. Then it is
the same card as from the menu, and the page hears `accepted` or `dismissed`. It doesn't hear whether the app is installed already, or which name it got.
As in other browsers, a page can find out that `beforeinstallprompt` never comes in a private window.

What doesn't work, as the engine has nothing for it, or doesn't tell us:

- **Push messages**, and notifications while the app isn't open.
- **Working without a network** isn't something to rely on. Whether a service worker answers is only up to the engine. We neither start
  one before the app is opened, nor know whether there is one. Nothing is fetched in advance.
- `display-mode: standalone` in **style sheets**, so websites that hide something with that still show it. Only `window-controls-overlay` works there.
- **Saving** a file that was opened with the app. It can only be read, so saving is a download.
- **Badges** from a service worker. So they don't change while the app isn't open.
- `launch_handler`: what is opened always goes to the window that is there. Files with the `launch_type` `multiple-clients` do, too.
- A form with `share_target` can be refused by the website itself, if its `form-action` policy doesn't have its own address.
- `related_applications` and `getInstalledRelatedApps()`.

## How it fits in

- **Keys** go to the page first, and to the menus if it doesn't want them, except for a few like ⌘T, ⌘W and ⌘L that no page can
  keep. With `key-bindings style=mac`, ⌘ does what Control does elsewhere.
- **Text** comes as `textinput` and `composition`, so input methods work. Pages answer `?text-context`, but not for passwords.
- **What is selected** can be looked up, shared, read aloud and rewritten, and the spelling in fields is checked, as in every
  [`web-view`](../../services/webview/WEBVIEW.md#text-in-pages). Private windows have no Writing Tools.
- **Passwords** are those of `byo-passwords`. *Edit › Fill Password…* offers what is saved for the website, and only types into a
  field for passwords of the same website, also if the page has changed in the meantime. Nothing is filled in by itself. The
  engine doesn't say in which frame a field is, though: on a page that shows another website in a frame, such as an ad, look at
  where the focus is first.
- **The clipboard** can only be read by a page if the engine allows it.
- **Downloads** are `task` objects, with a `notification` at the end. The browser stays until they are done.
- **Videos and music** are a `media-player`, and keep the screen on.
- **What the addresses are** that someone types isn't sent to anyone before Enter. Suggestions of the search engine can be turned on
  in the settings.

The settings are in the domain `browser`, and shown with Ctrl+,:

| Key | Default | |
|---|---|---|
| `start` | `new-tab` | what it opens with: `before` is what was open the last time, and `page` the start page, also in new windows |
| `start-page` | | its address. Private windows never open it |
| `tabs-at-the-side` | `false` | |
| `swipe` | `page` | what going back or forward with fingers looks like: the page follows them, or, with `arrow`, an arrow comes from the edge |
| `downloads` | | the folder that is offered for downloads, if it isn't the usual one |
| `search` | `DuckDuckGo` | the search engine, by its name |
| `suggestions` | `false` | whether it gets what one types, to suggest how it goes on |
| `block-pop-ups` | `true` | |
| `scripts` | `true` | |
| `page-controls` | `theme` | whether buttons and fields in pages look like the desktop, or, with `plain`, as the engine draws them |

## Swiping

Two fingers on a touchpad that go to the right go back in the history, and to the left forward. The same goes for a finger on a touchscreen. On a
phone, the finger has to come from the edge (24 px), also if it is the mouse that stands for one, as pages there have a lot that moves to the side.
There is only something at an edge if there is a page to go to.

- **Pages come first.** The engine answers the first step of a gesture with `NothingToScroll` if nothing below the pointer can scroll to that
  side, and the page hasn't taken the event for itself, said so with `overscroll-behavior`, or been made larger with a pinch. Only then it is ours. As
  only the first step gets that answer, we keep fingers to ourselves for the first 3 px, and then send all of it at once. This needs the `phase` of
  `!scroll`, so there is none with a wheel, nor with X11 until it has once said that fingers were gone.
- **Page** (`swipe=page`): the page moves over the one before it, which is at −33 % with a shade over it. Springs and distances are those of a
  `navigation-view` (`byo_kit::slide` and `motion`). If there is nothing to go to, it gives way by up to 48 px.
- **Arrow** (`swipe=arrow`): it is full once letting go would do it. Without a page to go to, there is none.
- **Pictures**: when a page is left, its last frame is kept, at most 1200 px wide, and only in memory: 4 for each tab, and 10 in all. They are found
  by the step of the history that the engine says (`view_history_step_at_delta`). Without one, there is the icon of the website.
- The other page stays as a picture until the engine has drawn it. If the engine doesn't go there within 1.5 s and doesn't load, or the page asks
  something first, the old page comes back.

## Our extension

The engine has an extension of ours, "BYO/OS", in the folder `byo-extension` of the profile. It gives pages a style sheet, so buttons, fields and scroll
bars look like those of the desktop, and lets them [offer to be installed](#websites-as-apps). It isn't in private windows. Websites can find out which theme someone has from
that, see [`WEBVIEW.md`](../../services/webview/WEBVIEW.md#what-websites-can-find-out). Only the page `about:extensions` of the
engine lists it.

## Tabs

They are those of a [`tab-view`](../../services/controls/TABS.md), which has the bar, its keys and menus, the overview, and dragging. The browser says
what they are called, and does what it is told.

- **A tab in another window** has the same page as before. It belongs to the engine, which knows nothing about windows, and all
  that shows it goes along (`move_tab`). Tabs of private windows only get into other private ones.
- **In the overview**, all pages of the window draw themselves, as if they were in front. Those that aren't loaded yet, such as after
  opening what was there the last time, only have an icon. Otherwise, pages that nobody sees rest, and keep their last picture.
- **Pinned tabs** are kept for the next time. ⌘W goes from them to the others instead of closing them.
- What there is only once in a window, such as the bar for finding something, is in the tab that is shown, and goes from one to the other
  (`place` in `draw.rs`).

## What is missing

Extensions of others, passkeys, printing, picture-in-picture, translation, asking for the location,
and dropping files on them.
