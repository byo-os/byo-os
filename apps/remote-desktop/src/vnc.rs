//! Computers with a VNC server, such as Macs. `byo-rfb` talks to them.

use std::collections::VecDeque;
use std::io;
use std::net::{TcpStream, ToSocketAddrs as _};
use std::path::PathBuf;
use std::time::Duration;

use byo::Prop;
use byo::memory::Shared;
use byo_rfb::{Client, Cursor, Event, Options, Problem, Surface, Transport};

use crate::computers::Computer;
use crate::ssh::{self, Errors, Why};
use crate::thumb::Thumb;

pub const PORT: u16 = 5900;

const TIMEOUT: Duration = Duration::from_secs(15);

/// `delta-y` of one step of a wheel
const STEP: f64 = 20.0;

/// So many pictures of pointers are kept for a compositor that is about to read them.
const KEPT: usize = 4;

pub enum News {
    /// There is a connection. What it says can come before this.
    There(Client, Errors),
    Said(Event),
    /// There never was one.
    Failed(Why),
}

/// Begin to connect. Nothing here waits. `door` is where `ssh` asks for a password.
pub fn start(
    computer: Computer,
    door: PathBuf,
    tell: impl Fn(News) + Clone + Send + Sync + 'static,
) {
    std::thread::spawn(move || {
        let errors = Errors::default();
        let transport = match computer.ssh {
            true => through_ssh(&computer, &door, &errors),
            false => connect(computer.host(), computer.port.unwrap_or(PORT)),
        };
        match transport {
            Ok(transport) => {
                let options = Options {
                    has_clipboard: true,
                    ..Options::default()
                };
                let say = tell.clone();
                let client = Client::connect(transport, options, move |e| say(News::Said(e)));
                tell(News::There(client, errors));
            }
            Err(why) => tell(News::Failed(why)),
        }
    });
}

fn through_ssh(
    computer: &Computer,
    door: &std::path::Path,
    errors: &Errors,
) -> Result<Transport, Why> {
    let mut command = ssh::tunnel(computer);
    ssh::prepare(&mut command, door);
    let mut child = command.spawn().map_err(|e| {
        tracing::error!("can't start ssh: {e}");
        Why::NoSsh
    })?;
    if let Some(stderr) = child.stderr.take() {
        errors.collect(stderr);
    }
    Transport::child(child).map_err(|_| Why::Other)
}

fn connect(host: &str, port: u16) -> Result<Transport, Why> {
    let all = (host, port).to_socket_addrs().map_err(|e| {
        tracing::info!("can't find {host}: {e}");
        Why::Unknown
    })?;
    let mut why = Why::Unknown;
    for address in all {
        match TcpStream::connect_timeout(&address, TIMEOUT).and_then(Transport::tcp) {
            Ok(transport) => return Ok(transport),
            Err(e) => {
                tracing::info!("can't connect to {address}: {e}");
                why = reason(&e);
            }
        }
    }
    Err(why)
}

fn reason(e: &io::Error) -> Why {
    match e.kind() {
        io::ErrorKind::ConnectionRefused => Why::Refused,
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Why::Silent,
        io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => Why::Unreachable,
        _ => Why::Other,
    }
}

pub struct Vnc {
    client: Client,
    errors: Errors,
    surface: Surface,
    /// What is held, as VNC has it
    buttons: u8,
    at: (f64, f64),
    /// Parts of steps of the wheel
    rest: (f64, f64),
    cursors: VecDeque<Shared>,
    cursor: u64,
}

impl Vnc {
    pub fn new(client: Client, errors: Errors) -> Self {
        Self {
            client,
            errors,
            surface: Surface::default(),
            buttons: 0,
            at: (0.0, 0.0),
            rest: (0.0, 0.0),
            cursors: VecDeque::new(),
            cursor: 0,
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The props of the `buffer`, if there is something new
    pub fn show(&mut self) -> Option<Vec<Prop>> {
        self.surface.show(self.client.picture())
    }

    pub fn released(&mut self, props: &[Prop]) -> Option<Vec<Prop>> {
        let frame = byo_kit::props::number(props, "frame").unwrap_or(0.0) as u64;
        match self.surface.released(frame) {
            true => self.show(),
            false => None,
        }
    }

    /// In pixels of the picture
    pub fn point(&mut self, at: (f64, f64)) {
        self.at = at;
        self.client.point(at.0, at.1, self.buttons);
    }

    /// `button` is as in our events.
    pub fn press(&mut self, button: u8, is_down: bool) {
        // Left, middle and right are in the same order there. It has no more.
        if button > 2 {
            return;
        }
        let bit = 1 << button;
        self.buttons = if is_down {
            self.buttons | bit
        } else {
            self.buttons & !bit
        };
        self.point(self.at);
    }

    /// As in `!scroll`
    pub fn scroll(&mut self, x: f64, y: f64) {
        self.rest = (self.rest.0 - x / STEP, self.rest.1 - y / STEP);
        let (right, down) = (self.rest.0.trunc(), self.rest.1.trunc());
        self.rest = (self.rest.0 - right, self.rest.1 - down);
        if (right, down) != (0.0, 0.0) {
            self.client
                .scroll(self.at, self.buttons, right as i32, down as i32);
        }
    }

    pub fn release(&mut self) {
        self.client.release_all();
        if self.buttons != 0 {
            self.buttons = 0;
            self.point(self.at);
        }
    }

    /// The props of a `buffer` with the pointer, and what `cursor` has to be then
    pub fn pointer(&mut self, cursor: &Cursor, id: &str) -> Option<(Vec<Prop>, String)> {
        self.cursor += 1;
        let (shared, props, value) = cursor.buffer(id, self.cursor)?;
        self.cursors.push_back(shared);
        if self.cursors.len() > KEPT {
            self.cursors.pop_front();
        }
        Some((props, value))
    }

    pub fn thumb(&self) -> Option<Thumb> {
        let ((width, height), bytes) = self.client.picture().copy();
        let pixel = |at: usize| match bytes.get(at * 4..at * 4 + 4) {
            Some(b) => u32::from_le_bytes([b[0], b[1], b[2], 0]),
            None => 0,
        };
        Thumb::of((width as usize, height as usize), pixel)
    }

    /// Why it has ended. What `ssh` says is better than that there is nothing more.
    pub fn why(&self, problem: Option<Problem>) -> Why {
        match (Why::read(&self.errors.text()), problem) {
            (Why::Other, Some(Problem::Lost(_)) | None) => Why::Other,
            (Why::Other, Some(problem)) => Why::Vnc(problem.to_string()),
            (why, _) => why,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_there_is_nothing() {
        let error = io::Error::from(io::ErrorKind::ConnectionRefused);
        assert_eq!(reason(&error), Why::Refused);
        assert_eq!(reason(&io::Error::other("x")), Why::Other);
    }
}
