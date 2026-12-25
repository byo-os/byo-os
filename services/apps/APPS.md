# Apps

`byo-apps` knows which apps are installed, and starts them. It reads the same files as other
desktops: `*.desktop` in the `applications` folders of `XDG_DATA_HOME` and `XDG_DATA_DIRS`. If
something is installed, the objects change.

```
+application org_gnome_Calculator name="Calculator" icon="$img(4)" categories="GNOME Utility"
  app-id=org.gnome.Calculator {
  +action org_gnome_Calculator_new name=new label="New window"
}
```

| Prop           | Meaning                                                                  |
|----------------|--------------------------------------------------------------------------|
| `name`, `generic-name`, `comment` | For people, in their language: "Firefox", "Web browser" and "Browse the web" |
| `icon`         | It comes a little later than the object                                   |
| `keywords`, `categories` | To find it, with spaces between them                            |
| `types`        | The MIME types that it can open, and `x-scheme-handler/https` for links  |
| `app-id`       | What its [windows](../windows/WINDOWS.md) have as theirs                 |
| `native`       | A flag: it was made for BYO/OS                                           |
| `hidden`       | A flag: launchers shouldn't show it. It can open something, though       |

## Starting one

```
?launch 0 apps:org_gnome_Calculator
.launch 0 process=orchestrator:app-org_gnome_Calculator app=apps:org_gnome_Calculator
?launch 1 apps:gimp paths="/home/ana/a.png\n/home/ana/b.png"
?launch 2 apps:org_gnome_Calculator action=new
```

`paths` has one per line, and `url` is for something else than a file. The answer has an `error`
if it doesn't work.

## Opening something

If it doesn't matter with which app:

```
?open 0 apps:opener paths="/home/ana/a.png"
?open 1 apps:opener url="https://example.com"
.open 1 process=orchestrator:app-firefox app=apps:firefox
```

The answer is `error=no-app` if there is none for it. Those that there are, the best first, are
for menus such as "Open with":

```
?apps 0 apps:opener paths="/home/ana/a.png"
.apps 0 type=image/png apps="apps:imv apps:gimp"
?set-default 0 apps:opener type=image/png app=apps:gimp
```

Which one is the best is in `mimeapps.list`, as with other desktops, so apps agree on it.

## Installing an app for BYO/OS

Its file needs `X-BYO-Protocol=true`. Everything else is started with nothing on stdin, and is
expected to be a Wayland or X11 app.

```ini
[Desktop Entry]
Type=Application
Name=Notes
Icon=accessories-text-editor
Exec=byo-notes %f
MimeType=text/plain;
X-BYO-Protocol=true
```

`byo-apps` needs `can-start = true` in `system.toml`, see
[`SESSION.md`](../../system/orchestrator/SESSION.md).
