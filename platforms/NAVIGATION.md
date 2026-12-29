# Mapping BYO navigation to platform hosts

Design proposal. The portable hosts do not yet implement these bindings.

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

## Native hosts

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

## Browser

Seed the current entry with history.replaceState. Call history.pushState
once per accepted forward destination. Use popstate to restore the target
route for Back, Forward and multi-entry jumps without pushing again.
For an in-app Back button traverse history only when the previous entry is
known to belong to the app. A direct deep link can instead replace the
current entry with its parent. Track entry indices within the app session
so a rejected traversal can be reversed once without a feedback loop.
Browser traversal has already happened when popstate fires.

Test cancellation, nested Back, rotation, direct loads, Forward after Back,
and choosing a different message after Back on each applicable host.
