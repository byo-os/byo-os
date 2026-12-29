# Shared folders

`byo-folders` lets [connected devices](../devices/CONNECTED.md), other people and groups open folders of this device. A folder has **members**,
each with what they may do: `view`, `add` (put new things into it) or `change`. Each device chooses for itself:

| | Open From Afar | Keep on This Device |
|---|---|---|
| Where the files are | Only where they are from | On both |
| Without a connection | Not there | There, and synchronized later |
| With | SFTP, with a server of our own | Syncthing, a separate program |

It can change that later without the others noticing. Sending something once is [`byo-transfer`](../transfer/TRANSFER.md). Whole computers of one's own
are [`byo-remote`](../remote/REMOTE.md).

## Objects

`shared-folder <id>`:

| Prop | Meaning |
|---|---|
| `kind` | `mine` (it is here, others are members), `afar` (one of another device), `kept` (the same, with a copy here), `hosted` (an encrypted copy for someone else) |
| `name`, `path`, `place` | `place` is where it is in Files if it is only opened from afar: `shared://…` |
| `with` | Members of ours, such as `group:family/child=view`, one in each line |
| `device`, `person`, `may` | Whose it is, and what we may do |
| `keepable` | A flag: it can also be kept here |
| `state` | `shared` (nobody keeps it), `current`, `checking`, `active`, `waiting`, `paused` or `attention` |
| `text` | The same in words, such as `“Office” is offline` |
| `items`, `bytes`, `conflicts`, `left-out`, `large` | How many files; how many have two versions; how many repositories aren't synchronized; whether it is slow because of its size |
| `stored`, `quota`, `paused`, `repositories` | Devices with an encrypted copy, the limit of one here, and settings |

While files are copied, there is a `task`.

## Requests

To `folders:folders`, only for programs with the profile `shared-folders`. `folder` is the name of a `shared-folder`. If something isn't possible, the answer has
`error` and a `text` for people.

- `?share path= to= may= name=` → `folder=`. `to` is `own`, `person:<id>`, `device:<id>`, `group:<id>` or `group:<id>/<role>`. `?unshare folder= to=`, or without `to` for all
- `?keep folder= path=` → `folder=`. The folder has to be empty; without `path`, it is a new one in `~/Synced`. `?release folder=` ends that, and the files stay.
  For a `hosted` one, it deletes the encrypted copy.
- `?pause folder= on=`, `?repositories folder= on=`
- `?conflicts folder=` and `?left-out folder=` → `paths`
- `?store folder= device=`, `?unstore folder= device=`, `?recovery folder= device=` → `text`, which is `secret`

It is all in `~/.config/byo-os/folders.toml`, which people can edit:

```toml
[[folder]]
id = "kq3…"
name = "Photos"
path = "/home/ana/Photos"
[[folder.with]]
to = "group:family"
may = "change"
[[folder.with]]
to = "group:family/child"
may = "view"
```

## The page

`services/folders/page` (`byo-folders-page`) is a page with all of this for any app with the profile `shared-folders`: with whom folders are shared, what is kept here, files with two
versions, encrypted copies, and the links and LocalSend of `byo-transfer`. It observes nothing itself. The app

1. observes `byo_folders_page::TYPES`, and makes `SharedFolders::new(out, "w")`,
2. gives each command to `hear`. If that is `true`, it was about the page, and is answered. All IDs begin with `fp-`,
3. puts `parts()` into a view if `has_changed()`. That view needs the flag `only-people`.

`share(path)` begins with a folder that was chosen elsewhere, and `show(id)` opens the settings of one.

## Who may do what

The closest rule counts: device, person, role in a group, group. Between equals, the stricter one does. `own` is only for one's own devices.
Groups come from `group-member` and `linked-person` objects, not from the connection, so access of someone who leaves ends at once, new members are offered the
folder, and another role means other rights. What someone has already copied stays theirs.

A folder can't be all of the home folder, a hidden one, or one in which another service already synchronizes.

## Open From Afar

The other side has a `file-source` with the scheme `shared` and a `file-mount` for each device that shares something, by the same code as `byo-remote`.

- The server only knows the shared folders, by name. Each path is opened below a handle of the folder (`cap-std`), so neither `..` nor links lead out of it.
- What it may do is asked again for each request, so it ends as soon as someone changes it.
- What is deleted goes to the trash of the owner.
- If a device opens a file, `byo-devices` hears of it with `?used`, at most every 5 minutes, for “Used recently”. Looking at a folder doesn't count.
- The other side hears at once what is shared and when something changes in a folder that it shows.

## Keep on This Device

Syncthing runs as a child of ours, only while a folder needs it. It never uses the network itself: announcing, relays, NAT, reports and updates are all off before the first
start, it only listens on this computer, and we carry its connections in streams of the feature `sync`. We talk to it over a socket that only this user can
open. If someone uses Syncthing already, that is another one, with other settings.

There are up to three, so that a mistake in one doesn't give folders to the wrong people: `own` for folders that only one's own devices have, `others`, and `store`
for encrypted copies. The last two need version **2.2** or later. `own` also works with 1.27.

- Syncthing doesn't know rights for each member. So only those with the most rights in a folder can keep it, if that is `view` or `change`. All others open it
  from afar.
- The device that has the folder synchronizes with all who keep it. Copies on one's own devices also do so with each other. Copies of different
  people don't, as they only know what the owner has said.
- If something was changed on both sides, both versions stay, and the folder says so.
- What others change or delete is in `.stversions` for 30 days. If more than 50 files or a fifth of them vanish within 10 minutes, a notification offers to restore them.
- Repositories of Git, Jujutsu and Mercurial, databases that are in use, photo libraries and virtual machines are left out, as they would be damaged. Repositories can be
  turned on.
- On a metered network, nothing is synchronized. 2 GB always stay free.
- If the folder isn't there, such as on a disk that isn't connected, nothing is deleted elsewhere.

What to do is worked out as a whole from the settings and what the others have said (`sync/plan.rs`), and only what is different is told to Syncthing.

## If a device is lost

Someone can sign a lost device out from another one. `link-account` there is then `state=removed` with the flag `signed-out`, and as soon as it hears of that, `leave.rs`

1. ends all connections and Syncthings, so that nothing of this is deleted anywhere else,
2. deletes the copies that were made there with *Keep on This Device*, with their old versions,
3. deletes encrypted copies for others, all passwords and what the Syncthings know, and empties the list of folders.

Everything else deletes nothing: no `link-account`, another state, or `removed` without the flag, such as after someone has deleted their account. What was made by
us is in `copies.json`, as people can write anything into `folders.toml`. A copy stays if a link leads there now, or if a shared original is in it. If its disk
isn't there, it is tried again once a minute.

**Originals stay**, also those that others had copies of, as they may be the only ones. Signing out isn't erasing. Whoever had a copy keeps it.

## Encrypted copies (Beta)

Someone else can keep a copy of a folder that they can't read: neither names nor contents, only sizes and when something changes. They are asked first (feature `store`), and
agree to a limit, which is twice the size of the folder, at least 10 GB. Syncthing doesn't know limits, so we count: if the folder is larger, nothing more is taken, and a connection ends
once more has come than there is room for.

The password is made here, for each folder and device, and only is in `~/.local/share/byo-os/folders/keys`. If all devices are lost, the **recovery sheet** is the only way back, so print
it. This isn't a backup if it's the only copy: what is deleted here is deleted there as well.
