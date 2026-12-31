//! What goes through stdin and stdout, taken apart and put together again.

use byo::Command;
use byo::scanner::{Handler, Scanner};

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Commands(Vec<Command>),
    /// Kitty graphics, without the escape sequence around them
    Graphics(Vec<u8>),
    /// Everything else, for terminals
    Text(Vec<u8>),
}

impl Part {
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Commands(commands) => out.extend(byo_buffer_feeds::written(commands)),
            Self::Graphics(payload) => {
                out.extend(b"\x1b_G");
                out.extend(payload);
                out.extend(b"\x1b\\");
            }
            Self::Text(text) => out.extend(text),
        }
    }
}

pub fn written(parts: &[Part]) -> Vec<u8> {
    let mut out = Vec::new();
    parts.iter().for_each(|p| p.write(&mut out));
    out
}

#[derive(Default)]
pub struct Reader(Scanner);

struct Parts(Vec<Part>);

impl Handler for Parts {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| byo::parser::parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => self.0.push(Part::Commands(commands)),
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }

    fn on_kitty_gfx(&mut self, payload: &[u8]) {
        self.0.push(Part::Graphics(payload.to_vec()));
    }

    fn on_passthrough(&mut self, data: &[u8]) {
        match self.0.last_mut() {
            Some(Part::Text(text)) => text.extend(data),
            _ => self.0.push(Part::Text(data.to_vec())),
        }
    }
}

impl Reader {
    pub fn read(&mut self, data: &[u8]) -> Vec<Part> {
        let mut parts = Parts(Vec::new());
        self.0.feed(data, &mut parts);
        parts.0
    }
}
