fn main() {
    byo::pipes::main("widget-timer", |io, _| {
        byo_kit::widgets::run(io, "timer", byo_widgets_tiny::timer::Provider::default())
    });
}
