# Locking the screen, and logging in

`byo-lock` hides everything until someone proves that it is theirs. The same program is what one logs in with.

## Locking

It locks the screen

- with ⌃⌘Q, or ⊞L if `key-bindings` isn't `mac`, or *Lock Screen* in the menu of the computer
- when nobody has used the computer for a while. The setting `after` in the domain `lock` has the minutes, 10 at first, and 0
  for never. A `keep-awake` view, such as a video, counts as someone.
- before the computer sleeps, unless the setting `sleep` is `false`
- with `loginctl lock-session`, or `.lock` to its `locker` object, which anyone may send:

```
+locker screen
.lock lock:screen
```

The wallpaper is that of the desktop, also if it is [from the web](../wallpapers/WALLPAPERS.md).
After a minute, it only shows black. Media keys still work.

What opens it again is PAM, with the rules in `/etc/pam.d/byo-lock`, or else those for `login`. They can ask for a password, a
code, a key to touch and so on, or for several of these. If there is no PAM, it doesn't lock, as nobody could get back in.

### On a phone

One sees a large clock until someone swipes up, or taps. Then there are keys, which `byo-lock` draws itself
([`phone.rs`](src/phone.rs)), as nothing else can be in front of a lock, not even [`byo-keyboard`](../keyboard/KEYBOARD.md). It has the same
layouts, from the setting `layouts` in the domain `keyboard`, and 🌐 for the next one. Holding a letter shows what is similar above the keys, such as ß, which then takes its place. What is typed there never leaves this program, but for PAM.
Others only see how long it is.

“123” is for large keys with only digits, and “ABC” for the others. The setting `keys` in the domain `lock`, `letters` or `digits`, has which
of them were used last. After a minute without use, what was typed is forgotten, and there is only the clock again.

### Keys on the screen elsewhere

On a computer, the button “Show Keyboard” at the bottom has the same keys, for who can't use a real one. “Hide Keyboard”, Escape or
a minute without use leads back.

`.note lock:screen text=…` shows a text on it until it is unlocked, such as how to reach the owner of a lost device. Only `byo-devices` may send it, as an app could ask for passwords there
otherwise. It is plain text, with up to 500 characters and 8 lines.

### Why nobody gets around it

- The compositor does the hiding, see [`INPUT.md`](../../system/compositor/INPUT.md#locking-the-screen). While there is a
  `lock`, nothing else is drawn on the screen or gets any input, whatever it does.
- With several screens, one logs in on the main one. The others have a `lock` with only the wallpaper, and are black without one.
  With a phone next to a monitor, each looks as it does alone. One logs in on the one that was used last, or on the other after pressing it, or
  swiping up on the phone.
- If `byo-lock` crashes, everything stays black. The orchestrator keeps its `lock`, so that is also so if the compositor crashes, too. It starts again, finds `$XDG_RUNTIME_DIR/byo-locked`, and makes a new `lock`.
- Only the profile `lock` may make one, and nobody else can put anything into it, such as another field for the password.
- What is typed goes from the text daemon to `byo-lock`, and from there only to PAM. Nobody can tap it, and input methods don't
  get it.

Programs of the same person can still do what they always can on such a computer, such as stop the compositor. Whoever sits
in front of it can switch to another console with Ctrl+Alt+F2, where they have to log in, too.

`byo-passwords` locks its files as soon as there is a `lock`.

## Logging in

`byo-lock --greeter` talks to [greetd](https://man.sr.ht/~kennylevinsen/greetd/) instead of PAM, over `$GREETD_SOCK`. It shows everyone
in `/etc/passwd` who isn't there for a service, with `~/.face` or the picture of AccountsService, and the desktops in
`wayland-sessions`. Who was the last, and which desktop they had, is in `/var/cache/byo-greeter/last.json`
(`$BYO_GREETER_CACHE`). See [`system/boot`](../../system/boot/README.md#the-login-screen) for how to set it up.
