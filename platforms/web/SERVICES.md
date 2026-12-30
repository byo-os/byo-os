# Browser services

[Filepad](examples/filepad.rs) exercises desktop-style file dialogs and
a portable file access API. Build and check it from the workspace root.

```sh
npm ci --prefix platforms/web
python3 platforms/web/build.py filepad
node platforms/web/services.test.cjs
```

The offline Playwright check uses Chromium. Set `CHROMIUM` to an installed
executable if necessary. The test exercises the file input and download
paths with a generated UTF-8 fixture. In-memory stand-ins for the File
System Access API cover binary transfers, grant isolation and cancellation.

## Opt in per mount

Set `data-allow-files` on the mount for file selection and transfers.
Set `data-allow-links` independently for opening external HTTP(S) links.
The browser still requires a user gesture for a picker or a new tab.
Keep these operations in the synchronous response to a press. Apps without
the corresponding permission receive an error. An unrecognized request
receives `error=unsupported`. The host never starts external programs.

## Icons

`icon`, control icons and `file-icon` use the same [catalogue](README.md#icon-directory).
An ordered list can include `sf:`, `fd:`, `mime:`, `app:`, `emoji:` and bare
names. Paths supply a filename extension or a trailing slash for a folder.
The browser never opens the path. An explicit MIME type takes priority.

The browser answers [desktop requests](../../services/icons/ICONS.md)
on `icons:all` using inline replies. `?icons` returns tab-separated `text`
for the active and fallback sets. Desktop folder categories are omitted
for freedesktop entries. `?icon` returns metadata for the selected asset
with catalogue-relative identifiers. `?picture` returns PNG `data` in
base64 for image assets. Published Nudge rasters are 64 pixels, and
flat SVGs can render up to 1024 pixels. Emoji use browser text.

There is no installed application registry, system theme discovery or
application tile compositor. The app list is empty. An `app:` lookup
tries the equivalent freedesktop name and known BYO app aliases.

## Open, read, save

Issue a top-level [file dialog](../../services/files/FILES.md#dialogs).
A user selection gives the usual `!select` with one path per line.
Cancellation gives `!close`, and failures add an `error` prop to that event.
Destroy the dialog after either event. The host invalidates old callbacks
when the dialog changes or disappears.

```byo
+file-dialog input mode=open parent=editor multiple filters="Text:*.txt *.md"
!select 1 input paths="byo-file://…/notes.txt" filter=Text
-file-dialog input
?read 5 host:files path="byo-file://…/notes.txt"
.read 5 text="Hello" name=notes.txt size=5 type=text/plain
?release 6 host:files path="byo-file://…/notes.txt"
.release 6
```

The ellipsis represents the opaque token supplied by the browser. Pass the
exact path back as a prop. The URL is only valid in this mount. An open
grant is read-only. Release it after use. A save grant authorizes a single
write attempt. For arbitrary bytes use `encoding=base64` on read, then
`base64=` instead of `text=` on write. Text reads require valid UTF-8.

```byo
+file-dialog output mode=save parent=editor name="Note.txt"
!select 2 output paths="byo-file://…/Note.txt"
-file-dialog output
?write 7 host:files path="byo-file://…/Note.txt" text="Hello"
.write 7 name=Note.txt
```

Use the File System Access API where available. Other browsers use an HTML
file input for open, and a name prompt followed by a download for save.
A reply containing `download=true` only acknowledges the download request.
The browser can still cancel the download. Filepad leaves its unsaved edit
guard in place in that case. File sizes are limited to 8 MiB per transfer
and 128 live grants per mount. Filters are hints for the preferred filter,
and the browser controls the actual picker. A `folder` hint must refer
to a directory handle already granted to this mount. Native paths and
direct `std::fs` calls are unavailable in the embedded runtime. Existing
apps using OS paths need to route their reads and writes through this API.

The WASIX host can ask for a fresh user gesture with a dialog. It uses
`title` and `accept` for the heading and action label. Native picker labels
remain under browser control. A waiting `parent` is inert until the request
finishes or is cancelled. With `modeless` the parent stays interactive
during the gesture prompt. An OS picker can still block the browser, and
the guest must request another dialog for another selection.

## Folders

`mode=folder` uses the browser's directory picker in read-only mode.
Browsers without it return `error=unsupported`. Pass the returned path to
`file-view` or `file-browser`. Both list up to 4,096 matching entries in
name order, support grid mode and filter by exact name or extension.
Double-click or press Enter to open a file or descend into a folder.
Up stops at the chosen root. Ctrl or Command-click toggles selection with
`multiple`. Each selected or opened entry uses a grant. Releasing a folder
also revokes its child grants and removes open previews.

## Pictures and media

Use open grants as `path` on previews, thumbnails, media and image tools.
No app URL or host path is passed to a decoder. Text previews render literal
text. Audio and video use the browser's codecs and autoplay restrictions.
Release, replacement and removal stop playback and revoke object URLs.

`image-picker` can start with a grant or a browser file input. It returns
a new open grant as `!select path=…`. The crop controls change zoom and
position. The picker and pen support PNG, JPEG and WebP up to 8 MiB,
8,192 pixels per dimension and 16 megapixels. The single-page pen supports
undo and redo. Use `?save` on the `annotation-view` to flatten its current
marks to a new grant or pass a one-shot save grant as `to`. The browser
accepts marks it emitted and rejects unsupported data. The print dialog
previews up to 32 pictures totaling at most 32 million pixels. It sends
`!close` when the browser print call returns. The print outcome is unknown.

## Desktop requests

`?open 8 apps:opener url="https://example.org/"` requests a new browser
tab without an opener reference. Unsupported schemes, userinfo and
non-URL paths cannot open tabs. A browser-blocked popup reports an error.

The shared bridge serializes a `services` array in each successful delta.
Each operation has a single-use ticket. Hosts return UTF-8 JSON with
control code 40 and that ticket. The bridge retains the original request
kind and 64-bit sequence in Rust and only accepts known response fields.
After 1,024 outstanding operations the oldest ticket expires. The web host
starts pickers in the initiating gesture and queues results outside the
WASM commit callback. Other hosts must provide their own integrations.
