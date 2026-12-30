//! Character Map and the characters service, running in a single WASM instance.
use byo::Command;
use byo_character_map::Embedded;
use byo_characters::embedded::Characters;
use byo_runtime::Frames;
mod common;

struct App {
    map: Embedded,
    service: Characters,
}

impl Default for App {
    fn default() -> Self {
        Self::new("")
    }
}

impl App {
    fn new(saved: &str) -> Self {
        Self {
            map: Embedded::default(),
            service: Characters::new("chars", "unicode", saved),
        }
    }

    fn start(&mut self) -> Vec<Command> {
        self.map.update(self.service.announce());
        self.flush(vec![])
    }

    fn update(&mut self, command: Command) -> Vec<Command> {
        let out = self.service.input(command, |cmd| self.map.update(cmd));
        self.flush(out)
    }

    // Service replies can cause more app frames before the next paint.
    fn flush(&mut self, mut out: Vec<Command>) -> Vec<Command> {
        loop {
            let bytes = self.map.drain();
            if bytes.is_empty() {
                return out;
            }
            Frames::default().feed(&bytes, |frame| {
                for cmd in frame.expect("valid Character Map frame") {
                    self.service
                        .expand(cmd, &mut out, |event| self.map.update(event));
                }
            });
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn initialize() {
    common::initialize(|input| App::new(input.splitn(3, '\n').nth(2).unwrap_or_default()));
}

fn main() {
    common::start();
}
