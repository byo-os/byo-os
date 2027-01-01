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
After a minute, it only shows black, or the [screen saver](../screensaver/SCREENSAVER.md) if one is on. Media keys still work.

What opens it again is PAM, with the rules in `/etc/pam.d/byo-lock`, or else those for `login`. They can ask for a password, a
code, a key to touch and so on, or for several of these. If there is no PAM, it doesn't lock, as nobody could get back in.

## Other ways to unlock

Settings > Lock Screen sets these up. They only open a screen that is locked: logging in always needs what PAM asks for, as does adding any of them. The password
always works as well.

| | What it needs | How safe it is |
|-|---------------|----------------|
| PIN | 4 to 16 digits, but not such as 1111 or 1234 | There are only 5 attempts, so it can hardly be guessed |
| Pattern | a line through at least 4 of 9 dots | Others can see it from afar, or as a smudge on the screen |
| Fingerprint | a reader that [libfprint](https://fprint.freedesktop.org/supported-devices.html) knows, and `fprintd` | Depends on the reader |
| Security key | a key with FIDO2 or U2F, such as a YubiKey, and `libfido2` | Nobody can copy it, but whoever has it can unlock the screen |
| Face recognition | a camera, and [models](../../libs/faces/FACES.md) | The least. A good photo or someone who looks similar may be enough |

What is asked for first is what someone has entered the last time. Buttons below the field lead to the others. Readers and keys always wait, also while there is only the
clock on a phone, but not while the screen is black, so that nobody is recognized by accident, and none of them is held for hours.

### What is wrong, and how often

- After 5 wrong PINs or patterns, only the password opens the screen. An attempt is written down before it is checked, so ending `byo-lock` doesn't give more of them.
- After 5 wrong fingers or faces, neither of both counts until someone has entered something. They don't use up those for the PIN.
- If a lost device shows a text (`.note`), only the password counts.
- As soon as any of these is set up, PAM only hears of someone once there is a password. Otherwise, each conversation that ends because a finger was right would be a
  wrong password for `pam_faillock`.

### Fingerprints

[`fingers.rs`](src/fingers.rs) talks to fprintd over D-Bus, which has the fingers. All that it knows of someone count, also if they were added elsewhere. *Turn Off*
leaves them there, as others such as `sudo` may use them (`fprintd-delete` removes them). As long as the screen is locked, the reader is ours, so if `pam_fprintd` is
in the rules of PAM, too, it gives up at once and passwords aren't held up by it.

zbus doesn't check who a signal is from, and everyone on a computer can send some that say that they are from fprintd or logind. So `bus::is_from` asks the bus whose name that
is. Otherwise, any user could open the screen.

### Security keys

[`tokens.rs`](src/tokens.rs) loads libfido2 when it is needed. Each time, the key signs something new, and has to say that someone has touched it. Only a key that knows us
blinks. It doesn't ask for its own PIN then, only when it is added. Who wants both a password and a key can have that with `pam_u2f` in `/etc/pam.d/byo-lock`, without any of
these ways. Keys have to be connected with USB.

### Face recognition

[`face.rs`](src/face.rs) looks for 8 seconds at most, and needs two pictures in a row in which it is them, and not a photo of them. Someone who has just locked the screen is still
in front of it, so it only begins when somebody does something after 3 seconds of nothing, when the computer or the screen wakes up, with Enter in an empty field, or with *Use Face*. There is a
`camera-use` object as long as the camera is on. Infrared cameras, as for Windows Hello, aren't supported, which would be safer.

### Where it is

`~/.local/state/byo-os/unlock.json`, which only its owner can read, has

- the PIN and the pattern as Argon2id (64 MB, 3 times). There are so few PINs that whoever gets the file can still find a short one within an hour, so use one that nothing else has
- the public half of each security key
- the numbers of the face, but no pictures
- how often something was wrong

Programs of the same person could change this file, as they can do [much else](#why-nobody-gets-around-it).

### For Settings

The `locker` object says what there is:

```
@locker screen ways="pin=set\npattern=none\nfingerprint=unavailable\nkey=missing\nface=none" keys="a1b2=YubiKey"
```

`missing` is for what a [component](../COMPONENTS.md) is needed for, which the sheet offers, and `unavailable` if there is no reader or camera.

| Message | |
|---------|-|
| `.set-up lock:screen way=pin parent=<window>` | Opens a sheet, which asks for the password first. It belongs to `byo-lock`, so nobody else gets to know what is entered |
| `.forget lock:screen way=key key=a1b2` | Turns one off. `key` is only for security keys |
| `.look lock:screen` | There may be a new reader |

Only the profile `lock-settings` may send the first two.

## On a phone

One sees a large clock until someone swipes up, or taps. Then there are keys, which `byo-lock` draws itself
([`phone.rs`](src/phone.rs)), as nothing else can be in front of a lock, not even [`byo-keyboard`](../keyboard/KEYBOARD.md). It has the same
layouts, from the setting `layouts` in the domain `keyboard`, and 🌐 for the next one. Holding a letter shows what is similar above the keys, such as ß, which then takes its place. What is typed there never leaves this program, but for PAM.
Others only see how long it is.

“123” is for large keys with only digits, and “ABC” for the others. The setting `keys` in the domain `lock`, `letters` or `digits`, has which
of them were used last. A PIN always has only digits. After a minute without use, what was typed is forgotten, and there is only the clock again.

## Keys on the screen elsewhere

On a computer, the button “Show Keyboard” at the bottom has the same keys, for who can't use a real one. “Hide Keyboard”, Escape or
a minute without use leads back.

`.note lock:screen text=…` shows a text on it until it is unlocked, such as how to reach the owner of a lost device. Only `byo-devices` may send it, as an app could ask for passwords there
otherwise. It is plain text, with up to 500 characters and 8 lines.

## Why nobody gets around it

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
