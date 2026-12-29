fn main() {
    let mut app = byo_calculator::portable::App::default();
    let web = std::env::args().any(|arg| arg == "--web");
    byo_qt::run(app.start(), move |event| app.update(event), web);
}
