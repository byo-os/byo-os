# Running BYO/OS as the whole screen

`byo-session` shows BYO/OS without a desktop around it, with the help of
[cage](https://github.com/cage-kiosk/cage), a Wayland server for a single program.

```sh
system/boot/install.sh               # build it and install to /usr, as root
byo-session                          # from a text console
```

To have it start with the machine, as the user `byo`:

```sh
useradd --create-home byo
systemctl enable byo-os.service
systemctl set-default graphical.target
```

Login managers offer it as a session, too.

`install.sh /mnt/image` does the same for an image of a distribution that is being
made. Besides what it copies, that needs

- `cage`, and systemd with logind, or `seatd` instead
- a Vulkan driver, e.g. `mesa-vulkan-drivers`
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

cage merges all keyboards into one, so several people can't type with one each yet.
That needs a compositor that opens the display and the input devices by itself.
