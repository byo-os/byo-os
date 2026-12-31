use std::io;

use byo_character_map::Map;
use byo_kit::out::SharedOut;

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let url = std::env::args().nth(1);
    let mut map = Map::start(SharedOut::new(io::stdout()), url.as_deref());
    byo_kit::input::read(|commands| {
        if !commands.into_iter().all(|c| map.update(c)) {
            std::process::exit(0);
        }
    });
}
