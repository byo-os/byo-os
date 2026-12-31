//! Reading what the orchestrator says.

use std::cell::Cell;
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

/// The same from the input that a program was given, see [`byo::pipes`]
pub fn read_from(input: impl Read, mut f: impl FnMut(Vec<Command>)) {
    read_while(input, |commands| {
        f(commands);
        true
    });
}

/// The same until the input ends, or `f` doesn't want any more
pub fn read_while(mut input: impl Read, mut f: impl FnMut(Vec<Command>) -> bool) {
    let goes_on = Cell::new(true);
    let mut scanner = Scanner::new();
    let mut reader = Reader(|commands| {
        // Several can come at once.
        if goes_on.get() {
            goes_on.set(f(commands));
        }
    });
    let mut buffer = vec![0; 65536];
    while goes_on.get() {
        match input.read(&mut buffer) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_stop_before_the_end() {
        let input = b"\x1b_B!press 0 a\x1b\\\x1b_B!press 1 b\x1b\\\x1b_B!press 2 c\x1b\\";
        let mut count = 0;
        read_from(&input[..], |_| count += 1);
        assert_eq!(count, 3);
        let mut count = 0;
        read_while(&input[..], |_| {
            count += 1;
            count < 2
        });
        assert_eq!(count, 2);
    }
}
