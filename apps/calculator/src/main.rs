use std::io;

use byo_calculator::app::App;
use byo_kit::out::SharedOut;

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "calculator".into());
    let mut app = App::open(SharedOut::new(io::stdout()), client);
    byo_kit::input::read(|commands| {
        if !commands.into_iter().all(|c| app.update(c)) {
            std::process::exit(0);
        }
    });
}
