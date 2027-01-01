fn main() {
    byo::pipes::main("widget-moon", |io, _| {
        byo_kit::widgets::run(io, "moon", byo_widgets_tiny::moon::Provider)
    });
}
