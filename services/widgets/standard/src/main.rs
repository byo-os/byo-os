fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("widgets-standard", byo_widgets_standard::run);
}
