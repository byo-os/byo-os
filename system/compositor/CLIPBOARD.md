# Clipboard

There is no process for the clipboard. Whoever has copied something makes an object that
says so, and keeps the data until someone wants it:

```
+clipboard copy7 seat=compositor:seat types="text/plain;charset=utf-8,text/html"
```

- Each seat has its own clipboard.
- `types` are the kinds of data that there are, separated by commas.
- With the `primary` flag, it is what was selected last, which the middle button pastes. That
  is separate, and only for programs that know it from X11.

`#observe clipboard` tells everyone else about it. When someone else has copied something,
destroy your own `clipboard` of that seat. So there is only one.

To paste, ask its owner for one of the types:

```
?paste 0 notes:copy7 type="text/plain;charset=utf-8"
.paste 0 text="Hello"
```

What isn't text comes as `data`, in base64. If it doesn't work, there is an `error`.

The text daemon does that for all text fields, and the Wayland daemon for Wayland and X11
apps.
