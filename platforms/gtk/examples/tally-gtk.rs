#[path = "../../../examples/tally/mod.rs"]
mod tally;

fn main() {
    let mut tally = tally::Tally::default();
    let web = std::env::args().any(|arg| arg == "--web");
    byo_gtk::run(tally.start(), move |event| tally.update(event), web);
}
