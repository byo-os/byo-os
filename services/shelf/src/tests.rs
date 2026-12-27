use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    shelf: Shelf,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

const FILE: &str =
    "drag=files:d1 name=a.txt types=\"text/uri-list,text/plain\" actions=\"copy,move\"";
const OTHER: &str = "drag=files:d2 name=b.txt types=text/uri-list actions=copy";
const FOREIGN: &str = "drag=wayland:d7 types=\"text/plain,UTF8_STRING\" actions=copy hold=copy";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let shelf = Shelf::new(out, "shelf".into());
        shelf.start();
        let mut t = Self {
            shelf,
            take: Box::new(take),
            now: Instant::now(),
        };
        t.send("!resize 0 screen width=1000 height=700");
        t
    }

    fn send(&mut self, commands: &str) -> String {
        self.shelf.input(parse(commands).unwrap(), self.now);
        (self.take)()
    }

    fn after(&mut self, time: Duration) -> String {
        self.now += time;
        self.shelf.wait(self.now);
        (self.take)()
    }

    /// Drop something that can be held.
    fn hold(&mut self, props: &str) -> String {
        self.send(&format!("!dragwatch 0 watcher what=start {props}"));
        self.send("!dragwatch 1 watcher what=end drag=files:d1");
        self.send(&format!("!drop 0 shelf {props} action=hold"))
    }

    /// Press something, and move the pointer.
    fn drag(&mut self, id: &str) -> String {
        self.send(&format!(
            "!pointerdown 0 {id} client-x=10 client-y=10 button=0 buttons=1"
        ));
        let near = self.send(&format!(
            "!pointermove 0 {id} client-x=12 client-y=10 buttons=1"
        ));
        assert!(!near.contains(".carry") && !near.contains("+drag "));
        self.send(&format!(
            "!pointermove 1 {id} client-x=20 client-y=10 buttons=1"
        ))
    }
}

#[track_caller]
fn has(out: &str, wanted: &str) {
    assert!(out.contains(wanted), "no {wanted:?} in {out}");
}

/// The number of the `?paste` for something
#[track_caller]
fn seq_of(out: &str, target: &str) -> String {
    let start = out.split(&format!(" {target}")).next().unwrap();
    let (_, seq) = start.rsplit_once("?paste ").expect(out);
    seq.to_owned()
}

#[test]
fn it_comes_and_goes() {
    let mut t = Test::new();
    let out = t.send(&format!("!dragwatch 0 watcher what=start {FILE}"));
    assert!(!out.contains("+view place"), "{out}");
    let out = t.send(&format!("!dragwatch 1 watcher what=shake {FILE}"));
    has(&out, "+view place");
    has(&out, "Drop items here");
    let out = t.send("!dragwatch 2 watcher what=end drag=files:d1");
    assert!(!out.contains("-view place"), "{out}");
    has(&t.after(LONG), "-view place");

    // Tabs and so on don't belong there.
    let out = t.send("!dragwatch 3 watcher what=edge drag=controls:t hold=none");
    assert!(!out.contains("+view place"));
    t.send("!change 0 set-show value=never");
    let out = t.send(&format!("!dragwatch 4 watcher what=edge {FILE}"));
    assert!(!out.contains("+view place"));
    has(&t.send("!activate 0 toggle"), "+button hide");
    has(&t.send("!press 0 hide"), "-view place");
}

const LONG: Duration = Duration::from_secs(1);

#[test]
fn what_is_held_is_carried_on() {
    let mut t = Test::new();
    t.send(&format!("!dragwatch 0 watcher what=edge {FILE}"));
    let out = t.send(&format!("!dragover 0 shelf {FILE} action=copy"));
    has(&out, "!ack dragover 0 handled=true action=hold");
    has(&out, "skin-shelf-over");
    let id = {
        let out = t.hold(FILE);
        has(&out, "drag=files:d1");
        has(&out, "content=a.txt");
        format!("h{}", t.shelf.items[0].number)
    };
    // Nobody else hears of it.
    has(&t.drag(&id), &format!(".carry {id}"));
    assert!(t.shelf.items[0].is_away);
    // It is back, as nobody wanted it.
    t.send(&format!("!dragend 0 {id}"));
    assert!(!t.shelf.items[0].is_away);
    t.drag(&id);
    let out = t.send(&format!("!dragend 1 {id} action=move"));
    assert!(t.shelf.items.is_empty());
    has(&out, "-view place");
}

#[test]
fn letting_go() {
    let mut t = Test::new();
    t.hold(FILE);
    t.hold(OTHER);
    let numbers: Vec<u64> = t.shelf.items.iter().map(|i| i.number).collect();
    let out = t.send(&format!("!press 0 x{}", numbers[0]));
    // With the tile, the `hold` is gone, and so the compositor tells the source.
    has(&out, &format!("-view t{}", numbers[0]));
    assert_eq!(t.shelf.items.len(), 1);
    // Its source has ended.
    t.send(&format!("!dragend 0 h{} gone", numbers[1]));
    assert!(t.shelf.items.is_empty());
    t.hold(FILE);
    has(&t.send("!press 1 clear"), "-view place");
}

#[test]
fn copies_of_what_cannot_wait() {
    let mut t = Test::new();
    let out = t.send(&format!("!dragover 0 shelf {FOREIGN} action=copy"));
    has(&out, "handled=true action=copy");
    let out = t.send(&format!("!dragover 1 shelf {FOREIGN} action=copy secret"));
    has(&out, "!ack dragover 1 handled=false");
    let out = t.send(&format!("!drop 0 shelf {FOREIGN} action=copy"));
    // Both types are the same.
    assert_eq!(out.matches("?paste").count(), 1, "{out}");
    let seq = seq_of(&out, "wayland:d7");
    let out = t.send(&format!(
        ".paste {seq} type=text/plain text=\"Milk\\nEggs\""
    ));
    has(&out, ".dropped wayland:d7 action=copy");
    has(&out, "content=Milk");
    let id = format!("h{}", t.shelf.items[0].number);
    let out = t.drag(&id);
    has(&out, "actions=copy");
    let (_, drag) = out.split_once("+drag ").unwrap();
    let drag = drag.split_whitespace().next().unwrap().to_owned();
    let out = t.send(&format!("?paste 4 shelf:{drag} type=text/plain"));
    has(&out, ".paste 4 type=text/plain text=\"Milk\\nEggs\"");
    // Nobody wants it.
    has(
        &t.send(&format!("!dragend 0 {drag}")),
        &format!("-drag {drag}"),
    );
    assert!(!t.shelf.items[0].is_away);
    let out = t.drag(&id);
    let (_, drag) = out.split_once("+drag ").unwrap();
    let drag = drag.split_whitespace().next().unwrap().to_owned();
    t.send(&format!("!dragend 1 {drag} action=copy"));
    assert_eq!(t.shelf.items.len(), 1);
    t.send(&format!(".dropped {drag} action=copy"));
    assert!(t.shelf.items.is_empty());
}

#[test]
fn copies_that_do_not_come() {
    let mut t = Test::new();
    t.send(&format!("!drop 0 shelf {FOREIGN} action=copy"));
    let out = t.after(Duration::from_secs(11));
    has(&out, ".dropped wayland:d7");
    assert!(!out.contains("action=copy"), "{out}");
    assert!(t.shelf.items.is_empty());
}

#[test]
fn all_at_once() {
    let mut t = Test::new();
    assert!(!t.hold(FILE).contains("Drag All"));
    has(&t.hold(OTHER), "Drag All");
    let out = t.drag("every");
    has(&out, "types=text/uri-list");
    let (_, drag) = out.split_once("+drag ").unwrap();
    let drag = drag.split_whitespace().next().unwrap().to_owned();
    let out = t.send(&format!("?paste 9 shelf:{drag} type=text/uri-list"));
    assert!(!out.contains(".paste 9"), "{out}");
    let (first, second) = (seq_of(&out, "files:d1"), seq_of(&out, "files:d2"));
    // The order is that of the shelf, not that of the answers.
    let out = t.send(&format!(".paste {second} text=\"file:///b.txt\""));
    assert!(!out.contains(".paste 9"), "{out}");
    let out = t.send(&format!(".paste {first} text=\"file:///a.txt\""));
    has(&out, ".paste 9 type=text/uri-list");
    let (a, b) = (out.find("a.txt").unwrap(), out.find("b.txt").unwrap());
    assert!(a < b);
    t.send(&format!("!dragend 0 {drag} action=copy"));
    t.send(&format!(".dropped {drag} action=copy"));
    assert!(t.shelf.items.is_empty());
}
