# Pages about connected devices

`byo-devices-pages` draws all that people see about their devices, account, family, people and groups, with the sheets for it. The apps Devices
and Settings only put it into their windows. It decides nothing: it shows the objects of `byo-devices`, and asks it for things. See
[`CONNECTED.md`](../CONNECTED.md) and [`DAEMON.md`](../DAEMON.md).

| App | Pages (`Place`) |
|---|---|
| Devices | `This` and `Device`, with what one can use there, and a button for its settings |
| Settings | `This` and own `Device`s, with what they may do and *Remove…*, `Account`, `Recovery`, `Folders`, `Family`, `People`, `Management`, `Rules`, and `Group`, `Person`, `Question`, `Allowed` for those |
| Whichever has it | `Invite`, as someone can go on with pairing in both |

`Place::home` says which. If a page leads to one of the other app, that is opened with its address. Shared folders are from `byo-folders-page`.

## Using it

```rust
let mut pages = Pages::new(out.clone(), "window", Home::Settings);
pages.now = byo_devices_pages::now();   // before each of these
pages.show(Place::Family);              // a page is shown now
pages.hear(&command);                   // everything that the app hears; `true` if nobody else needs it
if pages.has_changed() { /* draw pages.parts() again */ }
if let Some(place) = pages.take_move() { /* go there */ }
pages.close();                          // none of them is shown any more
```

- The app has to observe `opener` and `link-account` itself. That is enough to know whether there is an account. All else is observed by `observe`, `show` and
  `open`, so an app that never shows a page never asks.
- `wait` says when to call `tick`, as codes run out.
- `parts` is only for the current place. Two places can have the same IDs, so they can't be in one window at once.
- IDs start with `dp-`, and requests are numbered from 2⁴⁵, so those of the app must be below that.
- Rows with IDs `link-…` on the page `Account` belong to the app.
- `pause_row`, `notices_rows` and `receiving_row` are for cards of the app.
- What is drawn has to be `only-people`. The sheets are by themselves.

## Addresses

`byo-settings:account`, `recovery`, `shared-folders`, `family`, `people`, `management`, `people?id=person%3Aana` (also `group:`, `invite:`, `question:` and
`allowed:`), and `byo-devices:<id>`. Addresses from before the pages were split go on working. Something that isn't there yet is waited for, for five seconds. An
address never pairs or allows anything by itself.

## What is where

`model.rs` makes structs of the objects, with limits. `events.rs` and `acts.rs` are what people do, `answers.rs` what the service says to that. `sheets.rs` and
`steps.rs` are the sheets, `begin.rs` the one that sets up an account, with everything that can be skipped, `draw/` the pages, `features.rs` what others may do, `words.rs` the texts for states and errors. None of these names are shown
unless they went through `model::clean`. Passwords are a `Secret`, which is never in a log.

Nothing here suggests to set up more. Without an account, only Settings and Devices show anything at all. The installer has a step for it, which can be skipped.
