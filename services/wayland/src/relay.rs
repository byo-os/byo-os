//! Between Smithay's window manager and Xwayland.
//!
//! Smithay puts each X11 window into another one, which is always opaque. So everything that is
//! see-through would be black, such as the corners of windows and terminals. The request for
//! that other window is changed here, to have the same depth as the one that goes into it.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ColormapAlloc, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

const CREATE_WINDOW: u8 = 1;
const GET_GEOMETRY: u8 = 14;
const REPLY: u8 = 1;
const GENERIC_EVENT: u8 = 35;

/// Bits of what `CreateWindow` can set. The values come in this order.
const BACK_PIXEL: u32 = 1 << 1;
const BORDER_PIXEL: u32 = 1 << 3;
const EVENT_MASK: u32 = 1 << 11;
const COLORMAP: u32 = 1 << 13;

/// What windows with transparency need.
#[derive(Clone, Copy)]
struct Alpha {
    visual: u32,
    colormap: u32,
}

#[derive(Default)]
struct Known {
    /// The numbers of the requests for the geometry of a window that have no answer yet.
    asked: VecDeque<u16>,
    /// The depth of the last one. It is the window that is about to be put into another.
    depth: u8,
    alpha: Option<Alpha>,
}

/// Returns the socket for the window manager.
pub fn start(server: UnixStream, display: u32) -> io::Result<UnixStream> {
    let (ours, theirs) = UnixStream::pair()?;
    server.set_nonblocking(false)?;
    let known = Arc::new(Mutex::new(Known::default()));
    let (from, to) = (ours.try_clone()?, server.try_clone()?);
    let shared = known.clone();
    run("x11-requests", move || requests(from, to, &shared))?;
    run("x11-events", move || events(server, ours, display, &known))?;
    Ok(theirs)
}

fn run(name: &str, f: impl FnOnce() -> io::Result<()> + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            if let Err(e) = f() {
                tracing::debug!("the connection to Xwayland has ended: {e}");
            }
        })?;
    Ok(())
}

/// Ends both directions.
struct Ends<'a>(&'a UnixStream, &'a UnixStream);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
        let _ = self.1.shutdown(Shutdown::Both);
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_ne_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Copy the rest of something that is longer than what we look at.
fn copy(from: &mut impl Read, to: &mut impl Write, count: u64) -> io::Result<()> {
    match io::copy(&mut from.take(count), to)? == count {
        true => Ok(()),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

fn requests(from: UnixStream, to: UnixStream, known: &Mutex<Known>) -> io::Result<()> {
    let _ends = Ends(&from, &to);
    let (mut from, mut to) = (io::BufReader::new(&from), &to);
    // Who the client is, with a name and data to prove it.
    let mut setup = [0; 12];
    from.read_exact(&mut setup)?;
    to.write_all(&setup)?;
    let padded = |at| u64::from(u16_at(&setup, at)).next_multiple_of(4);
    copy(&mut from, &mut to, padded(6) + padded(8))?;
    let mut number = 0u16;
    loop {
        let mut head = [0; 4];
        from.read_exact(&mut head)?;
        number = number.wrapping_add(1);
        let words = u16_at(&head, 2);
        if words == 0 {
            // A large one. Its length comes next.
            let mut length = [0; 4];
            from.read_exact(&mut length)?;
            to.write_all(&head)?;
            to.write_all(&length)?;
            let rest = u64::from(u32::from_ne_bytes(length)).saturating_sub(2) * 4;
            copy(&mut from, &mut to, rest)?;
            continue;
        }
        let mut request = vec![0; usize::from(words) * 4];
        request[..4].copy_from_slice(&head);
        from.read_exact(&mut request[4..])?;
        let mut known = known.lock().expect("nobody panics with it");
        match request[0] {
            GET_GEOMETRY => known.asked.push_back(number),
            CREATE_WINDOW if known.depth == 32 => {
                if let Some(alpha) = known.alpha {
                    add_alpha(&mut request, alpha);
                }
            }
            _ => {}
        }
        drop(known);
        to.write_all(&request)?;
    }
}

/// Let the window be see-through if it would get the depth of the screen otherwise.
fn add_alpha(request: &mut Vec<u8>, alpha: Alpha) {
    // The depth and visual are 0 if they are those of the parent.
    let is_plain = request.len() == 36
        && request[1] == 0
        && u32_at(request, 24) == 0
        && u32_at(request, 28) == EVENT_MASK;
    if !is_plain {
        return;
    }
    let events = u32_at(request, 32);
    request[1] = 32;
    request.truncate(24);
    let mask = BACK_PIXEL | BORDER_PIXEL | EVENT_MASK | COLORMAP;
    for value in [alpha.visual, mask, 0, 0, events, alpha.colormap] {
        request.extend(value.to_ne_bytes());
    }
    let words = (request.len() / 4) as u16;
    request[2..4].copy_from_slice(&words.to_ne_bytes());
}

fn events(from: UnixStream, to: UnixStream, display: u32, known: &Mutex<Known>) -> io::Result<()> {
    let _ends = Ends(&from, &to);
    let (mut from, mut to) = (io::BufReader::new(&from), &to);
    // About the server.
    let mut setup = [0; 8];
    from.read_exact(&mut setup)?;
    to.write_all(&setup)?;
    copy(&mut from, &mut to, u64::from(u16_at(&setup, 6)) * 4)?;
    // The color map exists as long as this.
    let mut connection: Option<Option<RustConnection>> = None;
    loop {
        let mut head = [0; 32];
        from.read_exact(&mut head)?;
        let depth = head[1];
        if head[0] == REPLY {
            let number = u16_at(&head, 2);
            let is_it = |known: &mut Known| {
                // Those before it have failed.
                let place = known.asked.iter().position(|n| *n == number);
                place.map(|i| known.asked.drain(..=i)).is_some()
            };
            let is_it = is_it(&mut known.lock().expect("nobody panics with it"));
            // It has to be now, as the window manager will have the server for itself.
            if is_it && depth == 32 && connection.is_none() {
                let result = alpha_of(display)
                    .inspect_err(|e| tracing::warn!("X11 windows won't be see-through: {e}"));
                let (x11, alpha) = result.ok().unzip();
                connection = Some(x11);
                known.lock().expect("nobody panics with it").alpha = alpha;
            }
            if is_it {
                known.lock().expect("nobody panics with it").depth = depth;
            }
        }
        to.write_all(&head)?;
        if matches!(head[0] & 0x7f, REPLY | GENERIC_EVENT) {
            copy(&mut from, &mut to, u64::from(u32_at(&head, 4)) * 4)?;
        }
    }
}

fn alpha_of(display: u32) -> Result<(RustConnection, Alpha), Box<dyn std::error::Error>> {
    let (x11, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
    let screen = &x11.setup().roots[screen];
    let mut depths = screen.allowed_depths.iter().filter(|d| d.depth == 32);
    let visual = depths.find_map(|d| d.visuals.first());
    let visual = visual.ok_or("there is no visual for it")?.visual_id;
    let colormap = x11.generate_id()?;
    x11.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual)?
        .check()?;
    Ok((x11, Alpha { visual, colormap }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_ne_bytes()).collect()
    }

    #[test]
    fn frames_are_changed() {
        let alpha = Alpha {
            visual: 70,
            colormap: 80,
        };
        let first = |depth, words: u16| {
            let words = words.to_ne_bytes();
            u32::from_ne_bytes([CREATE_WINDOW, depth, words[0], words[1]])
        };
        // The window, its parent, place, size, and class.
        let of_all = [11, 12, 13, 14, 15];
        let mut frame = words(&[first(0, 9)]);
        frame.extend(words(&of_all));
        let start = frame.clone();
        frame.extend(words(&[0, EVENT_MASK, 99]));
        add_alpha(&mut frame, alpha);
        let mut expected = words(&[first(32, 12)]);
        expected.extend(words(&of_all));
        expected.extend(words(&[70, 0x280a, 0, 0, 99, 80]));
        assert_eq!(frame, expected);

        // This one has a visual already.
        let mut other = start;
        other.extend(words(&[5, EVENT_MASK, 99]));
        let before = other.clone();
        add_alpha(&mut other, alpha);
        assert_eq!(other, before);
    }
}
