# byo-accessibility

Other ways to use this computer: a screen reader, zoom and filters, Sticky Keys and Slow Keys, Voice Control, Switch Control, a pointer that follows
the head, and a few things that make it calmer. One program does all of it, as most parts need the same: what is on the screen, where, and a way to press
it. While nothing is turned on, it only has its settings and shortcuts, and watches nothing.

It is an ordinary client with the profile `accessibility`. What only the compositor can do is in
[its `ACCESSIBILITY.md`](../../system/compositor/ACCESSIBILITY.md), and all that can be computed without any devices in
[`byo-access`](../../libs/access/ACCESS.md). For people, it is explained in [the help](../../apps/help/pages/accessibility.md).

| Module | |
|---|---|
| `hub` | What everyone needs: settings, all objects that one sees, windows, and pressing something by its ID |
| `outline` | What is in a window as a list of elements, from `role`, `aria-…`, texts, or what a website has |
| `reader`, `say` | The screen reader, and how it says things |
| `voice` | Voice Control |
| `scanning`, `dwell` | Switch Control and Dwell Control |
| `head` | The pointer that follows the head or the eyes |
| `hover` | Large text and colors below the pointer, and what is typed |
| `look` | Zoom, filters, keys and the pointer, which are only objects for the compositor |
| `focus`, `cues` | Focus mode and Single App Mode, and dots that move with a car |
| `bus` | What is in windows of Wayland and X11 apps |
| `draw` | Frames, numbers and labels on top of everything |

## Settings

They are in the domain `accessibility`, see [`settings.rs`](src/settings.rs). What is off by default stays off until someone turns it on. The phobias are `phobias` in
`appearance`, as the compositor and apps follow that, not this program.

`ALL` in `settings.rs` has to fit `known.rs` of `byo-config-editor`, `KEYS` of `byo-preferences` and `classes.rs` of `byo-together`.

## The screen reader

It reads the front window, or what pops up in front of that, as a list of elements in the order that they are in. It follows the focus, and says what changes:
another window, alerts (`role=alert`, `aria-live`), notifications, and what is chosen in a menu or list, which says so with `aria-current` or `aria-selected`.

What people who use one need most was asked in the surveys of WebAIM ([10](https://webaim.org/projects/screenreadersurvey10/),
[11](https://webaim.org/projects/screenreadersurvey11/)): most of them move by headings (68%), then look for a word (13%), and read on. So that is the order of the rotor, and
the levels of headings have keys. The surveys say nothing about the rate, how much is said, or gestures. The defaults for those are ours: 1.25 times as
fast as others hear it, with roles, states and positions, but no hints.

- Keys are those of NVDA and JAWS where these agree (Caps Lock or Insert as the modifier, H, K, B, E, 1 to 6), and otherwise near to VoiceOver. Single letters
  only count on websites, where nobody types.
- Gestures are those of VoiceOver and TalkBack: drag to hear what is below a finger, swipe to go on, double-tap to press, turn two fingers for the rotor.
- Going into a group and out of it is always possible. With `reader-navigation=groups`, one has to, as in VoiceOver on a Mac.
- Text goes through `byo_access::speech`, which makes letters, emoji and drawings of social media bearable, and is divided by language, so that each gets
  a voice for it.
- What someone types into a password field is never read.

`byo-speech` speaks. It needs a voice, see [`SPEECH.md`](../speech/SPEECH.md).

### Images without a description

They are “image without a description”. Nothing is sent by itself: with V and the modifier, or a double tap with four fingers, the reader asks `byo-assistant` with
[`?describe`](../assistant/ASSISTANT.md#descriptions-of-images). That has someone agree first if the image leaves the computer, and takes the picture itself, so this program never has one. On websites, where
images aren't objects, it says where the image is in the page. What comes back is read as “Generated description”, as it can be wrong.

### For apps

Nothing has to be done for texts and the controls of the daemons. Otherwise:

- What can be pressed and isn't a control needs `role=button` (or another one) and, without a text in it, an `aria-label`.
- A picture that says something needs `role=img` and `aria-label`.
- A heading is a `text` with `role=heading` and `aria-level`.
- News that nobody asked for need `role=alert` or `aria-live=polite`.
- What is chosen in a list or menu that has the focus as a whole says `aria-selected` or `aria-current`.
- What is only there for the eye is `aria-hidden=true`.

## While the screen is locked

Then there is only the lock: the reader reads what is in it, and nothing of windows, menus and notifications behind it, and Voice Control does nothing. `?places` of the
compositor only has what is in the lock, too. Keys, zoom and filters work as always. What goes into password fields is unknown to us everywhere, as the compositor only says `secret`.

The login screen doesn't have this program yet.

## Websites, and apps of other desktops

What is on a website is asked for with `?page-contents`, as agents do, see [`BROWSER.md`](../../apps/browser/BROWSER.md).

Windows of Wayland and X11 apps are only pictures for us. Their toolkits say what is in them on a D-Bus of its own, AT-SPI. GTK, Qt, Firefox, Chromium and Electron have
that, but only start it once `org.a11y.Status.IsEnabled` is true, which `bus.rs` sets while it is needed. The right app is found by the process of
its `window-info`. X11 apps with other toolkits, and programs in Wine, can't say anything.

To try it, start a GTK app from a terminal on the desktop, which needs the package `at-spi2-core`. Places there are relative to the window, as Wayland apps don't know where they are. The window is read anew while it is in front, as its signals aren't used yet. It reads 1500 things
at most.

## Voice Control

`byo-dictation` listens for a `voice-listener`, and says `!heard` with what it has understood. That is a command, the name of something that one sees, an item
of a menu or of `commands` (as in the command palette), or else text for the field that has the focus. Names don't have to be complete or exact. If several fit, all of
them get numbers. Speech recognition has to be set up first, see [`DICTATION.md`](../dictation/DICTATION.md).

## Live Captions

With `live-captions`, `byo-dictation` turns what the computer plays into text, always on this computer (`source=computer` of a `voice-listener`, see
[`DICTATION.md`](../dictation/DICTATION.md#what-the-computer-plays)). `captions.rs` shows the last two lines above the bottom of the screen until nobody has said anything for five seconds. They
aren't kept anywhere, and there are none while the screen is locked.

## The head and the eyes

Faces are found with the models for unlocking the screen with a face (`libs/faces`), which are a component. Pictures are looked at in a thread and never leave it. There is a
`camera-use` object all the time.

- `head`: turning the head works like a stick, from where it was at the beginning. Smiling and tilting the head click.
- `eyes`: where the pupils are is compared with nine points that one has looked at. An ordinary camera sees too little of them for small things, so
  it is best together with Dwell Control and zoom.

## Motion cues

They need an accelerometer that the kernel knows (`iio`), which laptops with a hinge, tablets and handhelds have. What is left of it without gravity is smoothed, and dots at the edges move against it. Without a sensor, there are no dots.

## The inspector

The app `byo-accessibility-inspector` shows what the reader has of a window, and what is missing there. It sees nothing of other windows itself. This looks for it, with
the same code as the reader, so what it shows is what people hear (`inspect.rs`). The app makes an object:

```
+accessibility-inspector look window=app-byo-notes:w shown=app-byo-notes:save
```

| Prop | |
|---|---|
| `window` | The `app-window` that it is about. Without one, it only hears which there are |
| `shown` | Something in it, which is scrolled to and gets a frame on the screen |
| `picking` | Someone chooses something on the screen. All of it is covered for that, so the app below gets nothing of it |

| Event | |
|---|---|
| `!outline` | `windows` has all windows but its own, and `nodes` what is in the one, both as JSON. It comes again if something changes, three times a second at most. Websites are asked every two seconds |
| `!pick` | The `window` and `id` of what the pointer is on, and `final` if it was pressed or someone has pressed Escape |

Each of the `nodes` has its `id`, `role`, `name`, `value`, `state` and `depth`, what is `said`, where the name is `from` (`label`, `text`, `beside` or `page`), the `props` that say
what it is, and `problems`. Those are only names, such as `no-name`, and the app has the words for them. Passwords are never in there.

Only the profile `accessibility-inspector` may make the object, as it tells what is in all windows. So agents can’t see the app, either. While the screen is locked, it hears nothing.

## Open

- Braille displays. What is said is known in `say.rs`, so BRLTTY could get the same.
- The inspector doesn’t check contrast, the size of what is pressed, or whether all can be reached with the keyboard.
- Live Captions don't know who speaks, and also have what the screen reader says, as that is played, too.
- Names of emoji are only in English, and so are those of keys and numbers as words for Voice Control (“press key page down”). Digits, letters and the other commands work in all languages.
- Signals of AT-SPI, for changes as soon as they happen.
- On a Mac and on Windows, apps on their own have no objects of AppKit or UIA for the screen readers there. This one only reads our desktop.
