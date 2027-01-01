fn main() {
    byo::pipes::main("widget-photo", |io, _| {
        byo_kit::widgets::run(io, "photo", byo_widgets_tiny::photo::Provider)
    });
}
