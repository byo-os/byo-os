# Websites in apps

`byo-webview` shows websites and other pages for any app, as `web-view`. It draws them with the engine of
[Ladybird](https://ladybird.org), which it talks to over a socket, or Mach ports on macOS. Ladybird is a separate download, and
still an **early version**: many websites work, some don't.

```
+web-view page url="https://example.org/" class="flex-1" events="state,link"
```

```
app  --- +web-view --->  byo-webview  <--- socket --->  ladybird-hub  <--->  WebContent, RequestServer …
                              |                                                   |
                      +buffer path=/proc/… ------> compositor <---- shared memory +
```

On phones, where no app may have an engine of its own, the platform shows the pages: WebKit on iOS, and WebView on Android (`hosted.rs`, and “Websites” in
[`WIDGETS.md`](../../platforms/WIDGETS.md#websites)). Of what is below, there are `url`, `html`, `untrusted`, `remote-content`, `private` and `scope`, the events `!state`, `!link`, `!blocked`
and `!close`, and the messages `.load`, `.reload`, `.again`, `.stop`, `.back`, `.forward` and `.close`.

What is inside of the `web-view` is shown until there is something of the page to see. So an app can put its background or a
`progress-bar` there.

## Props

| Prop             | Meaning                                                                                        |
|------------------|------------------------------------------------------------------------------------------------|
| `url`            | `http:`, `https:`, `about:` or `data:`. Files aren't opened, as an app may not be allowed to read them |
| `html`           | A page [of the app itself](#pages-of-an-app), instead of a `url`                               |
| `untrusted`      | A flag: the `html` is [from someone else](#documents-of-others)                                |
| `remote-content` | A flag for those: pictures of websites are loaded                                              |
| `private`        | A flag: nothing that the page stores is kept                                                   |
| `scope`          | An address. Pages that don't begin with it aren't opened here, but told with `!link`           |
| `app-scope`      | An address: the view is an [installed app](#apps-from-websites), and pages that begin with this belong to it |
| `display`        | With `app-scope`: what such pages hear for `display-mode`, `standalone`, `minimal-ui` or `fullscreen` |
| `title-bar`      | With `app-scope`: `height left right` in pixels, if the page is [below the buttons of its window](#pages-below-the-buttons-of-the-window). The height is 64 at most |
| `page`           | A number from `!window`, instead of a `url`: the page that another one has opened              |
| `hidden`         | A flag: nobody sees it now. The page is told, and draws nothing                                |
| `fullscreen`     | A flag: it fills the screen. Escape leaves that                                                |
| `window`         | The `app-window` that file dialogs belong to                                                   |
| `app-name`, `app-id` | What notifications, downloads and players say whose they are                               |
| `own-keys`       | Keys that the page doesn't get, such as `"Ctrl+W F11"`                                         |
| `events`         | Which of the events below the app wants to have                                                |
| `class`, `width`, `height`, `order` | As for a `view`                                                             |

If `url` or `html` changes, the other page is loaded. Other props can change without that, except for `private`, `untrusted` and
`remote-content`, which begin anew.

## Events

They only come if they are in `events`, except for `!close`.

| Event         | Props                                | Meaning                                                              |
|---------------|--------------------------------------|----------------------------------------------------------------------|
| `!state`      | `url`, `title`, `zoom`, `error`, flags `loading`, `back`, `forward`, `muted`, `audible` | All that is known, each time that something is different. `error` is `no-engine`, `failed` or `crashed` |
| `!icon`       | `data`                               | The icon of the website, a PNG file in base64, or empty              |
| `!link`       | `url`, `reason`, `seat`              | A link that isn't opened here. `reason` is `scope`, `window` (it wants a new one, and the app doesn't have `window` in `events`), `menu` (someone has chosen that) or `document` |
| `!window`     | `page`, `url`, `width`, `height`, flag `popup` | The page has opened another one. A `web-view` with that `page` shows it. If there is none after 10 seconds, it ends |
| `!blocked`    | `pictures`                           | How many pictures of websites were left out of a document            |
| `!hover`      | `url`                                | Where the link goes that the pointer is over. Without it, there is none |
| `!found`      | `at`, `total`                        | For `.find`. `at` begins with 0                                      |
| `!scroll`     | `scroll-x`, `scroll-y`, `width`, `height`, `content-width`, `content-height` | How far the page is scrolled, in pixels of the view |
| `!fullscreen` | flag `on`                            | The page wants to fill the screen, or not any more                   |
| `!badge`      | `count`, or a flag `dot`             | With `app-scope`: the page wants this at the icon. Without either, it wants nothing there |
| `!raise`      |                                      | Someone wants to see it, by its notification for example             |
| `!key`        | as `keydown`                         | A key that the page did nothing with, so it can be a shortcut of the app |
| `!asks`       |                                      | The page asks whether to leave it, or someone has chosen to stay. So it isn't stuck if `!close` doesn't come |
| `!close`      |                                      | The page can go away now: it has closed itself, or agrees to `.close` |

## Messages

`.load url=…`, `.reload` (`all` without the cache), `.stop`, `.back`, `.forward`, `.zoom by=in` (or `out`, `none`), `.find text=…`, `.next`,
`.previous`, `.find-end`, `.undo`, `.redo`, `.cut`, `.copy`, `.paste` (`plain`), `.select`, `.mute`, `.download url=…`, `.focus seat=…`,
`.again` (after an `error`), `.scroll-to` (`x` and `y` as in `!scroll`, or `to=<id of an element>`) and `.close`, which asks the page first, as someone may have typed something there.

`?forget` deletes everything that the pages of this app have stored. The views are empty after that, until there is a `.load`.
If nothing of it can be deleted now, the answer has an `error`.

`?launch` is for views with `app-scope`: the page at `url` gets files, or a form that is filled in. If it isn't there, it is loaded.

```
?launch 3 page url="https://a.org/open" path=/proc/123/fd/7 about="{\"files\":[{\"name\":\"a.txt\",\"type\":\"text/plain\",\"size\":12}]}"
```

What is in the files is in the memory at `path`, one after the other, up to 32 MB. The app has read them, and doesn't say where they are:
we may be able to read more than it. It can let go of the memory after the answer. With `post` in `about`, an address, the page
sends `fields` (a list of names and values) and the files (each has its `field`) there, as a form. Everything has to be within `app-scope`.

`.scroll-to` right after another `html` waits for that page. It does nothing where [our script](#what-is-on-top-of-a-page) isn't.

There is no message to run scripts in a page: the engine has none that says what comes out of it.

## What it does by itself

- Questions of pages, such as `confirm()`, names and passwords for a website, and whether it may use the camera, are cards in
  front of the page. Only this view waits for them.
- What the menu [Edit](../DESKTOP.md#edit-and-window) does while a page has the focus. The engine doesn't say whether something is selected,
  so Copy and so on can always be chosen.
- What can be done [with the text](#text-in-pages) of a page.
- Menus of the right button and of a `select`, dialogs for files, and the clipboard.
- Downloads are `task` objects, notifications are `notification`, and what plays is a `media-player`.
- Input methods. Those don't see what is typed into fields for passwords.
- If there is no engine, it says so, and offers to [download it](../COMPONENTS.md), also as a `task` that can be stopped. If the engine crashes, the pages are loaded again, unless that
  happens three times in a minute.
- If the daemon itself crashes, views with a `url` go on at the address where they were. What was typed is lost, and private views
  begin anew.

## Who knows what

An app only sees and controls its own views, as with all objects. Each has an engine of its own, with its own processes and its
own folder, so there is nothing that they could share by mistake:

| Views                    | Where their engine stores things                                      |
|--------------------------|------------------------------------------------------------------------|
| of an app                | `~/.local/share/byo-os/webview/<name of its process>`                  |
| with `private`           | a folder for a while, `0700`, in `$XDG_RUNTIME_DIR` if there is one    |
| with `untrusted`         | the same, apart from the other private ones                            |

- Views of one app share their engine, so the second one opens faster. It ends 20 seconds after the last view.
- The name is that of the process, such as `app-org_example_Mail`. The same program has another name if it is started from a
  terminal, or a second time at once, and then it has other cookies, too. Those called `attached-…` keep nothing.
- What people do in the browser is only known to the [browser](../../apps/browser/BROWSER.md). No app can ask for its cookies.
- An app can read everything that happens in its views, as it has made them: don't type passwords of others into an app that you
  don't trust. That is so everywhere, which is why logging in should happen in the browser.

## Pages of an app

With `html`, an app shows something that it has written itself, as [Help](../../apps/help/HELP-APP.md) does. Nothing in there may come from others
without being escaped, or else it has to be `untrusted`. A `Content-Security-Policy` in a `<meta>` is a good idea.

- Each such page comes from a host of its own that there never is (`<random>.invalid`), so it can't get at what other pages have stored, or keep something
  itself. The engine needs that host to run our script there. The address is `about:srcdoc`.
- Links for the app are `byo-link:` and the address, with everything but letters and digits as `%20` and so on (`byo_kit::uri::encode`). They come as `!link`
  with `reason=document`. The app has to check where they go.

## Text in pages

`words.rs` does this, here and in the browser. What it shares with the text daemon is in `libs/kit`: `text_tools.rs` has the items and what
they send, and `spelling.rs` the dictionaries.

| In the menu of the right button | What for                                    | Who does it                                         |
|---------------------------------|---------------------------------------------|-----------------------------------------------------|
| Guesses, Learn and Ignore Spelling | a word in a field that is wrong          | the engine asks us, with the settings of the text daemon |
| Look Up “…”                     | what is selected, also with ⌃⌘D             | [`byo-dictionary`](../dictionary/DICTIONARY.md)     |
| Search the Web for “…”          | what is selected                            | the browser, with its search engine; not for private views |
| Share…                          | what is selected                            | [`byo-share`](../share/SHARE.md)                    |
| Writing Tools                   | what is selected, or all of a field; other text can only be summarized and translated | [`byo-assistant`](../assistant/ASSISTANT.md#writing-tools) |
| Speak Selection                 | what is selected, or else all of the page   | [`byo-speech`](../speech/SPEECH.md)                 |
| Start Dictation                 | fields                                      | [`byo-dictation`](../dictation/DICTATION.md)        |

- **A page can't start any of it.** The engine only says what is selected if it is asked, which is once someone has chosen something in one of
  our menus, and each answer counts once. That is so for an `untrusted` document, too.
- **Writing Tools aren't offered** in private views and fields for passwords. Before a text is sent, and before a new one is
  put in, that is checked again, as someone may be in another field by then. The engine doesn't tell what is in a field for passwords either.
- **A new text** is put in as if someone had typed it, so it can be undone, and the page gets `input`. That only happens if the old one
  is still selected. Otherwise, an alert offers to copy it.
- The word that is read isn't marked in the page. That would need a script of ours in each page, which websites could notice.

`?text-context` also says what is `selected`. If nothing can be typed there, there is `error=read-only` as well, so input methods leave it alone,
but dictionaries can use it.

## What is on a page

A page is a picture for everyone else. Its view has the flag `page-contents`, and says what is on it if it is asked, also in the browser:

```
?page-contents 0 webview:page-1
.page-contents 0 nodes='[{"id":5,"level":0,"role":"link","name":"More","url":"https://…","state":"focused"}]'
?page-contents 1 webview:page-1 node=5 reveal
.page-contents 1 x=10.0 y=250.0 width=80.0 height=20.0
```

The first is a list in JSON from what the engine has for screen readers, without what is in fields for passwords. With `more`, there is more than fits. The second says where one thing is, in
pixels of the view, and scrolls to it before with `reveal`. Only programs with the profile `computer-use` may ask, such as the tools for agents. All of it is from the
website, so it is only data. [`contents.rs`](src/contents.rs) reads it, with the layout in `engine/tree.schema`, which has to be looked at for each new version of the engine.

## Documents of others

Mail and the like comes from people who may want something bad. With `untrusted`, a page has no scripts, no network, and can't lead
anywhere:

```
+web-view mail untrusted html="…" events="link,blocked"
```

`!blocked pictures=3` says that there were pictures of websites, which tell the sender that someone has read it. If the reader wants
to see them, set `remote-content`.

Each of these is enforced by someone else, and some by several, in case one of them is wrong:

|                              | Our filter (`html.rs`) | The engine                                  | The system         |
|------------------------------|------------------------|---------------------------------------------|--------------------|
| No scripts                   | leaves them out        | they are turned off; the page forbids them (CSP) |               |
| No forms, frames, plugins    | leaves them out        | the page forbids them (CSP)                 |                    |
| No network                   | leaves out all addresses that would be loaded, also in styles | the page forbids it (CSP) | Linux: the engine is in a namespace without a network |
| No navigation                | leaves out `meta refresh`, and links have an address that only we know | is stopped when it says that one begins | |
| Links are told               | see above              | asks us whether another app should open it   |                    |
| Nothing is stored            |                        | the views are private                       | the folder is deleted |
| No pasting, downloads, questions, dialogs | | it asks us for each, and we say no         |                    |

What this doesn't do:

- **On macOS**, and on Linux where people may not make namespaces (some distributions forbid that, and so does Docker), nothing but the
  filter and the engine keep a document from the network. The log says so at the start.
- **With `remote-content`**, there is a network. Then the filter and the engine only let pictures through, and those can be from
  anywhere that is encrypted. Whoever has sent them learns when they were seen, and from which address.
- **An error in the engine** could still be used by a document that is made for that, as it reads the HTML, the styles and the pictures. Each page
  is in a sandbox of Ladybird, but we don't add another one around it, besides that for the network.
- A document can look like anything, also like a card of ours. It can't do anything with what is typed there, as there are no forms or scripts.
- The engine doesn't let us say "never go anywhere": we stop a page once it says that it begins to load. That is why the links are
  replaced before.

Links only work this way if the engine asks us about an address that it doesn't know while scripts are off. Its source
code says that it does. It is one of the first things to check with a new version of it.

## The engine

It is a release of Ladybird as it is, with a checksum that is in `engine/fetch.sh`, which the daemon and the browser run if someone
wants that. They look for it in

1. `$BYO_LADYBIRD`
2. `~/.local/share/byo/ladybird-<version>`
3. `/usr/lib/byo/ladybird-<version>` and `/usr/local/lib/byo/ladybird-<version>`
4. `/opt/ladybird`, where its own packages are, or `/Applications` on macOS

and only take the version that they know, as the messages change with each.

In these folders, the hub is `libexec/ladybird-hub`, or `Ladybird.app/Contents/MacOS/ladybird-hub` on macOS.

### Getting it on a Mac

```
sh services/webview/engine/fetch.sh
```

It needs Apple silicon and macOS 14.4 or newer, but nothing from Homebrew, and nothing is built. The script downloads the
disk image of Ladybird's own release (84 MB), and copies `Ladybird.app` out of it (250 MB) to
`~/.local/share/byo/ladybird-<version>`. If you have the same version in `/Applications`, that is used, but it updates itself
if you let it, and then another version is there that we can't talk to.

To build it instead, for example to look for an error in it, get the source archive of the same version from
[releases.json](https://download.ladybird.org/releases.json), and follow its `Documentation/BuildInstructionsLadybird.md`. That
takes long and needs Xcode 26. Then set `BYO_LADYBIRD` to `Build/release/bin` in it, where `Ladybird.app` is.

### Another version

The messages are in `engine/<version>.schema`, made from the sources of Ladybird:

```
python3 -I services/webview/engine/schema.py <sources of Ladybird> <version> > services/webview/engine/<version>.schema
```

Then change the version in `src/hub.rs` and `engine/fetch.sh`, with the checksums for Linux and macOS from
[releases.json](https://download.ladybird.org/releases.json), and run the tests: they check that all messages that we use are
still there and have the same fields.

### On macOS

The messages are the same, but nearly everything around them is not. All of that is in `src/platform/`.

- **The connection** isn't a socket. Ladybird's processes only talk over Mach ports there, and there is no option for something
  else. We register a name (`bootstrap_register`), start the hub with `--ui-mach-server=<name>`, and it asks there for its two
  ports. Only the process that we have started gets them. Each message is a Mach message then, with files as "file ports".
  Once nobody has a right to send any more, the other side has ended, and the kernel says so.
- **Pages** are drawn into an `IOSurface`, also with `--force-cpu-painting`. The message only has a port for it, and nothing that
  has a name, so the compositor can't open it. We copy what is new in it to shared memory with a name (`byo::memory::Shared`) for
  each frame. There is one copy for each surface, and the engine gets a surface back when the compositor has read its copy.
- **Icons and mouse pointers** are in POSIX shared memory without a name, which can be mapped, but not read like a file. They
  are copied, too.
- **Keys**: the engine expects those of a Mac there, so ⌘ stays ⌘. With `style=pc`, Control becomes ⌘ for it instead.

`src/platform/message.rs` has the layout of the messages, and is also tested on Linux. If a page stays white, look at what the
daemon or the browser writes to stderr: "the hub: …" is about the connection, "a picture can't be shared" about the copies.

## Fingers

- A `!pinch`, also of a wheel with Ctrl or ⌘, goes to the engine. If the page doesn't want it, such as for a map of its own, the engine
  makes everything up to five times larger around the fingers, as Safari does. That isn't the `zoom` of `!state`, which lays out the page
  again. The engine has nothing for a double tap with two fingers.
- The engine itself does the bounce at the ends of a page, and of what scrolls in it, so it also works for websites that are fixed to the
  window. It needs the `phase` of `!scroll` for that, so there is none with a wheel, nor with X11. With `overscroll` as `off` or
  `glow` in the domain `appearance`, or with reduced motion, the engine doesn't get to know the phase, and stops at the ends. With `stretch`, it bounces:
  it can't do anything else, and doesn't say how far a page was pulled, so we can't draw it either.
- Where the system has no momentum of its own, which is everywhere but on a Mac, the engine goes on by itself after the fingers. There, it
  doesn't hear of `phase=momentum`, unless it doesn't know of fingers at all, as above.
- The engine only knows a mouse. What a finger does on the screen, and the mouse on a [phone](../PHONES.md) (`device` in `?expand`), is made into one in `fingers.rs`, also for the browser:
  - Moving it scrolls, as the page has `touch-action=scroll`. The page hears nothing else of that finger, so it can't drag anything itself yet.
  - A short press is told once the finger is gone: `MouseDown` and `MouseUp` at once.
  - Holding it is the right button. On text, it selects the word, with [grips](#what-is-on-top-of-a-page). On a link, a picture and so on, or where there is
    nothing, there is the menu.
  - Where our script isn't, the engine selects the word. If the menu would be about text, it waits until the finger is gone, and whoever moves on selects
    more words.

## What is on top of a page

The engine has no grips, no magnifying glass and no scroll bars like ours, and doesn't say where the caret is or how long a page is. So `sight.js` in our
[extension](#buttons-fields-and-scroll-bars-in-pages) measures that next to each page, and `over.rs` draws it with the same views as everything else. Nothing is
put into the page.

```
sight.js  -- how far, where the selection is --->  relay.js -- engine -- socket --->  over.rs  --->  scrollbar, grips, bar
          <--- scroll there, select from here to there ---
```

### Text and fingers

It works as in a [`text-field`](../../system/compositor/INPUT.md#text-fields-and-fingers), with the same views from `byo_kit::grips`:

- Holding a word selects it, and moving on selects more words. Two taps select a word, as the page sees them, too; three a sentence and four a paragraph.
- Each end has a line with a dot, which moves it, with the magnifying glass above, which shows a part of the picture of the page. They can change sides. The
  line is ours here, as the engine draws none.
- In a field, a tap puts the caret somewhere, and the caret itself can be dragged. A tap on it is also one for the page, and brings the bar.
- The bar has Cut, Copy, Paste, Select All and Deselect, as far as they make sense, and a button for the [menu](#text-in-pages) with everything else. What
  doesn't fit on a narrow screen is only there.
- All of it goes as soon as someone uses a mouse or a keyboard, or the page is another one.

### Scroll bars

The bar of the page itself is a [`scrollbar`](../controls/CONTROLS.md#scroll-bars-by-themselves) of the controls daemon, so it looks and works as in all windows. If it is always there, the page is
narrower. At the left, it is on top of the page, as the page would move otherwise.

- `bars.css` takes the bar of the engine away, for the user as with our other sheet. The engine only looks at that when a page begins. So the **first page
  of all in a new profile** keeps the bar of the engine until it is loaded again, as the extension isn't known before. `sight.js` says so, and we draw none.
- A page that hides its bar itself has ours, as we can't tell the two apart.

### What it can't do

- **Private windows and untrusted documents** have no extension, so they have the bar of the engine, and no grips.
- **Frames**, such as an editor in another website, and **shadow trees that are closed** aren't measured. What scrolls in a page keeps the bar of the engine.
- Only one finger moves a grip at a time. Grips are cut off at the edge of the page.
- What a page draws by itself in a `canvas` isn't text for anyone.

What the script says are only numbers and flags. It runs apart from the scripts of the page, but measures what the page has made, so a page can have the grips anywhere
within itself. It can't put them elsewhere, or learn that they are there, except by the selection changing, as with a mouse.

## Buttons, fields and scroll bars in pages

They look like ours, in the colors and with the edges of the theme, unless a page has its own idea. `style.rs` makes a style sheet from
the `theme` and `skin` objects, and the engine gets it from a small extension of ours (`extension/`), which has no buttons. Apart
from this, it only does what is in [Apps from websites](#apps-from-websites). It is written into the folder of the profile, next to the sheet, and loaded with `--load-extension`. All frames of a page
get the sheet before anything is drawn. If the theme changes, open pages get the new one at once.

- It is a sheet of the *user*: the rules of the engine count less, and all that a page says counts more. There is no `!important`.
- **Untrusted documents and private pages never get it**, as the extension isn't in their engine, or not allowed in private windows.
- With `page-controls=plain` in the domain `browser`, all pages have the look of the engine.
- The extension costs one more process for each engine.

`tests/controls.html` has all controls in all states, and what happens if pages style them in part. Open it in the browser.

### What we can't change

- **Checkboxes and radio buttons** have the shape and white or dark background of the engine. Only the color is ours (`accent-color`). There is no way to
  get at the mark in them, and taking the whole look away would leave pages that have rules for all of `input` without a mark.
- **The fill of a slider** gets its color from the engine itself, so we only turn its hue. With hard edges, there is none.
- **The arrow of a menu** and the fields of a date are the engine's.
- **Scroll bars of what scrolls in a page** always lie on top of it, and only their colors and whether they are always there can be
  chosen (`scroll-bars` in the domain `appearance`). They have no arrows or edges. That of the page itself is [ours](#scroll-bars).
- `ButtonFace`, `AccentColor` and other colors with names are the same for everyone in this version of the engine.

### Pages that style only a part

| What they have | What it looks like |
|---|---|
| only `color` | ours, with their color |
| `background` or `background-color` | theirs, with our border and corners. The inner lines of hard edges stay if it is only the color |
| `border: 0` or a thin border | theirs, without the inner lines |
| `border-radius` | ours, with their corners. Inner lines stay straight |
| a fixed height | as before, as our sheet has the same sizes |
| `appearance: none` alone | ours, with the whole width of the border, and a menu without an arrow. With hard edges, the box for it stays |
| `outline: none` | no ring, as they said |
| `font` | theirs |

### What websites can find out

A script can ask what a button looks like. So it gets to know the colors, corners and font of the theme, the accent color, and whether the
scroll bars have colors. It can also see that the page has no bar of its own (`scrollbar-width`), and so that it is in BYO/OS. Few people have the same accent and theme, so it helps to recognize someone without cookies. Without our sheet,
they only know dark or light. `plain` takes it all back, and gives the page the bar of the engine. Whether ours is always there can be guessed from the width.

## Apps from websites

Websites that are installed as apps expect some things of a browser that the engine doesn't have. The same extension adds them, for views
with `app-scope`, and the offer to install a website for [`byo-browser`](../../apps/browser/BROWSER.md#websites-as-apps):

| File                    | Where it runs            | What it does                                                     |
|-------------------------|--------------------------|------------------------------------------------------------------|
| `app.js`                | in the page, before it   | `setAppBadge`, `clearAppBadge`, `matchMedia` for `display-mode`, `navigator.standalone`, `launchQueue` |
| `offer.js`              | the same, in the browser | `beforeinstallprompt`, `appinstalled`                            |
| `titlebar.js`           | in the page, after `app.js` | `navigator.windowControlsOverlay`, `titlebar-area-…` in style sheets, and where the window can be dragged |
| `bridge.js`             | next to the page         | Passes on what is known, and nothing else, at most four of a kind per second |
| `sight.js`              | next to every page       | Measures [what is drawn on top](#what-is-on-top-of-a-page)        |
| `relay.js`              | in the extension         | Adds which view, frame and address it is from, as the engine says |

```
page -- app.js -- bridge.js -- relay.js -- engine -- a second byo-webview -- socket -- byo-webview
```

The engine has no message for this, but extensions can start a program that is described in a file (*native messaging*), and talk to its
stdin and stdout. That program is `byo-webview` or `byo-browser` again (`bridge::relay`), and only copies between the engine and a
socket. So nothing listens at a port. The socket is in a new folder that only this user can open, and its path is in the environment of
the engine that we have started. The description, `org.byo.webapps.json`, has to be where Ladybird looks for it:
`~/.config/Ladybird/NativeMessagingHosts`, or `~/Library/Application Support/Ladybird/NativeMessagingHosts` on macOS. For a
Ladybird that someone has installed, it does nothing.

### Pages below the buttons of the window

With `title-bar`, a page fills its window, and the buttons of the window are on top of it (*window controls overlay*). The buttons are
those of the [window daemon](../windows/WINDOWS.md) as always, so the page neither draws nor covers them. What an app like `byo-web-app` has to do:
`decorations=overlay`, and `title-bar` from the `safe-area` and `safe-corners` of `!configure`.

The engine knows nothing of this, so `titlebar.js` adds it:

- `navigator.windowControlsOverlay` with `visible`, `getTitlebarAreaRect()` and `geometrychange`, and `matchMedia("(display-mode: window-controls-overlay)")`.
- `env(titlebar-area-x)`, `-y`, `-width` and `-height`. The engine keeps names that it doesn't know, so the script makes `var(--titlebar-area-x)` of
  them, right in the rules. Fallbacks work as usual. It does the same for `@media (display-mode: …)` while the page is below the buttons.
- `app-region: drag` and `no-drag`, also with `-webkit-`. The engine drops these when it reads a sheet, so they are taken from its text.

What it can't do:

- Sheets from **another website** can only be read if that allows it (CORS), and `app-region` in them is never found. `env()` in a `style` attribute and in shadow trees isn't replaced either. Pages can
  use `--titlebar-area-x` and so on, which are always there, and `--app-region: drag`, which counts everywhere.
- Rules are replaced once the sheet is there, so the first picture of a page can still be without them.

**Dragging the window.** The page says where, as numbers. If it has something with `app-region: drag`, only that is meant. Otherwise it is all
of the strip where nothing takes clicks: no link, button, field, `canvas`, something with a `tabindex` or `role`, or with another pointer than the arrow. Something
that only has a listener looks like nothing, so it needs `app-region: no-drag`. If less than 40 px are left, or the page says nothing, the upper 8 px
move the window. The view then doesn't take what is pressed there, so the window daemon does what it does for any toolbar: it moves the window, a
double click makes it larger, and the right button opens its menu.

### What a hostile page could do

It can say anything, and change all that `app.js` has added, as that is in the page. So nothing that it says is trusted:

- Which view a message is from, its address, and whether it is the page at the top are what the *engine* says, which knows it without asking the process of the page.
  We look for our own view with that number, and compare the address with the `app-scope`. A page can't speak for another view or website.
- What it can say is one of four things: a number, a dot, that it wants to be installed, or at most 16 places to drag its window by. Everything else is thrown away. No words of a page
  get anywhere, so nothing has to be escaped.
- Messages are 4 kB at most, and 10 per second for each view. What is more is lost.

- Places to drag only count in the strip of `title-bar`, and only for its own window. The corners with the buttons always belong to the window, whatever the page says,
  and so does the upper edge if it leaves nothing else.
- A page can draw a title of its own below the buttons, as it can anywhere else in its window. So `byo-web-app` only leaves out the bar for pages in the scope
  of the app: at all others, there is a bar with the address. The name of the app is still in the menu bar, the dock and the switcher, and a website can't change it
  without asking.

So the most that a hostile app can do is to show a wrong number at its own icon, or to make its own window hard to move, and the most for a website in the browser is to have the card *Install as
App* appear once after each click on the page, which it could only do by drawing something of its own before.
Files only get to pages of the app, only when someone opens or shares them with it. After that, the website has them, and can send them anywhere.

Nothing of this is in `untrusted` documents, `private` views, pages in frames, or views of other apps: their engines don't get these scripts. The
engine of each app has its own profile, so an app knows nothing about the browser or other apps. If a process that draws pages is
taken over by someone, it can pretend to be another page of the same app, which has the same rights.

### What the engine can't do

Looked up in the sources of 2026.52.0:

- **`display-mode` in style sheets** is always `browser`, unless the page is [below the buttons](#pages-below-the-buttons-of-the-window): it is a fixed word in `Libraries/LibWeb/Rust/src/css/media_features.rs`, and
  nothing sets it. Only scripts hear something else, from our `matchMedia`. It doesn't change in full screen, either.
- **Handles of files that can be written, or kept**: the engine only has those for its own storage of a website. One of these would look as if it could
  be saved, and lose everything. So ours are objects of our own that can only be read: `createWritable()` fails with `NotAllowedError`,
  and they can't be put into IndexedDB. `instanceof FileSystemFileHandle` is `false`.
- **Workers** don't get scripts of extensions, so badges only work in pages, and not from a service worker.
- **`registerProtocolHandler`** is a comment in `Libraries/LibWeb/HTML/Navigator.idl`. Only the manifest counts.
- **Push messages** and starting a service worker without a page: no message for it.

## What is where

| File           | What it does                                                                     |
|----------------|----------------------------------------------------------------------------------|
| `webviews.rs`  | All views, their engines, and what happens between the two                       |
| `view.rs`      | What an app wants of one, and what it looks like                                 |
| `place.rs`     | Whose pages share an engine, and where that stores things                        |
| `html.rs`      | Takes everything out of a document that it shouldn't have                        |
| `url.rs`       | Addresses, and whether one is within another                                     |
| `wire.rs`      | Reads and writes messages of the engine, as the schema says                      |
| `hub.rs`       | Starts the engine, and talks to it                                               |
| `platform.rs`  | What depends on the system, with a file for each in `platform/`                  |
| `frames.rs`    | Turns the memory that pages are drawn to into `buffer` objects                   |
| `keys.rs`      | Keys, pointers and wheels, as the engine wants them                              |
| `theme.rs`, `style.rs` | What the desktop looks like, and the style sheet for that                 |
| `extension.rs` | Writes our extension, which gives pages the sheet, and apps what they expect     |
| `bridge.rs`    | What pages of installed apps say to us, and we to them                           |
| `launch.rs`    | Files and forms for such pages                                                   |
| `words.rs`     | What can be done with the text of a page, and its spelling                       |
| `over.rs`, `sight.rs` | Scroll bars, grips and so on, and what is measured for them               |
| `asks.rs`, `cards.rs` | What pages ask for, such as `confirm()` and the camera, and how that looks |
| `exchange.rs`, `downloads.rs` | The clipboard, files and downloads                                |

The browser uses all but the first three and `launch.rs` as a library.

## What is missing

Scripts of apps in pages, printing, passkeys, picture-in-picture, asking for the location, dropping files on pages, and saved
passwords, which only the browser has. Notifications only come while the page is open.
