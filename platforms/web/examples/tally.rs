#[path = "../../../examples/tally/mod.rs"]
mod tally;
use tally::Tally as App;
mod common;

fn main() {
    common::start();
}
