# GTK4 host

Install GTK4 development files (`libgtk-4-dev` on Debian). The GTK feature is
optional so the rest of the workspace builds without the SDK.

```sh
cargo run -p byo-gtk --features gtk --example tally-gtk
cargo run -p byo-gtk --features gtk --example tally-gtk -- --web
```

The second command requests fullscreen for the main GTK window. Try adding
a few steps and pressing Reset. The confirmation stays a separate modal
window. Closing that window sends the same BYO close event as pressing
Escape in the web example.

The [app](../../examples/tally/mod.rs) is shared with [BYO Web](../web).
GTK runs on the main thread. The host keeps native widgets by object ID,
updates their properties and orders children using the runtime tree.
GtkBox owns layout and measurement. A parented app-window is a transient
GTK window, and modal or sheet makes it modal. The main window closes
using GTK's default behavior.

This first adapter supports one primary window, dialogs, buttons, labels,
boxes and a subset of size, spacing and text classes. Layers currently use
boxes. Use stable widget types and parent-window relationships for each ID.
Applications must remove their dialogs when the user requests close.
It requires the GTK runtime libraries on the host.

Run the shared [Calculator](../../apps/calculator/src/portable.rs) with
`cargo run -p byo-gtk --features gtk --example calculator-gtk`. Append
`-- --web` for fullscreen. Its toolbar uses a menu button and popover,
an entry accepts expressions, and Display opens a dialog with a scale and
check button. Programmer mode uses hexadecimal. The portable UI omits the
desktop history browser, persistence and clipboard integration.

Run the native interaction test under a display or Xvfb.

```sh
xvfb-run -a cargo test -p byo-gtk --features gtk -- --ignored
```

The [Trail guide](../NAVIGATION.md) demonstrates adaptive list and detail
panes, the native Back button and keyboard navigation.
