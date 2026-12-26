# Contacts

`byo-contacts` knows who is in address books, for everyone who shows them or writes to them, such as the
[Contacts app](../../apps/contacts), mail programs that complete addresses, and calendars with birthdays.

```
+address-book in-work label="Work" order=0 path="/home/ana/.contacts/work"
+contacts all version=12
```

There is an `address-book` for each, with `read-only` if nobody can change it. The `version` of `contacts` changes
whenever something in them does. Whoever shows people asks for them again then:

```
?contacts 0 contacts:all group=Family
.contacts 0 count=2 ids="a1\nb2" names="Bo Lund\nAna Silva" sorts="Lund Bo\nSilva Ana" companies="\nBakery"
  emails="bo@example.org\nana@example.org" phones="\n+351 912 345 678" books="in-work\nin-work" photos="\nyes"
  groups="Family\nWork"
```

Each value has a line per person, in the order of `sorts`: by the name of the family, or with `sort=given` by their
own. `emails` and `phones` are the ones they prefer. `groups` are all that there are. With `text`, only those are there who
have it in their name, company, notes, addresses or numbers. `book` and `limit` are other ways to get fewer.

| Request | |
|---|---|
| `?contact` | all about the one with an `id`, see below |
| `?complete` | who is meant by a `text` that someone is writing, the best first: `names`, `values`, `labels` and `ids`. One with two addresses is there twice. `kind=phone` is for numbers instead of e-mail addresses, and `limit` is 8 |
| `?birthdays` | those `from` a day until before another, `to`: `names`, `dates`, `ages` (empty if nobody knows) and `ids` |
| `?photo` | that of the one with an `id`: a square PNG, `size` pixels wide, in base64 as `data` |
| `?put` | Without an `id`, a new one. With one, it changes only what is mentioned. The answer has the `id` |
| `?remove` | Delete those with these `ids`, one per line |
| `?duplicates` | who is probably there several times: `sets` has a line for each of them, with IDs that are encoded as in URLs, with spaces between them |
| `?merge` | Put all of these `ids` into the first of them |
| `?rename-group` | Give a `group` another name, `to`. Without that, it is gone, but not who was in it |
| `?import` | Copy who is in the file `path` into a `book`. Those that are there already, with the same ID, are replaced |
| `?export` | These `ids`, or everyone, as a vCard: as `text`, or into the file `path` |
| `?create` | A new address book, with a `label`. `.set contacts:in-work label="Office"` renames one |
| `?undo`, `?redo` | The last change, whoever has made it |

If it fails, the answer has an `error` for people.

## Someone

```
?contact 0 contacts:all id=a1
.contact 0 id=a1 book=in-work name="Ana Silva" given=Ana family=Silva middle="" prefix="" suffix="" nickname=""
  company=Bakery department="" job="" phones="mobile=%2B351%20912%20345%20678\nBoat=22%20000"
  emails="home=ana%40example.org" addresses="home=…" urls="" birthday=1985-04-12 notes="" groups=Family photo
```

- `phones`, `emails`, `addresses` and `urls` have a line for each, with a label and the value, both encoded as in URLs, as
  they can have anything in them. Labels are `home`, `work`, `mobile`, `work mobile`, `iphone`, `main`, `fax`, `home fax`,
  `work fax`, `pager`, `car`, `other`, or what someone has written.
- An address has seven parts with semicolons between them: post office box, more about where it is, street, city, region,
  postal code and country. Each is encoded as well, before all of it is.
- A `birthday` without a year is `--04-12`.
- `name` is what to call them, whatever there is. It isn't changed itself, but follows the other names.
- The flag `is-company` says that it isn't a person.
- `?put` takes the same. `photo` is the path of a picture then, or empty to remove it, and an empty `birthday` removes
  that. `book` moves them to another one.

The address `byo-contacts:a1` opens the app with the one who has this ID.

Pictures that are only on a website aren't loaded, as that would get to know who is looked at.

## Who may ask

Ordinary apps can't do any of this. There are two [profiles](../../system/orchestrator/FIREWALL.md): `contacts` for
those who show and change address books, and `people` for those who only need to find someone: they can ask for
`?complete`, `?birthdays` and `?photo`.

## Settings

`byo-address-book` shows them with Ctrl+,. They are in the domain `contacts`:

| Key | Default | |
|---|---|---|
| `sort` | `family` | whether people are sorted by their last names, or `given` |
| `book` | | the address book for new contacts if no other one is open, by its ID. Without one, it is the first |

## Files

They are in `~/.contacts` if that exists, and otherwise in `~/.local/share/contacts`. Each address book is a folder with a
vCard file per contact, and its name in `displayname`. That is what [vdirsyncer](https://vdirsyncer.pimutils.org) and khard use
as well, so vdirsyncer can synchronize them with CardDAV servers such as Nextcloud, Fastmail or iCloud, and we have to
know nothing about that. Folders can be in another one for each account. If there are `.vcf` files in the folder itself, that is an
address book, too, and a file can have several contacts.

Versions 2.1, 3.0 and 4.0 are read, also with the encodings of old phones. Files are written so that everything that we
don't know stays as it was. Those in version 2.1 become 3.0 when something in them is changed, as few servers take them.
New ones are 3.0.

Groups are what is in `CATEGORIES`, as Nextcloud and Google have them, or cards of their own, as those of Apple. New ones are
`CATEGORIES`.

When two are merged, all numbers and addresses are kept, and what there can only be one of comes from the first one.
If the other had something else there, it is in the notes afterwards.
