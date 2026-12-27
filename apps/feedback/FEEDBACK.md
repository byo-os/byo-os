# Feedback and crash reports

`byo-feedback` is the app “Feedback Assistant”. It makes reports about problems, crashes and ideas. **It sends nothing itself.** A report is
text that people see completely, and can change or delete, before it goes anywhere:

- **Report on GitHub** says what is sent to whom, and then opens a new issue of `byo-os/byo-os` in the browser, with the title and text filled in.
  They are in the address of that page, so GitHub gets them once it opens. It is only public once someone submits it there.
- **Save to File…** writes a Markdown file, or a zip archive with that and the screenshot. Screenshots are never a part of the page.

## When something crashes

1. The orchestrator has a [`crash` object](../../system/orchestrator/SESSION.md#consoles) for each app that crashes, and also for the programs in
   `system.toml`, with the flag `service`. It keeps the last of what they wrote.
2. [`byo-apps`](../../services/apps/APPS.md#crashes) shows a notification: “Reopen” and “Report…” for our apps, and only “Report…” for services, as
   they start again by themselves. Apps of others have “Show Details” instead, as reports about them would be of no use to us.
3. “Report…” opens `byo-feedback:crash19?app=byo-notes`. The window has the version, the computer, how it ended and the last messages. They come
   from `?output`, which only the profile `feedback` allows.

If the orchestrator ends as well, such as when an essential program keeps crashing, there is nobody left to tell. On macOS, there
is no stack of a crash like a segmentation fault: the system has that in its own Console app. Panics of Rust are in the messages on both.

## Opening it from elsewhere

| Address | |
|---|---|
| `byo-feedback:new` | an empty report |
| `byo-feedback:new?app=byo-notes` | the same about an app, by the ID of its `application` object |
| `byo-feedback:crash19?app=byo-notes` | about a crash, by the ID of the `crash` object |

Any app can open them: `?open 0 apps:opener url="byo-feedback:new?app=byo-notes"`. They only fill in what someone sees then.

## What is left out

`scrub.rs` goes through the messages before anyone sees them:

| What | Becomes |
|---|---|
| Paths in home folders, and on other disks | `~/…`, `/run/media/…` |
| Files with code | `…/tokio-1.40.0/src/task/raw.rs:1:2`, as that is what a report is for |
| Addresses of websites | only the server |
| Email and IP addresses | `<email>`, `<address>` |
| The name of the user and of the computer | `<user>`, `<computer>`, if they have three letters or more |

It can't know everything, such as titles of notes that a program wrote into its messages. That is why people see the text.

## How long it can be

GitHub refuses addresses with more than about 8000 letters, and whoever has to sign in first comes to the page with a longer one. So 6000 is the most
(`report.rs`). Of the messages, at most 3000 are taken: where a program has panicked, with what came before and after that, or else the last ones.
If someone writes more than fits, the window says by how much, and a file still works.
