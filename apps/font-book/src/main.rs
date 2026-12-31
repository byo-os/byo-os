fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("font-book", byo_font_book::run);
}
