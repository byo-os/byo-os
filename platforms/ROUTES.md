# Routes

Where someone is in an app has a name, such as `/notes/Work/ideas.md`. It is the address in a browser, what a link to that place has, and what other devices go on with. The app says it with the
`navigation-view` that shows it:

```
+navigation-view split route="/notes/Work/ideas.md" panes=both { ::sidebar { … } … }
```

| Prop | |
|---|---|
| `route` | Where it is now. If it changes, someone has gone somewhere |
| `route-part` | Which part of an address it is: `path` if it doesn't say, `query` or `fragment` |
| `name` | With `query`, what comes after the last `/` in it is the key: `name=org.byo.Notes/info` with `route=history` is `?info=history`. Without a `name`, it is the ID |
| `private` | It is only for the layout, or nobody else should know where someone is. There is no route |

Each `navigation-view` has either `route` or `private`. Otherwise, the controls daemon warns once, in debug builds and in sessions for one app.

A route for the path begins with `/`, and `/` alone is where the app begins. Its parts are encoded as in a URL, so a name can have a `/` in it. Use IDs or names that stay the same, not numbers of rows. It doesn't depend on the
width of the window: selecting what is shown next to a list is a step, but the same page is no other one because there is less space. What is typed, sorted or filtered isn't in it, nor what others shouldn't read, as addresses are
kept in histories.

## Going somewhere

```
!navigate 3 split route="/notes/Work"
!ack navigate 3 handled=true
```

The app gets this if someone goes back or forward in a browser, or changes the address there. It shows that place, and says `route` again, which can be another one if what was asked for has moved. With `handled=false`, it stays
where it is, such as if there is nothing with that name, and the address follows. `!back` is as always: that is about the pages of a `navigation-view`, not about what someone has seen before.

A browser gets a new entry in its history if `route` changes after someone has pressed something. If the app changes it by itself, because a file was renamed, for example, the entry is only corrected.

## The same address elsewhere

An app has a scheme of its own, with its program as the name: `byo-notes:/notes/Work/ideas.md`. It says so with `schemes` in its [`app.toml`](tool/APPS.md), and gets such a link as `!open url=…`, or as an argument when it is
started. Both go the same way as `!navigate`. Only `path` can be in it.

An [`activity`](../services/together/TOGETHER.md) has the route as its `state`, so `!continue` goes the same way, too.

## In Rust

```rust
split_at(page, "org.byo.Notes", 240, Route::At(&route), side, rest);   // or Route::Private
```

`byo_kit::routes` has `of` to make one from its parts, `parts` to take one apart, and `in_url` for links. [Notes](../apps/notes/src/lib.rs) has one function that makes the route from what is shown, and one that goes to a route, and all of the
above only call these.

## For compositors

The controls daemon puts `route`, `route-part` and `route-name` (the key) on the view that it draws for a `navigation-view`. A compositor that has an address, a title or a menu for that sends `!navigate` to this view, and the
daemon passes it on, and the answer back. Others ignore these props.
