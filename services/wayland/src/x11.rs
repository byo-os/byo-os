//! What Smithay's window manager leaves out, over a connection of our own.

use smithay::xwayland::X11Surface;
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, Gravity};
use x11rb::rust_connection::RustConnection;

pub struct Connection {
    x11: RustConnection,
    compound_text: u32,
}

impl Connection {
    pub fn new(display: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let (x11, _) = RustConnection::connect(Some(&format!(":{display}")))?;
        let compound_text = x11.intern_atom(false, b"COMPOUND_TEXT")?.reply()?.atom;
        Ok(Self { x11, compound_text })
    }

    /// Prepare a window for getting a frame. LibreOffice wants its own to stay where they are
    /// on the screen when what they are in moves, so they would leave their frame.
    pub fn prepare(&self, window: &X11Surface) -> Result<(), ReplyError> {
        let gravity = ChangeWindowAttributesAux::new().win_gravity(Gravity::NORTH_WEST);
        // It has to be done before the window manager goes on, so wait for it.
        let done = self
            .x11
            .change_window_attributes(window.window_id(), &gravity)?;
        self.x11.flush()?;
        done.check()
    }

    /// The title, if it has the encoding that Smithay doesn't know.
    pub fn title(&self, window: &X11Surface) -> Option<String> {
        let (id, name) = (window.window_id(), AtomEnum::WM_NAME);
        let title = self
            .x11
            .get_property(false, id, name, AtomEnum::ANY, 0, 2048);
        let title = title.ok()?.reply().ok()?;
        (title.type_ == self.compound_text).then(|| compound_text(&title.value))
    }
}

/// Decode the parts that are Latin-1 or UTF-8. Hardly anything has others these days.
fn compound_text(mut text: &[u8]) -> String {
    let mut decoded = String::new();
    while !text.is_empty() {
        if let Some(rest) = text.strip_prefix(b"\x1b%G") {
            let end = rest.windows(3).position(|w| w == b"\x1b%@");
            decoded += &String::from_utf8_lossy(&rest[..end.unwrap_or(rest.len())]);
            text = end.map_or(&[], |end| &rest[end + 3..]);
        } else if text[0] == 0x1b {
            // Another character set: up to three more bytes say which.
            let end = text[1..].iter().position(|b| (0x30..0x7f).contains(b));
            text = end.map_or(&[], |end| &text[end + 2..]);
        } else {
            decoded.push(char::from(text[0]));
            text = &text[1..];
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::compound_text;

    #[test]
    fn titles() {
        assert_eq!(compound_text(b"Caf\xe9"), "Café");
        assert_eq!(
            compound_text("A \x1b%G—\x1b%@ B\x1b-A c".as_bytes()),
            "A — B c"
        );
        assert_eq!(compound_text(b"\x1b"), "");
    }
}
