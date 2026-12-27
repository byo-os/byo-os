# The shelf

`byo-shelf` holds what someone drags, so that they have the pointer free to find the place for it. They drop it on the shelf, open
a folder, go to another space or whatever else, and then drag it on from there.

## Using it

It appears at an edge of the screen when something is dragged there, or when someone shakes what they drag. It stays while something
is on it, and goes away by itself when it is empty. ⌃⌘S shows it without anything on it.

- Each thing on it has a cross that lets go of it, and “Clear” lets go of all.
- Something goes back to the shelf if it is dropped where nobody wants it, or with the escape key.
- With two or more things that are all files, “Drag All” drags copies of them at once. After that, the shelf is empty.

## Settings

In the domain `shelf`, and in the settings under “Windows”:

| Key        | Default       | Meaning                                                                                           |
|------------|---------------|---------------------------------------------------------------------------------------------------|
| `show`     | `edge`        | when it appears: `edge` (also if someone shakes what they drag), `always` while dragging, or `never` |
| `side`     | `auto`        | `left`, `right`, or `auto`, which is right unless the dock is there                               |
| `shortcut` | `Ctrl+Meta+S` | shows or hides it while it is empty. There is none if it is empty                                 |

With `never`, one can still open it with the shortcut and drop something on it.

## How it works

Most things are only *held*. The compositor parks the `drag`: nobody tells its source that the pointer was released, and what
drops it in the end is the same `drag`, so moving, copying and `?paste` work as ever. See
[“Holding”](../../system/compositor/CLIPBOARD.md#holding) for the `hold`, `.carry` and `drag-watcher` that this is made of.

Wayland and X11 apps can't wait like that (`hold=copy`). The shelf *keeps* a copy of those: it asks for the data in up to 8
types of up to 256 MB each when it is dropped, and makes a `drag` of its own later, which can only be copied. It doesn't keep what
is `secret`. This looks different to the source: for it, something was copied.

If a source ends, what it had on the shelf disappears. Copies stay. Nothing is saved: with the shelf or the session, all is gone.

| File          | What is in it                                      |
|---------------|----------------------------------------------------|
| `shelf.rs`    | what is on it, and what happens to it              |
| `kept.rs`     | copies of data                                     |
| `draw.rs`     | what it looks like (skins `shelf`, `shelf-over`, `shelf-glow`, `shelf-slot`) |
| `settings.rs` | what people have chosen                            |
