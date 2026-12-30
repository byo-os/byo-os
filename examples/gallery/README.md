# Control gallery

Every host runs the same [print settings example](mod.rs). Review opens
a modal summary and does not submit a print job. Compare the native
widgets, browser controls and desktop controls daemon with identical
state and action sequences.

```sh
cargo run -p byo-gtk --features gtk --example gallery-gtk
cargo run -p byo-qt --features qt --example gallery-qt
npm ci --prefix platforms/web
python3 platforms/web/build.py gallery
cargo build -p byo-runtime --example gallery-desktop
cargo test -p byo-runtime --example gallery-desktop
```

Open `target/gallery.html` in a browser. For the desktop, launch the
`target/debug/examples/gallery-desktop` executable from inside a BYO session.
It reads and writes BYO frames over standard input and output.

1. Choose A5, Best and Grayscale. Set Copies to 5, leave Two-sided
   enabled and add a cover. The tray should show 35 of 48 sheets.
2. Turn off Two-sided. The tray fills, the shortage is 17 sheets
   and Review settings becomes unavailable.
3. Re-enable Two-sided, adjust Scale and open Review settings. Check
   the document name, copies, scale, paper, quality, ink and sides.
4. Close the dialog. Reset should return to 4 copies, 90% scale and
   24 sheets. An empty document name also disables Review settings.
