//! Streams through what stands for `byo-devices`.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use byo_peers::testing::{Daemon, own_peer};
use byo_reach::peers::{self, Error, News, Service, Tell};

fn news() -> (Tell, Receiver<News>) {
    let (sender, receiver) = channel();
    (Arc::new(move |n| drop(sender.send(n))), receiver)
}

/// The next one that isn't about how good the connection is
fn next(news: &Receiver<News>) -> News {
    loop {
        match news.recv_timeout(Duration::from_secs(10)).unwrap() {
            News::Info(..) => {}
            other => return other,
        }
    }
}

#[test]
fn there_and_back() {
    let daemon = Daemon::new();
    let (there, from_there) = news();
    peers::serve(Service::Input, daemon.serve("input"), there);
    // It has to be there first.
    std::thread::sleep(Duration::from_millis(300));
    let mut peer = own_peer("Laptop");
    peer.feature = "control".into();
    let (here, from_here) = news();
    let number = peers::number();
    let pass = daemon.pass("input", &peer);
    peers::open(number, Service::Input, pass, peers::args("input"), here);

    let News::Incoming(far, Service::Input, who, args, theirs) = next(&from_there) else {
        panic!("someone should have come");
    };
    assert_eq!((&*who.name, who.is_own), ("Laptop", true));
    assert_eq!(args["kind"], "input");
    let News::Open(opened, _, ours) = next(&from_here) else {
        panic!("it should be open");
    };
    assert_eq!(opened, number);
    ours.send(b"one".to_vec());
    ours.send_datagram(b"two".to_vec());
    assert!(matches!(next(&from_there), News::Data(n, d) if n == far && d == b"one"));
    assert!(matches!(next(&from_there), News::Datagram(n, d) if n == far && d == b"two"));
    // What was said last still arrives.
    theirs.send(b"end".to_vec());
    drop(theirs);
    assert!(matches!(next(&from_here), News::Data(_, d) if d == b"end"));
    assert!(matches!(next(&from_here), News::Gone(n, _) if n == number));
    assert!(matches!(next(&from_there), News::Gone(n, _) if n == far));
}

#[test]
fn only_for_what_was_allowed() {
    let daemon = Daemon::new();
    let (there, from_there) = news();
    peers::serve(Service::Sound, daemon.serve("sound"), there);
    // It has to be there first.
    std::thread::sleep(Duration::from_millis(300));
    let mut peer = own_peer("Laptop");
    peer.feature = "control".into();
    let (here, from_here) = news();
    let pass = daemon.pass("sound", &peer);
    peers::open(1, Service::Sound, pass, peers::args("play"), here);
    assert!(matches!(
        next(&from_here),
        News::Gone(1, Some(Error::Unknown))
    ));
    assert!(from_there.recv_timeout(Duration::from_millis(100)).is_err());
}
