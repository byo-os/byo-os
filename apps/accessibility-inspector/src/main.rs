fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("accessibility-inspector", byo_accessibility_inspector::run);
}
