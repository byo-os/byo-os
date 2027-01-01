# Running BYO/OS as the whole screen

`byo-session` shows BYO/OS without a desktop around it, with the help of
[cage](https://github.com/cage-kiosk/cage), a Wayland server for a single program.

```sh
system/boot/install.sh               # build it and install to /usr, as root
byo-session                          # from a text console
```

Without cage, or with `BYO_KMS=1`, the compositor has the screen and the keyboard itself. It draws without a GPU then, which is for
old and weak computers, see [`KMS.md`](../compositor/KMS.md).

To have it start with the machine, as the user `byo`:

```sh
useradd --create-home byo
systemctl enable byo-os.service
systemctl set-default graphical.target
```

That user doesn't have to log in. If others should, use our login screen instead, or that of any other login manager, which
offers BYO/OS as a session.

## The login screen

[greetd](https://man.sr.ht/~kennylevinsen/greetd/) starts sessions, and `byo-greeter` is what it shows: BYO/OS with only what
[`byo-lock`](../../services/lock/LOCK.md) needs. In `/etc/greetd/config.toml`:

```toml
[terminal]
vt = 1

[default_session]
command = "byo-greeter"
user = "greeter"
```

```sh
install -d -o greeter -g greeter /var/cache/byo-greeter   # remembers who was the last
systemctl disable byo-os.service
systemctl enable greetd.service
```

[`greeter.toml`](greeter.toml) says what runs there, or `/etc/byo-os/greeter.toml`, if it exists.

## An image

`install.sh /mnt/image` does the same for an image of a distribution that is being
made. Besides what it copies, that needs

- `cage`, and systemd with logind, or `seatd` instead
- a Vulkan driver, e.g. `mesa-vulkan-drivers`
- or, instead of both, for computers without a good GPU: `libseat`, `libinput` and `udev`
- the libraries `libxkbcommon`, `libwayland-client`, `libfontconfig`, `libasound` and
  `libudev`
- `xwayland`, for X11 apps
- `xdg-desktop-portal-gtk`, for the file dialogs of some apps, and `xdg-desktop-portal-wlr`
  0.8 or newer with PipeWire and WirePlumber, for sharing the screen in browsers. It asks
  which one with `slurp`.

It needs no fonts, since BYO/OS has its own.

`/etc/byo-os/system.toml` says which programs run, if it exists, instead of
[`system.toml`](system.toml).

Wayland and X11 apps can be started from a terminal that was itself started by
`byo-wayland`, see [`system.toml`](system.toml), or from anywhere with

```sh
WAYLAND_DISPLAY=byo-0 DISPLAY=:1 firefox
```

cage merges all keyboards into one, and so does `BYO_KMS`, so several people can't type with one each yet.
