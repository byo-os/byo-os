fn main() {
    byo::pipes::main("widget-word", |io, _| {
        byo_kit::widgets::run(io, "word", byo_widgets_tiny::word::Provider)
    });
}
