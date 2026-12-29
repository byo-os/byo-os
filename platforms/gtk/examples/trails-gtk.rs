#[path = "../../../examples/trails/mod.rs"]
mod trails;

fn main() {
    let mut trails = trails::App;
    let web = std::env::args().any(|arg| arg == "--web");
    byo_gtk::run(trails.start(), move |event| trails.update(event), web);
}
