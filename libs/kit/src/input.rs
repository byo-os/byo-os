//! Reading what the orchestrator says.

use std::io::{self, Read};

use byo::Command;
use byo::parser::parse;
use byo::scanner::{Handler, Scanner};

struct Reader<F>(F);

impl<F: FnMut(Vec<Command>)> Handler for Reader<F> {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                crate::formats::hear(&commands);
                crate::opening::hear(&commands);
                (self.0)(commands);
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

/// Read commands from stdin until it ends, which is when the program should, too.
pub fn read(f: impl FnMut(Vec<Command>)) {
    read_from(io::stdin(), f);
}

/// Read a dedicated channel when several controllers share one process.
pub fn read_from(mut stream: impl Read, f: impl FnMut(Vec<Command>)) {
    let mut scanner = Scanner::new();
    let mut reader = Reader(f);
    let mut buffer = vec![0; 65536];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => scanner.feed(&buffer[..count], &mut reader),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::error!("can't read stdin: {e}");
                break;
            }
        }
    }
}
