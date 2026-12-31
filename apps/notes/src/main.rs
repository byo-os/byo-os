fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("notes", byo_notes::run);
}
