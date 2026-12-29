# Backups, the app

`byo-backup-browser` shows what [`byo-backup`](../../services/backup/BACKUP.md) does, and asks it for things. It never sees a file or a password by
itself, except for the recovery kit, while that is shown.

| File | |
|---|---|
| `model.rs` | The objects of `byo-backup` and `byo-devices` |
| `draw.rs` | The window: places at the side, and a page for each, for adding one, for what is backed up, and for the storage of others |
| `kit.rs` | The recovery kit as a page (PDF) and a QR code. While it is printed, it is a file that only the user can read, in `$XDG_RUNTIME_DIR` if there is one |

*Show Files* is a `file-view` on `backup:/<place>`, which it can't leave. `?moments` says when the present folder was different, and the slider goes from
one of these to the next with `.navigate`.

It needs the profile `backups`, and only offers what `byo-backup` can do: without restic, it offers to install that.
