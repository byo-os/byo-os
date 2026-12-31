fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("licenses", byo_licenses::run);
}
