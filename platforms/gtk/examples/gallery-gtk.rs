#[path = "../../../examples/gallery/mod.rs"]
mod gallery;

fn main() {
    let mut app = gallery::App::default();
    let web = std::env::args().any(|arg| arg == "--web");
    byo_gtk::run(app.start(), move |event| app.update(event), web);
}
