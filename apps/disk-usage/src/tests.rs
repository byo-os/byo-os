use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::scan::tests::{Folder, wait};

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    orders: Receiver<painter::Order>,
    folder: Folder,
    /// Nobody could send anything without it.
    _inputs: Receiver<Input>,
}

impl Test {
    /// A window with a map of 600 by 400, about a folder with a film, a song and so on
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        folder.write("big/film.mp4", 400_000);
        folder.write("big/in/main.rs", 60_000);
        folder.write("song.mp3", 200_000);
        folder.write("note.txt", 10);
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let (painter, orders) = mpsc::channel();
        let mut app = App::new(out, sender, painter);
        app.show();
        let mut test = Self {
            app,
            take: Box::new(take),
            orders,
            folder,
            _inputs: inputs,
        };
        test.send("!resize 0 map width=600 height=400 scale=1 !range 0 list first=0 last=20");
        test
    }

    fn scanned(name: &str) -> (Self, String) {
        let mut test = Self::new(name);
        let path = test.folder.0.display().to_string();
        let mut out = test.send(&format!("!open 0 main paths=\"{path}\""));
        out += &test.settle();
        (test, out)
    }

    fn send(&mut self, text: &str) -> String {
        assert!(
            self.app.input(Input::Commands(parse(text).unwrap())),
            "{text}"
        );
        (self.take)()
    }

    /// Wait until everything was read and drawn.
    fn settle(&mut self) -> String {
        if let Some(scan) = self.app.scan.clone() {
            wait(&scan);
        }
        self.app.follow();
        self.paint();
        (self.take)()
    }

    fn paint(&mut self) {
        while let Ok(order) = self.orders.try_recv() {
            let picture = Box::new(painter::draw(order));
            self.app.input(Input::Picture(picture));
        }
    }

    fn find(&self, path: &str) -> Id {
        let state = self.app.scan.as_ref().unwrap().lock();
        state.tree.find(&self.folder.0.join(path)).unwrap()
    }

    fn total(&self) -> u64 {
        let state = self.app.scan.as_ref().unwrap().lock();
        state.tree.size(ROOT, Measure::Length)
    }

    /// The middle of a file on the map, for an event
    fn place(&self, path: &str) -> String {
        let id = self.find(path);
        let map = &self.app.picture.as_ref().unwrap().map;
        let tile = map.tiles.iter().find(|t| t.node == id).unwrap();
        let x = (tile.rect.left + tile.rect.right) / 2.0;
        let y = (tile.rect.top + tile.rect.bottom) / 2.0;
        format!("x={x} y={y} client-x={x} client-y={y}")
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

#[test]
fn the_first_page() {
    let mut t = Test::new("first");
    t.app.input(Input::Volumes(vec![Volume {
        name: "Stick".into(),
        path: t.folder.0.clone(),
        total: 1_000_000,
        available: 250_000,
        is_removable: true,
    }]));
    let out = (t.take)();
    let note = "250 KB available of 1.0 MB";
    has_all(
        &out,
        &["label=Stick", note, "+button volume-0", "value=750000"],
    );
    let out = t.send("!press 0 volume-0");
    has_all(
        &out,
        &[
            "@scroll-view start-scroll class=hidden",
            "@view result class=\"w-full",
            "Stick",
        ],
    );
    t.settle();
    assert_eq!(t.total(), 660_010);
    // Back to it
    let out = t.send("!activate 0 menu-scan");
    has_all(&out, &["@scroll-view start-scroll class=\"w-full"]);
    assert!(t.app.scan.is_none());
    // Nothing can be done to files there.
    assert!(!t.app.act("trash", "") && !t.app.act("again", ""));
}

#[test]
fn results() {
    let (mut t, out) = Test::scanned("results");
    has_all(
        &out,
        &[
            "+buffer tiles",
            "frame=1",
            "background-image=$buf(tiles)",
            "content=song.mp3",
            "label=Videos",
            "label=Audio",
            "bg-violet-500",
            "content=film.mp4",
            "+view label0",
        ],
    );
    assert_eq!(t.app.rows.len(), 4);
    assert_eq!(t.app.kinds[0].0, Kind::Videos);
    // The compositor has read the picture, and doesn't need the memory once there is another one.
    t.send(&format!(".release tiles frame={}", t.app.frame));
    assert!(t.app.old.is_empty());
    t.app.repaint();
    t.paint();
    assert!(t.app.old.is_empty() && t.app.spare.is_some());
    // Without an answer, there aren't more and more of them.
    for _ in 0..10 {
        t.app.repaint();
        t.paint();
    }
    assert_eq!(t.app.old.len(), PICTURES);
    assert!(t.app.is_due);
    let last = t.app.frame;
    t.send(&format!(".release tiles frame={last}"));
    t.paint();
    assert_eq!(t.app.frame, last + 1);
}

#[test]
fn what_is_chosen_is_chosen_everywhere() {
    let (mut t, _) = Test::scanned("chosen");
    let place = t.place("big/film.mp4");
    let out = t.send(&format!("!pointermove 0 map {place}"));
    has_all(&out, &["+view mark-hovered", "big/film.mp4"]);
    assert_eq!(
        t.send(&format!("!pointermove 1 map {place}"))
            .matches('+')
            .count(),
        0
    );
    // The line below the map is as high without a text, or the map would have another size each time.
    let out = t.send("!pointerleave 0 map");
    has_all(&out, &["-view mark-hovered", "h-[14.4px]"]);
    t.send(&format!("!pointermove 2 map {place}"));
    let out = t.send(&format!("!pointerdown 0 map {place} button=0"));
    let film = t.find("big/film.mp4");
    assert_eq!(t.app.chosen, Some(film));
    // The folder is open now, and its kind stands out.
    has_all(
        &out,
        &[".reveal list index=2", "+view mark-chosen", "highlighted"],
    );
    assert_eq!(t.app.index(), Some(2));
    // From the list
    let out = t.send("!select 0 list selected=1 current=1");
    assert_eq!(t.app.chosen, Some(t.find("big")));
    assert!(!out.contains(".reveal"), "it is there: {out}");
    // Left closes it.
    t.send("!keydown 0 list-around key=ArrowLeft");
    assert_eq!(t.app.rows.len(), 4);
    t.send("!keydown 1 list-around key=ArrowRight");
    assert_eq!(t.app.rows.len(), 6);
    t.send("!keydown 2 list-around key=ArrowRight");
    assert_eq!(t.app.chosen, Some(film));
    // Arrows on the map go to the next one.
    let before = t.app.chosen;
    let ways = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
    for way in ways {
        t.send(&format!("!keydown 3 map key={way}"));
    }
    assert!(t.app.chosen.is_some() && before.is_some());
}

#[test]
fn hovering_paints_nothing() {
    let (mut t, _) = Test::scanned("hover");
    let frame = t.app.frame;
    for (i, path) in ["song.mp3", "big/film.mp4"].iter().enumerate() {
        let out = t.send(&format!("!pointermove {i} map {}", t.place(path)));
        has_all(&out, &["mark-hovered"]);
        for part in ["+buffer", "map-picture", "label0", "list-item"] {
            assert!(!out.contains(part), "{part}: {out}");
        }
    }
    assert!(t.orders.try_recv().is_err() && t.app.frame == frame);
    // With a new picture, the pointer is still where it was.
    t.app.repaint();
    t.paint();
    let film = t.find("big/film.mp4");
    assert_eq!(t.app.hovered.map(|h| h.node), Some(film));
}

#[test]
fn zooming() {
    let (mut t, out) = Test::scanned("zoom");
    let path = t.folder.0.display();
    has_all(
        &out,
        &["+document-title document window=w", &format!("{path}")],
    );
    let big = t.find("big");
    assert!(!t.app.act("out", "") && !t.app.act("in", ""));
    t.send("!open 0 list index=1");
    assert_eq!(t.app.zoom, big);
    t.settle();
    assert_eq!(t.app.current().unwrap().wish.folder, big);
    assert_eq!(t.app.kinds.len(), 2, "only what is in it");
    // What is outside of it can only be seen in the folder around it.
    let song = t.find("song.mp3");
    t.app.choose(Some(song), true);
    assert_eq!(t.app.zoom, ROOT);
    t.settle();
    let place = t.place("big/in/main.rs");
    t.send(&format!(
        "!pointerdown 0 map {place} button=0 !dblclick 0 map {place}"
    ));
    assert_eq!(t.app.zoom, big, "one step at a time");
    t.send("!keydown 0 map key=Enter");
    assert_eq!(t.app.zoom, t.find("big/in"));
    t.send("!keydown 1 map key=Escape");
    assert_eq!(t.app.zoom, big);
    t.send("!keydown 0 body key=0 mod-ctrl");
    assert_eq!(t.app.zoom, ROOT);
}

#[test]
fn one_kind() {
    let (mut t, _) = Test::scanned("kind");
    let out = t.send("!select 0 kinds selected=0 current=0");
    assert_eq!(t.app.only, Some(Kind::Videos));
    has_all(&out, &["opacity-40"]);
    t.send("!select 1 kinds selected=0 current=0");
    assert_eq!(t.app.only, None);
    t.send("!select 2 kinds selected=1 current=1 !keydown 0 map key=Escape");
    assert_eq!(t.app.only, None);
}

#[test]
fn to_the_trash_and_back() {
    let (mut t, _) = Test::scanned("app-trash");
    let (all, big) = (t.total(), t.find("big"));
    let path = t.folder.0.join("big");
    // Outside of what was read
    let trashed = Path::new("/no/such/trash/big 2");
    t.app.zoom_to(big);
    t.app
        .input(Input::Moved(Moved::test(false, &path, trashed)));
    let out = t.settle();
    has_all(
        &out,
        &["Empty the Trash to free up its space", "Undo Move to Trash"],
    );
    assert_eq!((t.total(), t.app.zoom), (200_010, ROOT));
    t.app.input(Input::Moved(Moved::test(true, &path, trashed)));
    let out = t.settle();
    has_all(&out, &["Redo Move to Trash"]);
    assert_eq!((t.total(), t.find("big")), (all, big));
    // The scanned folder itself stays, and nothing is moved while others read.
    t.app.choose(Some(ROOT), true);
    assert!(!t.app.act("trash", ""));
}

#[test]
fn again() {
    let (mut t, _) = Test::scanned("app-again");
    t.folder.write("big/new.flac", 5000);
    let big = t.find("big");
    t.app.choose(Some(big), true);
    assert!(t.app.act("refresh", ""));
    t.settle();
    assert_eq!(t.total(), 665_010);
    t.folder.write("other", 1000);
    t.send("!keydown 0 body key=r mod-ctrl");
    t.settle();
    assert_eq!(t.total(), 666_010);
    assert_eq!(t.app.chosen, None);
}

#[test]
fn menus_and_the_clipboard() {
    let (mut t, _) = Test::scanned("menu");
    let place = t.place("song.mp3");
    let out = t.send(&format!("!pointerdown 0 map {place} button=2 seat=c:s"));
    has_all(&out, &["+popup popup", "+menu-item pop-trash", "seat=c:s"]);
    let out = t.send("!activate 0 pop-copy !close 0 popup");
    has_all(&out, &["+clipboard copy", "-popup popup"]);
    let id = t.app.copied.clone().unwrap().0;
    let out = t.send(&format!("?paste 4 disk-usage:{id} type=text/plain"));
    has_all(&out, &[".paste 4 type=", "text/plain", "song.mp3"]);
    let out = t.send("+opener apps:opener !activate 1 pop-open !activate 2 pop-show");
    has_all(&out, &["apps:opener paths=", "apps:byo-explorer paths="]);
    let out = t.send("!keydown 0 map key=\" \"");
    has_all(&out, &["+app-window look", "+file-preview look-file"]);
    let out = t.send("!keydown 0 look-body key=Escape");
    has_all(&out, &["-app-window look"]);
}

#[test]
fn views() {
    let (mut t, _) = Test::scanned("views");
    let out = t.send("!press 0 do-list");
    has_all(
        &out,
        &[
            "@view map-around class=hidden",
            "@view list-around class=\"flex-1",
            ".set preference-view",
        ],
    );
    // Kinds are counted without the map, too.
    let big = t.find("big");
    t.app.zoom_to(big);
    assert_eq!(t.app.kinds.len(), 2);
    assert!(t.orders.try_recv().is_err(), "nobody can see it");
    let out = t.send("!change 0 preference-size value=file");
    has_all(&out, &["400 KB"]);
    assert!(!t.app.input(Input::Commands(parse("!close 0 w").unwrap())));
}
