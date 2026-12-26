# Icons

`byo-icons` draws icons for everyone. Programs say which one they mean, and don't have to know which themes
there are, read files or keep pictures. It is an ordinary client that claims `icon`:

```
+icon back name="sf:arrow.left fd:go-previous" size=22
```

| Prop | Meaning |
|---|---|
| `name` | names of icons, the best first. The first one that there is counts |
| `size` | in px, 16 if it isn't there. It takes up as much space even without a picture |
| `class` | for the view around it, such as `opacity-50` |
| `accent` | in the accent color, if people have chosen one, as in toolbars |
| `hidden` | |

## Names

The same name means different things in different sets, so there are prefixes:

| Prefix | What | Example |
|---|---|---|
| `sf:` | names of SF Symbols | `sf:list.bullet.indent` |
| `fd:` | names of freedesktop.org, in the icon theme that people have chosen, or in others | `fd:go-previous` |
| `mime:` | a kind of files, or a folder with a meaning. There always is one | `mime:image/png`, `mime:folder-music` |
| `app:` | an app: the ID of its `application` object | `app:org_gnome_Calculator` |
| `emoji:` | an emoji | `emoji:🦆` |
| | without a prefix: `fd:`, and then `sf:` | `edit-copy` |

- Not every computer has all sets, so give an `fd:` name after an `sf:` one.
- `mime:` names next to each other are one: they are looked for in the same theme before the next, because icons
  of files should look alike.
- If there is nothing for any of the names, what is inside is shown, such as
  `+icon i name=sf:foo { +text t content="Foo" }`.
- `file-icon` is for the icon of a file (see [`FILES.md`](../files/FILES.md)).

The symbols are those of Nudge: only the names are those of Apple, the drawings are original. They are in
`symbols/<theme>/<size>/<name>.png` in the data folders, like `~/.local/share`. `assets/nudge/fetch.sh` gets them.

## How it works

Each picture is sent to the compositor once, twice as large as it is shown, however many programs have it. It is
made smaller with a sharp filter (Lanczos), and small ones get more contrast at their lines (`Picture::shrink` in `libs/kit`). Some
that nobody shows any more stay there for later. If someone chooses another theme (`icon-theme` of
[`appearance`](../DESKTOP.md)), all are drawn again.

With `accent`, all colors get the hue of the accent color (`tint.rs`). How light they look stays, so icons have as much
depth as before, and a folder is still lighter than the arrow on it. A gray accent makes them gray. If the accent
is `multicolor`, they keep their own colors. If someone chooses another one, only these icons are drawn again.
