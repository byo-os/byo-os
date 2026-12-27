# Passwords

`byo-passwords` keeps passwords in files that are encrypted, and gives them to programs that may
have them. The files are those of [KeePass](https://keepass.info/help/kb/kdbx.html) (KDBX 4), so
[KeePassXC](https://keepassxc.org), apps for phones and so on can open them as well.

All files `*.kdbx` in `~/.local/share/passwords` are there. A link to one that is somewhere else,
such as in a folder that is synchronized, works as well. If another program changes a file, that is
noticed, and what it has put there that we don't know stays as it is. Files of KeePass 2.34 and older
(KDBX 3) work, too. They become KDBX 4 when something in them is changed.

## Objects

```
+vaults all version=12
+vault v-Passwords label="Passwords" order=0 path="/home/ana/…/Passwords.kdbx" locked
```

There is a `vault` for each file. The `version` changes with anything that is in them, so whoever
shows it should ask again.

## Who gets to know what

Programs need the profile `passwords`, see [`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).

Nobody gets the password of a file: `byo-passwords` asks for it in a window of its own, with
`?unlock`. While someone types it, it goes only to the text daemon and here.

A file is locked again with the screen, or after 10 minutes in which nobody has used it. `lock-after` in the domain
`passwords` of the [settings](../settings/SETTINGS.md) changes that, and with 0, it stays open.
`length`, `symbols` and `readable` are how `byo-keyring` wants new passwords, which has a sheet for all of these (Ctrl+,).
Then, neither the key nor anything else is in memory any more.

Programs that use D-Bus get those that they have put there themselves, see
[`DBUS.md`](../dbus/DBUS.md#passwords).

## Requests

All go to the object `passwords:all`. `vault` is the ID of a file, or the first one if there is
none. If it is locked, the answer is `error=locked`.

| Request | Props | Answer |
|---|---|---|
| `?unlock` | `vault`, `parent` is a window to have a [sheet](../windows/WINDOWS.md#sheets) for it, `who` wants it | `vault`, once someone has typed the password, or `error=cancelled`. If there is no file at all, it is for making one |
| `?lock` | `vault`, or all | |
| `?create` | `label`, `parent` | `vault` |
| `?change-password` | `vault`, `parent` | |
| `?add` | `path` of a file that is somewhere else | `vault` |
| `?entries` | `vault`, `text` to search for, `group`, `with` fields that they have to have, `removed` | see below |
| `?entry` | `vault`, `id` | everything about one that isn't secret |
| `?secret` | `vault`, `id`, `field` (`password`) | `text` |
| `?code` | `vault`, `id` | `text`, how many seconds are `left` of it, and the `period` |
| `?copy` | `vault`, `id`, `field`, `seat` | puts it into the clipboard for 30 seconds |
| `?put` | `vault`, `id` unless it is new, and what is different | `id` |
| `?remove` | `vault`, `id` | puts it to the deleted ones, or removes it for good if it is there, or if the file has no place for them. Then, the answer has the flag `final` |
| `?restore` | `vault`, `id` | brings back one of the deleted ones, to the group that it was in. If the file was locked in between, it is outside of all groups |
| `?import` | `vault`, `path` of a table that a browser has written, `group` | `count` |
| `?generate` | `length` (20), `digits=false`, `symbols=false`, `readable` without what looks alike | `text` |

`?entries` answers with their `count`, and with `ids`, `titles`, `usernames`, `urls`,
`entry-groups`, `codes` (`yes` if it has some) and `issues` (`weak`, or `reused` if something else
has the same password), one per line. `groups` are all there are, with slashes between names.

`?entry` and `?put` have `title`, `username`, `url`, `notes`, `group` and `tags` as props. `?put` also has
`password` and `otp`, which is an `otpauth://` address or only the key for codes. Other fields are lines with a
name and a value, encoded like in URLs: `fields="Branch=Main%20street"`. Those without a value in
`?entry` are secret. In `?put`, secret ones are in `secrets`, and names in `without` are removed.

```
?put 3 passwords:all title="Bank" username="ana" password="…" group="Money"
.put 3 id=a81bc81bdead4e5d8f3f8c1f1a3b0e1c
?copy 4 passwords:all id=a81bc81bdead4e5d8f3f8c1f1a3b0e1c field=password seat=compositor:seat
.copy 4 seconds=30
```

An entry keeps what it was like before the last 10 changes, which KeePassXC can show.

## What isn't there

- Files that need a key file or a hardware key as well.
