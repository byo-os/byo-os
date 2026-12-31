# Mapping BYO navigation to platform hosts

## Available on GTK4, Qt Quick and the web

Run the [shared trail guide](../examples/trails/mod.rs) from the workspace root.

```sh
cargo run -p byo-gtk --features gtk --example trails-gtk
cargo run -p byo-qt --features qt --example trails-qt
npm ci --prefix platforms/web
python3 platforms/web/build.py trails
```

Open `target/trails.html` in a browser. Select a trail, resize the window,
and try Back and Forward. Append `#/ridge` to start on Sunset Ridge.

All three hosts group `::sidebar` separately from content. At 672 logical pixels
of available navigation width they show both panes. Below that threshold
`showing` selects a pane. The shared runtime also honors `panes`,
`first=content` and `can-go-back=false`. An inline Back button sends
`!back` and waits for the app to change the view. Ctrl+[ works with focus
inside the view, and GTK and Qt accept Alt+Left.

## Transitions and Back gestures

On compact views a change of page slides in the selected pane. GTK uses
GtkStack and the browser uses Web Animations. Both respect the platform
animation preference. Qt animates a scene graph translation unless
`BYO_REDUCED_MOTION=1` is set. Width changes switch layouts without a slide.

Start a rightward drag within 24 logical pixels of the page edge. The
shared Rust policy rejects vertical motion and requires one third of the
width, bounded to 48–160 pixels, at release. The browser previews the
previous pane without making its controls interactive. GTK shows drag
progress and switches the stack only on acceptance. Qt tracks the drag
with the current pane. In all three hosts, pointer
cancellation and short drags leave the route unchanged. Only a completed
gesture sends `!back`. The app must still acknowledge it with a new view
state. System-wide gestures can take precedence over page gestures.

## Named navigators

A portable `navigation-view` with a stable `name` and a nonempty `route` has a
history and an address. Without a `route`, it works as on the desktop, and has
neither. Names are unique within the mounted runtime. Use letters, digits,
dots, underscores and hyphens. The view's object ID still addresses BYO
commands. Moving the view, adding a sibling or switching panes does not
change its URL.

```byo
+navigation-view mail name=primary route="/mail/inbox/42"
+navigation-view messages name=chat route="alice"
+navigation-view auth name=authentication route="verify" private
```

The public URL is `#/mail/inbox/42?chat=alice`. Use an absolute path for
`primary`. Other public names become query keys, with `/` representing the
closed or default destination and omitted from the query. Reserve those
keys for the navigator. The web host preserves unrelated query parameters.
Set `data-routing="path"` on the mount for `/mail/inbox/42?chat=alice` when
the server serves the app at every deep link. Local files use fragment URLs.

A private navigator keeps a local stack. Its name and route are excluded
from browser routing and browser restoration. This does not hide text
rendered by the app. Treat all incoming routes as untrusted. Return the
canonical route and selection together in response to `!byo.navigate`.
The trail guide maps unknown paths to the index. Try `#/ridge?tips=gear`.

## Opening a link on desktop

Pass the same destination to either native Trail Guide. Quote it so the
shell leaves query parameters intact. Add `--web` to open fullscreen.

```sh
cargo run -p byo-qt --features qt --example trails-qt -- '--route=/ridge?tips=gear'
cargo run -p byo-gtk --features gtk --example trails-gtk -- '--route=#/ridge?tips=gear'
```

Enable the runtime's `links` feature and use `links::launch` to prepare
the initial batch. This gives the app a chance to canonicalize aliases
before the first frame. For a running app use `Runtime::link_events` and
apply the replies together. The primary request comes first, followed by
changed secondary views in name order. Missing query keys reset their
views to `/`. The first value for each key wins. Unknown keys, disabled
views and private views receive no request.

These helpers take an app-relative path or fragment. The embedding host
is responsible for OS link registration, checking the scheme and origin
of a full URL and extracting its local destination.

## Choosing a history operation

```byo
+navigation-view mail name=primary route="/mail" history=navigate
@navigation-view mail route="/mail/42" operation=push
@navigation-view mail route="/mail/43" operation=replace
@navigation-view mail route="/mail"
```

`history` sets a default of `navigate`, `push` or `replace`. An explicit
`operation` applies only to the route write in the same command. Each batch
commits the last route write per view. Repainting the current destination
without an operation is idempotent.

| Operation | Logical stack effect |
| --- | --- |
| navigate (default) | Return to the nearest matching entry or push a new one |
| push | Always allocate a distinct entry, even at the current route |
| replace | Replace the top entry |
| pop | Require the supplied route to be the preceding entry and remove the top |
| pop-to | Return to the nearest matching entry, failing if absent |
| reset | Start a new stack at the supplied route |

`Runtime::try_apply` rejects invalid batches atomically. Inspect the logical
stack with `runtime.routes().stack(name)`. The app owns page content and
chooses the destination when handling `!back`. The hosts do not save
arbitrary page data or scroll positions.

One browser history entry represents all public destinations in a batch.
Reset starts a new logical history by replacing the current browser entry.
Browsers still allow Back to earlier entries. An all-replace batch replaces
the current entry. Explicit push forces a new entry. Otherwise the host
can traverse to a known matching snapshot without undoing changes to other
navigators. The last 50 URL snapshots are tracked for this purpose. Browser
Back and Forward restore destinations without pushing another entry.
The bridge also retains up to 50 public stack checkpoints, each with the
last 50 entries per navigator. Same-URL pushes have distinct identities.
The app validates the target first. Only matching public destinations can
restore a checkpoint. Reloads and expired checkpoints fall back to the URL.
Private stacks are never rewound by public history traversal.
Asynchronous vetoes, integrated toolbar titles, tab mode, interactive native page previews
and mobile bindings remain future work.

## Shared model

[BYO navigation-view](../services/controls/CONTROLS.md) already describes
sidebar and content panes. Nested pairs can represent folders → messages →
message. A phone might show one page at a time and a tablet all three.
Changing the available width should never create a history entry.

The app owns the selection and sets `showing`. A host can infer which
panes are visible, but needs stable app-provided route keys to distinguish
two different messages in the same pane. For example, the route
`/inbox/message/42` should also work after reloading without any prior
widget IDs. The app needs a way to restore a route, including its selection,
for deep links and Forward. This is an extension to the existing protocol.

## Proposed mobile hosts

- **iOS** — Use UISplitViewController for columns and UINavigationController
  for a collapsed stack. Keep controllers keyed by destination. Reconcile
  the visible stack after an interactive pop finishes. A cancelled swipe
  leaves the BYO selection alone.
- **Android** — Use Jetpack Navigation's NavController for destinations.
  Material 3 Adaptive's ListDetailPaneScaffold can lay out the current
  selection. Give one component ownership of Back to avoid popping both a
  pane and the route stack. Integrate predictive Back through AndroidX
  Back handling, preview during the gesture and commit on completion.

Dismiss a modal first. Otherwise send one `!back` to the innermost eligible
navigation view, respect `can-go-back`, and reconcile with the app's reply.
Suppress callbacks caused by applying that reply. If the app declines the
transition, restore the previous presentation. At the root let the system
handle Back.
