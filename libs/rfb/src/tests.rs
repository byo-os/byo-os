//! A server that says what it should, without a network.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use byo::Prop;

use super::*;

struct Server(UnixStream);

impl Server {
    fn read(&mut self, count: usize) -> Vec<u8> {
        let mut bytes = vec![0; count];
        self.0.read_exact(&mut bytes).unwrap();
        bytes
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).unwrap();
    }

    /// The size and the name
    fn init(&mut self) {
        assert_eq!(self.read(1), [1]);
        self.write(&[0, 4, 0, 2]);
        self.write(&[0; 16]);
        self.write(&[0, 0, 0, 4]);
        self.write(b"Test");
        assert_eq!(self.read(4)[0], 0);
        self.read(16);
        let start = self.read(4);
        assert_eq!(start[0], 2);
        self.read(usize::from(start[3]) * 4);
        assert_eq!(self.read(10), [3, 0, 0, 0, 0, 0, 0, 4, 0, 2]);
    }

    fn rect(place: [u8; 4], encoding: i32, data: &[u8]) -> Vec<u8> {
        let mut rect: Vec<u8> = place.iter().flat_map(|side| [0, *side]).collect();
        rect.extend(encoding.to_be_bytes());
        rect.extend(data);
        rect
    }

    fn update(&mut self, rects: &[Vec<u8>]) {
        self.write(&[0, 0, 0, rects.len() as u8]);
        self.write(&rects.concat());
    }
}

fn connect(options: Options) -> (Client, Receiver<Event>, Server) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    theirs
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (sender, events) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let say = move |event| drop(sender.lock().unwrap().send(event));
    let client = Client::connect(Transport::unix(ours).unwrap(), options, say);
    (client, events, Server(theirs))
}

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn a_whole_connection() {
    let options = Options {
        is_local: true,
        is_qemu: true,
        has_clipboard: true,
    };
    let (client, events, mut server) = connect(options);
    server.write(b"RFB 003.008\n");
    assert_eq!(server.read(12), b"RFB 003.008\n");
    server.write(&[2, 2, 1]);
    assert_eq!(server.read(1), [1], "no password if there is a choice");
    server.write(&[0; 4]);
    server.init();
    let name = "Test".to_owned();
    assert_eq!(next(&events), Event::Connected { name });
    assert_eq!(next(&events), Event::Size(4, 2));

    let screens = [1, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
    server.update(&[
        Server::rect([1, 0, 2, 1], 0, &[1, 1, 1, 0, 2, 2, 2, 0]),
        Server::rect([0, 1, 2, 1], 1, &[0, 1, 0, 0]),
        Server::rect([0, 0, 0, 0], -258, &[]),
        Server::rect([0, 0, 4, 2], -308, &screens),
        // Two pixels, of which the second one can't be seen
        Server::rect([1, 0, 2, 1], -239, &[1, 2, 3, 0, 4, 5, 6, 0, 0b1000_0000]),
    ]);
    assert_eq!(next(&events), Event::CanResize);
    let Event::Cursor(cursor) = next(&events) else {
        panic!("there is a cursor");
    };
    assert_eq!(
        (cursor.hot, &cursor.bytes[..]),
        ((1, 0), &[1, 2, 3, 255, 0, 0, 0, 0][..])
    );
    assert_eq!(next(&events), Event::Picture);
    // Only what is new is asked for now.
    assert_eq!(server.read(2), [3, 1]);
    server.read(8);
    let (size, bytes) = client.picture().copy();
    assert_eq!(size, (4, 2));
    let first: Vec<u8> = bytes.chunks(4).map(|p| p[0]).collect();
    assert_eq!(first, [0, 1, 2, 0, 1, 2, 0, 0]);

    // The key goes up as what it went down as.
    client.press("A", "KeyA");
    client.release("KeyA");
    client.release("KeyA");
    let down = [255, 0, 0, 1, 0, 0, 0, 0x41, 0, 0, 0, 0x1e];
    assert_eq!(server.read(12), down);
    assert_eq!(server.read(12)[..4], [255, 0, 0, 0]);
    client.point(99.0, 1.5, 1);
    assert_eq!(server.read(6), [5, 1, 0, 3, 0, 1]);
    client.push(-1, 2, 0);
    assert_eq!(server.read(6), [5, 0, 0x7f, 0xfe, 0x80, 1]);
    client.resize(800, 5);
    let resize = server.read(24);
    assert_eq!(resize[..8], [251, 0, 3, 32, 0, 16, 1, 0]);
    assert_eq!(resize[8..12], [0, 0, 0, 7]);

    // Nobody has looked, so there is no other event. Nothing is asked for while nobody can see it.
    client.pause(true);
    server.update(&[Server::rect([0, 0, 1, 1], 0, &[9, 9, 9, 0])]);
    server.write(&[2]);
    assert_eq!(next(&events), Event::Bell);
    client.pause(false);
    assert_eq!(server.read(2), [3, 1]);
    server.read(8);
    client.pause(false);

    // It knows Unicode, and gets text when it asks.
    let caps = [
        3, 0, 0, 0, 0xff, 0xff, 0xff, 0xf8, 0x1f, 0, 0, 1, 0, 0, 0, 0,
    ];
    server.write(&caps);
    assert_eq!(server.read(8)[0], 6);
    server.read(8);
    client.has_text(true);
    assert_eq!(server.read(12)[8..], [0x08, 0, 0, 1]);
    server.write(&[3, 0, 0, 0, 0xff, 0xff, 0xff, 0xfc, 0x02, 0, 0, 1]);
    assert_eq!(next(&events), Event::WantsText);
    client.give_text("ü");
    let start = server.read(12);
    assert_eq!(start[8..], [0x10, 0, 0, 1]);

    client.close();
    assert_eq!(next(&events), Event::Closed(None));
}

#[test]
fn passwords() {
    let (client, events, mut server) = connect(Options::default());
    // That of a Mac
    server.write(b"RFB 003.889\n");
    assert_eq!(server.read(12), b"RFB 003.008\n");
    server.write(&[2, 30, 2]);
    assert_eq!(server.read(1), [2]);
    server.write(&[5; 16]);
    assert_eq!(next(&events), Event::NeedsPassword);
    client.sign_in("secret");
    assert_eq!(server.read(16), des::answer("secret", [5; 16]));
    server.write(&[0, 0, 0, 1, 0, 0, 0, 2]);
    server.write(b"No");
    let problem = Problem::Password("No".into());
    assert_eq!(next(&events), Event::Closed(Some(problem)));
}

#[test]
fn others_are_refused() {
    let (_client, events, mut server) = connect(Options::default());
    server.write(b"SSH-2.0-abcd");
    assert_eq!(next(&events), Event::Closed(Some(Problem::Unknown)));

    let (_client, events, mut server) = connect(Options::default());
    server.write(b"RFB 003.008\n");
    server.write(&[1, 19]);
    assert_eq!(next(&events), Event::Closed(Some(Problem::Security)));

    // A part that isn't in the picture
    let (_client, events, mut server) = connect(Options::default());
    server.write(b"RFB 003.003\n");
    assert_eq!(server.read(12), b"RFB 003.003\n");
    server.write(&[0, 0, 0, 1]);
    server.init();
    (next(&events), next(&events));
    server.update(&[Server::rect([3, 0, 2, 1], 0, &[0; 8])]);
    let Event::Closed(Some(Problem::Broken(_))) = next(&events) else {
        panic!("it goes on");
    };
}

#[test]
fn which_buttons() {
    let held = |held: &str| buttons(&[Prop::val("buttons", held)]);
    assert_eq!([held("1"), held("2"), held("4"), held("7")], [1, 4, 2, 7]);
    assert_eq!(buttons(&[]), 0);
}
