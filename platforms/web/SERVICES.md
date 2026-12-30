# Browser services

[Filepad](examples/filepad.rs) exercises desktop-style file dialogs and
a portable file access API. Build and check it from the workspace root.

```sh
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
and the browser controls the actual picker. Folder mode, modeless pickers,
native path access and direct `std::fs` calls are unavailable. Existing
apps using OS paths need to route their reads and writes through this API.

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
