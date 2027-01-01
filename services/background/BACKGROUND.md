# Apps in the background

`byo-background` wakes apps now and then while they are closed, so that they can get news, and change their
[badge](../apps/APPS.md#badges) and [widgets](../widgets/WIDGETS.md). Three programs do it together:

| | |
|---|---|
| `byo-background` | Decides when, and shows notifications |
| [`byo-apps`](../apps/APPS.md) | Starts an app for `?wake`, and ends it when its time is over |
| The [orchestrator](../../system/orchestrator/SESSION.md) | Has it wait for everything else: `background` in `?start` |

Use it for what an app has to ask others for. If something is known as soon as it happens, such as in a service, an `app-badge` is better. If it is known
ahead of time, a [provider of widgets](../widgets/WIDGETS.md) can say it.

## For apps

Say how often, in minutes, in `app.toml`:

```toml
background = 30
```

In a `.desktop` file, that is `X-BYO-Background=30`. 15 is the least, and it only works with `X-BYO-Protocol=true`.

The app is then started with `--background` at the end of its command. It should:

1. make its `app` object as always, but no window,
2. wait for its settings, and do what is due by those,
3. say its badge with `badge-stays`, and tell `byo-widgets` if something has changed,
4. end.

It has two minutes, or half an hour while it has a `task`, such as a download, which people can see and stop. Then it is ended. It isn't shown as
running, and `application` objects don't say so either. If someone opens the app in the meantime, it is ended, and started again without `--background`, so it has to be able
to end at any time without losing anything.

It is never woken while it runs. So an app that stays open has to look for news by itself.

### Notifications

A `notification` goes away with the program that has made it. So, in the background, make this instead:

```
+background-notification news-1 summary="A Blog" body="3 new articles" url="byo-reader:feed/1"
```

`byo-background` shows a `notification` of the app with that, which stays. If someone chooses it, the app is opened with `url`, which it gets in `!open`. One
with the same ID replaces the last one, and an app can have up to five. People allow them together with ordinary notifications.

## When

An app is woken if it hasn't been for as long as it says, and nobody has used it in the meantime. But:

- Only apps that someone has opened are woken, and not for 90 seconds after the desktop has started.
- There is only one at a time.
- If nobody has used it for a week, it is woken every 6 hours, and after 30 days not at all, until someone opens it again.
- On battery, it is half as often. Below 20 %, with the power mode for saving energy, without a network, or with a metered one, it is not at all.
- If it crashes, or doesn't end in time, there is twice as much time in between, up to a day.

When each app was used and woken is in `~/.local/state/byo-os/background`, with a line for each: its name, both times in seconds since 1970, and how often it has failed.

## Turning it off

People can turn it off for all apps or single ones in Settings > Apps. In the domain `background`, that is `enabled`, and the list `without` with IDs of
`application` objects. Apps aren't told.

## What it costs others

Linux gives these processes a niceness of 15, and disks only when nothing else needs them. On other systems, there is only the niceness. All that
they start gets the same, and can't get more later, which is why an app is started again when someone opens it.

Only `byo-background` may ask `?wake`, see [`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).
