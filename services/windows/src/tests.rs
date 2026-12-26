use std::cell::RefCell;
use std::rc::Rc;

use super::*;

#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Test(Daemon, Output, u64);

impl Test {
    fn new() -> Self {
        let output = Output::default();
        let mut test = Self(Daemon::new(output.clone()), output, 0);
        test.send("!resize 0 screen width=1000 height=800");
        test
    }

    fn send(&mut self, payload: &str) -> String {
        self.0.on_byo(payload.as_bytes());
        String::from_utf8(self.1.0.take()).unwrap()
    }

    fn open(&mut self, name: &str, props: &str) -> String {
        self.2 += 1;
        let seq = self.2;
        self.send(&format!("?expand {seq} app:{name} kind=app-window {props}"))
    }

    fn pointer(&mut self, kind: &str, part: &str, x: i32, y: i32) -> String {
        self.send(&format!(
            "!{kind} 0 {part} client-x={x} client-y={y} button=0 seat=c:s"
        ))
    }

    fn window(&self, name: &str) -> &Window {
        &self.0.windows[&format!("app:{name}")]
    }

    fn at(&self, name: &str) -> (f64, f64) {
        let at = self.window(name).at;
        (at.x, at.y)
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn new_windows_are_active_and_on_top() {
    let mut t = Test::new();
    has(&t.open("a", "width=400 height=300"), "!activate 0 app:a");
    let out = t.open("b", "width=400 height=300 parent=a");
    has(&out, "x=236 y=204 radius=12 mode=floating\n");
    assert!(t.window("b").active && !t.window("a").active);
    // Dialogs stay above what they are about, and get the focus back from it.
    t.pointer("pointerdown", "app_-a-root", 0, 0);
    assert!(t.window("a").active);
    assert!(t.window("a").order < t.window("b").order);
    t.pointer("pointerdown", "app_-b-root", 0, 0);
    has(&t.send("-app-window app:b"), "!activate 2 app:a");
}

#[test]
fn dialogs_that_come_before_their_window() {
    let mut t = Test::new();
    t.open("b", "width=400 height=300 parent=app:a");
    t.open("a", "width=600 height=400");
    assert!(t.window("b").active && !t.window("a").active);
    assert!(t.window("a").order < t.window("b").order);
}

#[test]
fn a_modal_dialog_has_the_focus_of_its_window() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400");
    t.open("b", "width=400 height=300 parent=a modal");
    t.open("c", "width=400 height=300");
    has(&t.send(".activate app:a"), "!activate 3 app:b");
    assert!(t.window("b").active && t.window("a").order > t.window("c").order);
}

#[test]
fn windows_that_are_too_large() {
    let mut t = Test::new();
    let out = t.open("a", "width=400 height=900");
    has(&out, "max-width=1000 max-height=764 width=400 height=764 ");
    assert_eq!(t.at("a").1, 0.0);
    let out = t.open("b", "width=400 height=900 fixed");
    assert!(!out.contains(" height=764 x"), "{out}");
    // The bar can be reached.
    t.open("c", "width=400 height=300 x=10 y=0");
    assert_eq!(t.at("c"), (10.0, 0.0));
}

#[test]
fn moving_and_snapping() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    assert_eq!(t.at("a"), (100.0, 100.0));
    has(
        &t.pointer("pointerdown", "app_-a-bar", 150, 110),
        ".capture app_-a-root",
    );
    t.pointer("pointermove", "app_-a-root", 150, 110);
    has(
        &t.pointer("pointermove", "app_-a-root", 160, 130),
        "left=110 top=120",
    );
    has(
        &t.pointer("pointerup", "app_-a-root", 160, 130),
        "x=110 y=156",
    );

    t.pointer("pointerdown", "app_-a-bar", 160, 130);
    t.pointer("pointermove", "app_-a-root", 160, 130);
    t.pointer("pointermove", "app_-a-root", 160, 2);
    let out = t.pointer("pointerup", "app_-a-root", 160, 2);
    has(
        &out,
        "width=1000 height=764 x=0 y=36 radius=0 mode=maximized",
    );
    // Dragging it away makes it as large as before, below the pointer.
    t.open("a", "width=1000 height=764 x=100 y=136");
    t.pointer("pointerdown", "app_-a-bar", 500, 10);
    t.pointer("pointermove", "app_-a-root", 500, 10);
    let out = t.pointer("pointermove", "app_-a-root", 500, 40);
    has(&out, "width=400 height=300");
    assert_eq!(t.at("a"), (300.0, 22.0));
}

#[test]
fn the_other_edge_stays_when_resizing() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136 min-width=350");
    t.pointer("pointerdown", "app_-a-top-left", 100, 100);
    t.pointer("pointermove", "app_-a-root", 100, 100);
    let out = t.pointer("pointermove", "app_-a-root", 130, 90);
    has(&out, "width=370 height=310");
    // Nothing moves until the app has drawn something of that size.
    assert_eq!(t.at("a"), (100.0, 100.0));
    has(
        &t.open("a", "width=370 height=310 x=100 y=136 min-width=350"),
        "left=130 top=90",
    );
    has(
        &t.pointer("pointermove", "app_-a-root", 300, 90),
        "width=350 height=310",
    );
    t.pointer("pointerup", "app_-a-root", 300, 90);
    // It is late, but still knows which edge it was.
    has(
        &t.open("a", "width=350 height=310 x=100 y=136 min-width=350"),
        "left=150",
    );
    assert!(!t.window("a").resizing);
}

#[test]
fn places_survive_a_crash() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    let out = t.send(".maximize app:a");
    let state = out.lines().rfind(|l| l.starts_with("+state")).unwrap();
    let mut t = Test::new();
    t.send(state);
    t.open("a", "width=1000 height=764 x=100 y=136");
    assert_eq!(t.window("a").mode, Mode::Maximized);
    has(
        &t.send(".unmaximize app:a"),
        "width=400 height=300 x=100 y=136",
    );
}

#[test]
fn panels_keep_their_space() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.send(".maximize app:a");
    let out = t.send("+reserve w:panels top=30 bottom=50");
    has(&out, "width=1000 height=684");
    assert_eq!(t.at("a"), (0.0, 30.0));
    let order = t.window("a").order;
    has(&t.send(".fullscreen app:a"), "width=1000 height=800");
    assert!(t.window("a").order > 500_000);
    t.send(".unfullscreen app:a");
    assert_eq!(t.window("a").order, order);
    has(&t.send("-reserve w:panels"), "width=1000 height=764");
}

#[test]
fn super_moves_windows() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    let down = "!pointerdown 0 windows:app_-a-root seat=c:s button=0 client-x=200 client-y=200";
    has(&t.send(&format!("{down} mod-meta")), "handled=true");
    t.pointer("pointermove", "app_-a-root", 200, 200);
    t.pointer("pointermove", "app_-a-root", 220, 230);
    assert_eq!(t.at("a"), (120.0, 130.0));
}

#[test]
fn a_modal_dialog_gets_the_clicks() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400");
    t.open("b", "width=400 height=300 parent=a modal");
    let click = "!pointerdown 0 windows:app_-a-root button=0 seat=c:s";
    let out = t.send(&format!("{click} target=app:content"));
    has(&out, "!activate 2 app:b");
    has(&out, "handled=true");
    assert!(t.window("b").active);
    // Its bar still works.
    let out = t.send(&format!("{click} target=windows:app_-a-close"));
    has(&out, "handled=false");
    has(&t.send("!click 0 windows:app_-a-close"), "!close 0 app:a");
}

#[test]
fn switching_between_apps() {
    let mut t = Test::new();
    t.open("c", "width=400 height=300");
    t.open("a", "width=600 height=400");
    t.open("b", "width=400 height=300 parent=a");
    let tab = |w: &str| format!("!keydown 0 windows:app_-{w}-root key=Tab mod-alt seat=c:s");
    has(&t.send(&tab("b")), "app:c seat=c:s");
    // They come back together, the dialog in front.
    has(&t.send(&tab("c")), "app:b seat=c:s");
    assert!(t.window("a").order > t.window("c").order);
}

#[test]
fn dialogs_are_minimized_with_their_window() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400");
    t.open("b", "width=400 height=300 parent=a modal");
    t.send(".minimize app:a");
    assert!(t.window("a").minimized && t.window("b").minimized);
    has(&t.send(".activate app:a"), "app:b");
    assert!(!t.window("a").minimized && !t.window("b").minimized);
}

#[test]
fn a_minimized_window_does_not_cover_panels() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.send(".fullscreen app:a");
    t.open("b", "width=400 height=300");
    t.send(".minimize app:a");
    assert!(t.window("b").order < 500_000);
}

#[test]
fn fullscreen_from_the_start() {
    let mut t = Test::new();
    t.send("+reserve w:panels top=30");
    t.open("a", "");
    t.send(".fullscreen app:a");
    t.open("a", "width=1000 height=800");
    assert_eq!(t.at("a"), (0.0, 0.0));
    t.send(".unfullscreen app:a");
    assert!(t.at("a").1 >= 30.0);
}

#[test]
fn windows_come_back_before_the_screen_does() {
    let mut t = Test::new();
    // Apps can say how large a window is after they have opened it.
    t.open("a", "title=a");
    let out = t.open("a", "width=400 height=300");
    let at = t.at("a");
    let state = out.lines().rfind(|l| l.starts_with("+state")).unwrap();

    let output = Output::default();
    let mut t = Test(Daemon::new(output.clone()), output, 0);
    t.send(state);
    t.open("a", "width=400 height=300");
    t.send("+reserve w:panels top=30");
    t.send("!resize 0 screen width=1000 height=800");
    assert_eq!(t.at("a"), at);
}

#[test]
fn windows_stay_on_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=5000 y=5000");
    assert_eq!(t.at("a"), (920.0, 764.0));
    t.open("b", "width=400 height=300 x=-3000 y=136");
    assert_eq!(t.at("b"), (-320.0, 100.0));
    t.send(".maximize app:a");
    t.send("!resize 0 screen width=600 height=400");
    has(&t.send(".unmaximize app:a"), "width=400 height=300");
    assert_eq!(t.at("a"), (520.0, 364.0));
    // A panel doesn't cover the bar.
    t.open("c", "width=400 height=300 x=10 y=36");
    t.send("+reserve w:panels top=30");
    assert_eq!(t.at("c"), (10.0, 30.0));
}

#[test]
fn what_was_not_drawn_yet_is_restored() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.send(".maximize app:a");
    t.open("a", "width=1000 height=764 x=100 y=136");
    t.send(".unmaximize app:a");
    // The app is slow.
    t.send(".maximize app:a");
    has(&t.send(".unmaximize app:a"), "width=400 height=300");
}

#[test]
fn fullscreen_windows_leave_the_panels() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.send(".fullscreen app:a");
    t.open("b", "width=400 height=300");
    assert!(t.window("b").order > 500_000);
    t.send("-app-window app:a");
    assert!(t.window("b").order < 500_000);
}

#[test]
fn each_seat_has_its_own_windows() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    t.send(".activate app:b seat=x:bob");
    has(&t.send(".minimize app:b seat=x:bob"), "app:a seat=x:bob");
    // It wasn't active, so nobody loses the focus.
    t.open("c", "width=400 height=300");
    assert!(!t.send(".minimize app:a").contains("!activate"));
}

#[test]
fn a_second_drag_ends_the_first() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.open("a-top", "width=400 height=300 x=500 y=136");
    t.pointer("pointerdown", "app_-a-topleft", 100, 100);
    assert!(t.window("a").resizing);
    t.pointer("pointerdown", "app_-a-top-left", 500, 200);
    assert!(!t.window("a").resizing && !t.window("a").is_grabbed);
    assert!(t.window("a-top").resizing);
}

#[test]
fn others_know_about_windows() {
    let mut t = Test::new();
    let out = t.open("a", "width=400 height=300 title=A app-id=x.y");
    has(
        &out,
        "+window-info app_-a-info window=app:a title=A app-id=x.y mode=floating order=",
    );
    let out = t.open("b", "width=400 height=300");
    has(&out, "+window-info app_-a-info");
    has(&t.send(".minimize app:b"), "minimized\n");
    assert!(!t.send("!ack configure 0").contains("window-info"));
    has(&t.send("-app-window app:b"), "-window-info app_-b-info");
}

/// Our buttons are on top of what the app draws, which knows where they are.
#[test]
fn controls_over_the_content() {
    let mut t = Test::new();
    t.send("+reserve launcher:space bottom=80 dock");
    let overlay = "width=400 height=300 x=100 y=100 decorations=overlay bar-height=44";
    let out = t.open("a", overlay);
    has(&out, "safe-area=\"44 0 0 0\" safe-corners=\"88 0 0 0\"");
    assert!(!out.contains("app_-a-bar"), "{out}");
    assert_eq!(t.at("a"), (100.0, 100.0));

    // They grow while the pointer is there.
    let out = t.send("!pointerenter 0 app_-a-buttons seat=c:s");
    has(&out, "bg-control/80 bubble ");
    has(&out, "border-[#00e600]/100 ");
    let out = t.send("!pointerleave 0 app_-a-buttons seat=c:s");
    has(&out, "border-[#00e600]/0");
    has(
        &t.pointer("click", "app_-a-close", 480, 120),
        "!close 0 app:a",
    );

    // What the app does nothing with moves the window, but not until the pointer moves.
    let out = t.pointer("pointerdown", "app_-a-content", 150, 110);
    has(&out, "handled=true");
    assert!(!out.contains(".capture"), "{out}");
    let moved = "!pointermove 0 app_-a-root client-x=160 client-y=130 buttons=1 seat=c:s";
    let out = t.send(moved);
    has(&out, ".capture app_-a-root");
    has(&out, "left=110 top=120");
    t.pointer("pointerup", "app_-a-root", 160, 130);
    assert_eq!(t.at("a"), (110.0, 120.0));
    // Further down, it is for the app.
    has(
        &t.pointer("pointerdown", "app_-a-content", 150, 200),
        "handled=false",
    );
    // Those that were released elsewhere don't go on.
    t.pointer("pointerdown", "app_-a-content", 150, 130);
    t.send("!pointermove 0 app_-a-root client-x=300 client-y=130 seat=c:s");
    assert_eq!(t.at("a"), (110.0, 120.0));

    // Two clicks make it larger, but not those on a button of the app.
    let dblclick = |t: &mut Test| t.pointer("dblclick", "app_-a-content", 150, 130);
    dblclick(&mut t);
    assert_eq!(t.window("a").mode, Mode::Floating);
    t.pointer("click", "app_-a-content", 150, 130);
    has(&dblclick(&mut t), "mode=maximized safe-area=");
    let out = t.send(".fullscreen app:a");
    has(&out, "safe-area=\"0 0 0 0\" safe-corners=\"0 0 0 0\"");
}

#[test]
fn fingers_get_a_bar() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=100 decorations=overlay");
    let touch = |t: &mut Test, kind: &str, part: &str, y: i32| {
        t.send(&format!(
            "!{kind} 0 app_-a-{part} client-x=300 client-y={y} button=0 buttons=1 seat=c:s
                pointer-type=touch target=windows:app_-a-{part}"
        ))
    };
    // The first one shows what the buttons are.
    let out = touch(&mut t, "pointerdown", "root", 120);
    has(&out, "safe-area=\"36 0 20 0\"");
    touch(&mut t, "pointerdown", "close", 120);
    assert!(!touch(&mut t, "click", "close", 120).contains("!close"));
    touch(&mut t, "pointerleave", "buttons", 120);
    assert!(t.window("a").usage.is_open);
    touch(&mut t, "pointerdown", "close", 120);
    has(&touch(&mut t, "click", "close", 120), "!close 0 app:a");

    // The bar opens, and closes when something else is pressed.
    touch(&mut t, "pointerdown", "handle", 390);
    touch(&mut t, "pointerup", "root", 390);
    has(&touch(&mut t, "click", "handle", 390), "app_-a-menuleft ");
    t.send("!pointerdown 0 app_-a-root target=windows:app_-a-menuleft button=0 seat=c:s");
    assert!(t.window("a").usage.has_menu, "it was in it");
    let out = t.send("!pointerdown 0 app_-a-root target=app:x button=0 seat=c:s");
    assert!(!t.window("a").usage.has_menu, "{out}");
    touch(&mut t, "click", "handle", 390);
    has(&touch(&mut t, "click", "menuleft", 390), "mode=left");

    // Swiping up puts it away if it fills the screen.
    touch(&mut t, "pointerdown", "handle", 790);
    has(&touch(&mut t, "pointermove", "root", 750), "top=-40");
    touch(&mut t, "pointerup", "root", 750);
    assert_eq!(t.at("a").1, 0.0);
    touch(&mut t, "pointerdown", "handle", 790);
    touch(&mut t, "pointermove", "root", 600);
    touch(&mut t, "pointerup", "root", 600);
    assert!(t.window("a").minimized && t.at("a").1 == 0.0);

    // One can want it always, never, or the buttons on the other side.
    let out = t.send("!change 0 windows:handle value=never");
    has(&out, "safe-area=\"36 0 0 0\"");
    let out = t.send("!change 0 windows:buttons value=right");
    has(&out, "safe-corners=\"0 80 0 0\"");
}

/// What is minimized goes to the dock.
#[test]
fn the_triangle_points_to_the_dock() {
    let mut t = Test::new();
    has(&t.open("a", "width=400 height=300"), "rotate=0deg");
    t.send("+reserve panel:bar top=32 +reserve launcher:space left=80 dock");
    let out = t.pointer("pointerenter", "app_-a-buttons", 0, 0);
    has(&out, "rotate=90deg");
}

/// An app can draw a title bar, and leave a place in it for our buttons.
#[test]
fn a_place_for_the_buttons() {
    let mut t = Test::new();
    let own = "width=400 height=300 decorations=none";
    assert!(!t.open("a", own).contains("app_-a-buttons"));
    let place = format!("{own} controls=\"8 10 70 26\" buttons=\"close,minimize\"");
    let out = t.open("a", &place);
    has(&out, "top=11 left=20 width=46 height=24");
    has(&out, "app_-a-minimize ");
    assert!(!out.contains("app_-a-maximize"), "{out}");
    has(
        &t.pointer("click", "app_-a-close", 20, 20),
        "!close 0 app:a",
    );
}

#[test]
fn all_parts_of_a_window_have_their_own_id() {
    let mut t = Test::new();
    for (name, props) in [("a", "decorations=overlay"), ("b", "")] {
        let out = t.open(name, &format!("width=400 height=300 {props}"));
        let out = out.split(".expand ").nth(1).unwrap();
        let out = out.split('\x1b').next().unwrap();
        let mut ids: Vec<&str> = out.split("+view ").skip(1).collect();
        ids.iter_mut()
            .for_each(|i| *i = i.split_whitespace().next().unwrap());
        assert!(ids.len() > 10, "{out}");
        ids.sort_unstable();
        let twice: Vec<_> = ids.windows(2).filter(|w| w[0] == w[1]).collect();
        assert!(twice.is_empty(), "{twice:?}");
    }
}

#[test]
fn files_in_the_title_bar() {
    let mut t = Test::new();
    let out = t.open(
        "a",
        "width=400 height=300 x=100 y=100 path=\"/tmp/a b.txt\"",
    );
    has(&out, "+file-icon app_-a-file path=\"/tmp/a b.txt\"");
    t.pointer("pointerdown", "app_-a-proxy", 200, 80);
    let moved = |t: &mut Test, x: i32| {
        t.send(&format!(
            "!pointermove 0 app_-a-proxy client-x={x} client-y=80 buttons=1 seat=c:s"
        ))
    };
    assert!(!moved(&mut t, 202).contains("+drag"));
    has(&moved(&mut t, 210), "+drag file1 types=");
    assert!(!moved(&mut t, 220).contains("+drag"));
    let out = t.send("?paste 0 windows:file1 type=text/uri-list");
    has(&out, "text=\"file:///tmp/a%20b.txt");
    has(
        &t.send("!dragend 0 windows:file1 action=copy"),
        "handled=true",
    );
    has(&t.send(".dropped windows:file1 action=copy"), "-drag file1");
}

#[test]
fn windows_snap_where_they_are_dropped() {
    let mut t = Test::new();
    t.send("+reserve w:panels top=30 bottom=50");
    t.open("a", "width=400 height=300 x=100 y=200");
    let mode = |t: &Test| t.window("a").mode.name();
    t.pointer("pointerdown", "app_-a-bar", 200, 190);
    let out = t.pointer("pointermove", "app_-a-root", 2, 400);
    has(&out, "+view snap-hint");
    has(&out, "left=0 top=30 width=500 height=720");
    // The corners are for quarters.
    has(
        &t.pointer("pointermove", "app_-a-root", 2, 40),
        "height=360",
    );
    let out = t.pointer("pointermove", "app_-a-root", 300, 400);
    has(&out, "-view snap-hint");
    t.pointer("pointermove", "app_-a-root", 998, 740);
    let out = t.pointer("pointerup", "app_-a-root", 998, 740);
    has(&out, "-view snap-hint");
    has(&out, "width=500 height=324 x=500 y=426");
    assert_eq!(mode(&t), "bottom-right");
    // It gets its old size back.
    t.pointer("pointerdown", "app_-a-bar", 600, 400);
    t.pointer("pointermove", "app_-a-root", 600, 400);
    has(
        &t.pointer("pointermove", "app_-a-root", 600, 300),
        "width=400 height=300",
    );
    // The second layout, the tile at the right
    has(
        &t.pointer("pointermove", "app_-a-root", 500, 40),
        "+view snap-picker",
    );
    let out = t.pointer("pointermove", "app_-a-root", 440, 80);
    has(&out, "left=666 top=30 width=334 height=720");
    let out = t.pointer("pointerup", "app_-a-root", 440, 80);
    has(&out, "-view snap-picker");
    assert_eq!(mode(&t), "right-third");
}

#[test]
fn keys_for_tiles() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    let press = |t: &mut Test, key: &str, code: &str| {
        t.send(&format!(
            "!keydown 0 app_-a-root key={key} code={code} mod-ctrl mod-alt seat=c:s"
        ));
        t.window("a").mode.name()
    };
    assert_eq!(press(&mut t, "ArrowLeft", "ArrowLeft"), "left");
    assert_eq!(press(&mut t, "ArrowUp", "ArrowUp"), "top-left");
    assert_eq!(press(&mut t, "ArrowRight", "ArrowRight"), "top-right");
    assert_eq!(press(&mut t, "ArrowDown", "ArrowDown"), "right");
    assert_eq!(press(&mut t, "g", "KeyG"), "right-third");
    assert_eq!(press(&mut t, "Enter", "Enter"), "maximized");
    assert_eq!(press(&mut t, "ArrowDown", "ArrowDown"), "floating");
    has(
        &t.send(".tile app:a to=left-two-thirds"),
        "mode=left-two-thirds",
    );
    t.send(".tile app:a to=nowhere");
    assert_eq!(t.window("a").mode.name(), "left-two-thirds");
}

#[test]
fn large_windows_stay_on_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 min-width=700");
    t.send(".tile app:a to=right");
    let out = t.open("a", "width=700 height=764 min-width=700");
    has(&out, "left=300 top=0 width=700");
}
