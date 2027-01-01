fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    byo::pipes::main("control-gallery", byo_control_gallery::run);
}
