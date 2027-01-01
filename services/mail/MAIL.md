# Mail

`byo-mail` gets the mail of all accounts, keeps it on this computer, and sends what people write. It has no windows:
the [Mail app](../../apps/mail) shows it, and others can, too.

```
+mail all version=12 unread=3
+mail-account a1 label="Work" address="ana@example.org" name="Ana Silva" order=0 state=ok
+mail-folder a1-f1 account=a1 label="Inbox" role=inbox order=0 depth=0 total=812 unread=3
```

The `version` changes whenever something in a folder or a draft does. Whoever shows them asks again then.

| `state` of an account | |
|---|---|
| `starting`, `ok` | |
| `offline` | The server can't be reached, as `error` says. It is tried again by itself |
| `login` | The server doesn't take the password. It isn't tried again, as that could lock the account. `?set-password` gives a new one |
| `certificate` | The certificate of `host` isn't right. `print` is its SHA-256, see [below](#encryption) |
| `locked` | The passwords are locked. `?unlock` asks for the password of all passwords |
| `password` | Nobody knows the password of this account |

`busy` is there while folders are read, and `unsaved` if the password couldn't be kept, so that it is asked for the next time.

A folder has a `role` if it is for something: `inbox`, `drafts`, `sent`, `archive`, `junk`, `trash`, or `all` for one with everything
that is also elsewhere. `shelf` ones only have other folders in them, and `depth` says how deep one is inside of others.

## Requests

All go to `mail:all`. Mails have IDs such as `a1-532`. If something fails, the answer has an `error` for people. Lists have a line for each
mail in each value.

| Request | |
|---|---|
| `?list` | The `ids` of what is in a `folder`, the newest first, or in a `view`: `inbox` (of all accounts), `flagged` or `all`. `text` are words that have to be in the subject, names, addresses or the beginning of the text. `unread` leaves out the others. `message-id` only has the mail with that one, which is the same on all devices. With `threads`, there is only the newest of each conversation, with `counts` and `unread` (`yes`). `limit` is how many there are at most, and with `summaries`, what `?summaries` says of them is there at once |
| `?summaries` | What a list shows of these `ids`: `froms`, `addresses`, `tos`, `subjects`, `snippets`, `dates` (seconds since 1970), `marks` (`unread flagged answered forwarded`), `files` (`yes`), `folders` and `roles` |
| `?thread` | The `ids` of all that belong together with that of an `id`, the oldest first |
| `?message` | All of one, see below |
| `?attachment` | Writes the `file` (a number, from 0) of the mail `id` to a `path`: a new name, or a folder. Without that, it goes to a place from which it can be opened, unless that could start a program |
| `?mark` | Turns a `flag` (`seen` or `flagged`) of these `ids` on, or off with `value=false`. `quiet` ones can't be undone |
| `?move` | Puts them into another folder of the same account: `to` one, or to that with a `role`, which is made if there is none |
| `?delete` | Puts them into the trash. With `forever`, those in the trash and the junk are gone |
| `?empty` | Deletes all in the trash or the junk, `folder` |
| `?undo` | Takes back the last change, and says `what` it was |
| `?search` | Has the servers look for a `text` in whole mails, also in what isn't here yet. `folder` is optional |
| `?sync` | Looks for new mail now, of one `account` or all |

With `threads`, `?mark`, `?move` and `?delete` are also about what belongs to these mails in the same folder.

Changes are there at once, and the server is told when it can be reached. If it refuses one, it is taken back, and there is a notification.

### A message

```
?message 0 mail:all id=a1-532
.message 0 id=a1-532 message-id=7f3a@example.org subject="Tea" from="Bo Lund <bo@example.org>" from-name="Bo Lund" from-address="bo@example.org"
  to="Ana <ana@example.org>" cc="" reply-to="" date=1798110000 marks=unread folder=a1-f1 role=inbox text="At 5?"
  warnings="" files="cake.jpg" kinds="image/jpeg" sizes=81920 inline="" risky=""
```

- `text` is always there. If there is only a page, it is made from that. `html` is the page, if there is one, with the pictures that came with the
  mail. It is **exactly what someone else has written**: only ever give it to a [`web-view`](../webview/WEBVIEW.md#documents-of-others)
  with `untrusted`.
- `warnings` has `other-address` if the name of the sender looks like another address than theirs, `odd-domain` if the domain has letters that look like
  others, and `other-reply` if answers go to another domain.
- `risky` files (`yes`) could start a program. They can only be saved.
- `encrypted` ones can't be read here.
- If it isn't on this computer yet, the answer comes once it is.

## Writing

| Request | |
|---|---|
| `?begin` | A new draft, with any of `to`, `cc`, `bcc`, `subject`, `text` and `account`, or about the mail `id`: `how=reply`, `reply-all` or `forward`. The answer is that of `?draft` |
| `?draft` | All of the one with an `id`: also its `state`, why it wasn’t sent (`trouble`), and `files`, `numbers`, `kinds` and `sizes` |
| `?drafts` | All with something in them, also those that are on their way: `ids`, `tos`, `subjects`, `snippets`, `dates`, `states`, `errors`, `accounts`, `ats`, `files` |
| `?put-draft` | Changes what is mentioned. `rich=true` means that `spans` and `paragraphs` count, which are those of a rich [text field](../../system/compositor/INPUT.md#rich-text) |
| `?attach`, `?detach` | Copies the files `paths` into it, or takes out the one with the number `file` |
| `?remove-draft` | Deletes these `ids` |
| `?send` | Sends it after some seconds: `delay`. Until then, `?unsend` makes it a draft again |

The `state` is `draft`, `waiting` until its time comes or the server can be reached, `sending`, `sent` while it is put into the folder for that, or
`failed`, with the reason.

If the connection ends after the whole mail was there, but before the server has said that it has it, nobody can know whether it was sent. It
is `failed` then, and people decide, so that nobody gets it twice by accident.

## Accounts

`?find-settings` with an `address` finds out which servers it has: from a list of large providers, from what the domain says in a file (as Thunderbird
reads it) or in its DNS, or else it guesses. Only the domain is told to others, never the address. The answer has a `source` (`list`, `provider`, `dns` or
`guess`), a `note` for people with a page `help`, and `impossible` if it can't work. It has to be shown to people before the password goes there.

`?add-account` has an `address`, `name`, `label`, `login`, `password` and `signature`, and for both servers `imap-host`, `imap-port`, `imap-security` (`tls`,
`starttls`, or `none` on this computer only), `smtp-host` and so on. It logs in at both before anything is kept. If that fails, `at` says where, and `kind` is
`login`, `certificate` or `offline`. `?account`, `?change-account`, `?remove-account` and `?set-password` take the `id` of one.

### Passwords

They are kept by [`byo-passwords`](../passwords/PASSWORDS.md), in the group “Mail”, and are in memory here while this runs, even if the others are
locked again. `account.json` doesn't have them. That is why this program needs the profile `passwords`. `parent`, a window, gets the sheet that
unlocks them.

Google, Apple, Yahoo and others need an *app password*, which people make on their website. **Outlook.com and Microsoft 365 don't work**: they only
take OAuth 2, for which a program has to be registered with them, and this one isn't.

### Encryption

Nothing is sent without it, unless the server is on this computer. The certificate has to be signed by someone whom the computer trusts. If it isn't,
nothing is sent, not even the name. Only for a server that people know, such as one at home, they can say that this one certificate is fine: `imap-pin` and `smtp-pin`
are its SHA-256. If the server has another one later, it is refused again.

## The badge

How much is unread in all inboxes is the [badge](../apps/APPS.md#badges) of `byo-mailbox`, also while it is closed.

## Settings

They are in the domain `mail` of the [settings](../settings/SETTINGS.md), and `byo-mailbox` shows them with Ctrl+,:

| Key | Default | |
|---|---|---|
| `check-every` | `5` | in minutes, for servers that don't tell when there is something new |
| `notify` | `true` | whether there are notifications about new mail |
| `send-delay` | `10` | for how many seconds sending something can be undone |
| `conversations` | `true` | whether a conversation is one row of the list |
| `pictures` | `ask` | `always` or `never` load pictures of websites, or only if someone presses “Load Images” |

The last two are only for the app. With `always`, pictures of junk still aren't loaded by themselves, nor if there is a warning about the sender. Other apps
that show mail should do the same.

## Files

Everything is in `~/.local/share/byo-os/mail`:

```
a1/account.json       servers, name and signature
a1/folders.json
a1/index.jsonl        what lists show, and what was changed here. One line per change, written anew at the start
a1/mails/0/532.eml    the mails as they came
drafts/d3/draft.json  with copies of the files that go along
```

The newest 20,000 mails of each folder are in the lists. Those of the last 90 days are fetched before someone opens them, if they aren't larger than 2 MB, others when someone
does. More than 60 MB is too large.

## How changes get to the server

For each mail, there is how it is here, and how it was on the server the last time. If they differ, the server is told. So nothing is lost if this ends in between, and undoing is
only another change. If someone has changed the same mail elsewhere, each flag that wasn't changed here follows the server.

With QRESYNC and CONDSTORE, only what is different is read, otherwise the numbers and flags of all. With IDLE, new mail is there at once. MOVE and UIDPLUS are used if the server has
them. Moved mails whose new number it doesn't say are recognized by their `Message-ID` and size.

## What isn't there

- OAuth 2, and so Microsoft's servers
- POP3, NNTP and Exchange
- S/MIME and OpenPGP, for reading and for writing
- Making, renaming and deleting folders, except for those that are needed
- Drafts are only on this computer, not in the folder of the server
- Filters, and answering by itself

## Trying it

`cargo run -p byo-mail --example test-server` starts a server with a few mails, and says what to enter.
