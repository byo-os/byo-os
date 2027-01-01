//! Wakes apps now and then while nobody uses them, so that they can get news. See `BACKGROUND.md`.

fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("background", byo_background::run);
}
