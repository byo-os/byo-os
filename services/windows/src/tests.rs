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

    /// What happens by itself
    fn later(&mut self, ms: u64) -> String {
        let now = Instant::now() + Duration::from_millis(ms);
        self.0.wake(now).unwrap();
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
fn windows_that_grow_by_themselves() {
    let mut t = Test::new();
    let place = "x=500 y=436";
    t.open("a", &format!("width=400 height=300 {place}"));
    t.open("a", &format!("width=450 height=300 {place}"));
    assert_eq!(t.at("a"), (500.0, 400.0));
    t.open("a", &format!("width=700 height=600 {place}"));
    assert_eq!(t.at("a"), (300.0, 164.0));
    let out = t.open("a", &format!("width=1200 height=600 {place}"));
    has(&out, " width=1000 height=600 ");
    assert_eq!(t.at("a"), (0.0, 164.0));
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
    let next = "!activate 0 windows:switch-next seat=c:s";
    let release = "!release 0 windows:switch-next seat=c:s";
    // Nothing changes until the keys are released.
    assert!(!t.send(next).contains("!activate"));
    has(&t.send(release), "app:c seat=c:s");
    // They come back together, the dialog in front.
    t.send(next);
    has(&t.send(release), "app:b seat=c:s");
    assert!(t.window("a").order > t.window("c").order);

    // Whoever holds them longer sees what there is, and can go on.
    t.send("+application apps:c app-id=org.c name=Colors icon=$img(3)");
    t.open("d", "width=400 height=300 app-id=org.c title=One");
    t.open("e", "width=400 height=300 app-id=org.c title=Two");
    t.send(next);
    let out = t.later(200);
    has(&out, "+view switcher ");
    has(&out, "content=Colors");
    assert_eq!(out.matches("content=Colors").count(), 1, "{out}");
    has(&t.send(next), "+view switcher ");
    let out = t.send(release);
    has(&out, "-view switcher");
    has(&out, "app:c seat=c:s");
    t.send(next);
    has(
        &t.send("!activate 0 windows:switch-cancel"),
        "-shortcut switch-cancel",
    );
    assert!(!t.send(release).contains("!activate"));

    // The windows of an app take turns.
    t.send(".activate app:e");
    has(
        &t.send("!activate 0 windows:switch-window seat=c:s"),
        "app:d seat=c:s",
    );
    has(
        &t.send("!activate 0 windows:switch-window seat=c:s"),
        "app:e seat=c:s",
    );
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
    let out = t.open("d", "width=400 height=300 parent=a");
    assert!(t.window("d").order > 500_000, "{out}");
    assert_eq!(t.window("d").space, t.window("a").space);
    // Others are on the desktop, which is shown again then.
    t.open("b", "width=400 height=300");
    assert!(t.window("b").order < 500_000);
    assert_eq!(t.window("a").shift.x, 1040.0);
    has(
        &t.send("!activate 0 windows:space-next seat=c:s"),
        "!activate",
    );
    assert_eq!(
        (t.window("a").shift.x, t.window("b").shift.x),
        (0.0, -1040.0)
    );
    has(&t.send("-app-window app:a"), "-space space-2");
    assert_eq!(t.window("b").shift.x, 0.0);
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
    has(&out, "skin-window-tray ");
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
    has(
        &touch(&mut t, "pointermove", "root", 750),
        "translate-y=-28.0 scale=0.9200",
    );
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

#[test]
fn desktops() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    has(
        &t.send(".to-space app:b to=new"),
        "+space space-2 number=2 name=\"Desktop 2\" order=1 current",
    );
    assert_eq!(
        (t.window("a").shift.x, t.window("b").shift.x),
        (-1040.0, 0.0)
    );
    let out = t.send("!activate 0 w:space-previous seat=c:s");
    has(&out, "!activate 3 app:a seat=c:s");
    has(&out, "+state spaces desktops=\"1 2\" current=1");
    // New ones are where one is, and those that are used are shown.
    t.open("c", "width=400 height=300");
    assert_eq!(t.window("c").space, 1);
    t.send(".activate app:b");
    assert_eq!(t.window("b").shift.x, 0.0);
    // Without any window, nobody has the focus.
    has(
        &t.send(".minimize app:b seat=c:s"),
        ".focus screen seat=c:s",
    );
    has(&t.send(".activate w:space-1"), "app:c");

    let mut other = Test::new();
    other.send("+state spaces desktops=\"1 2\" current=2 +state x for=app:b space=2 x=5 y=5");
    other.open("b", "width=400 height=300");
    assert_eq!(
        (other.window("b").space, other.window("b").shift.x),
        (2, 0.0)
    );
}

#[test]
fn overview_of_windows() {
    let mut t = Test::new();
    t.open("a", "width=600 height=500 x=100 y=136");
    t.open("b", "width=600 height=500 x=300 y=200");
    let out = t.send("!activate 0 w:show-all seat=c:s");
    has(&out, ".focus overview seat=c:s");
    assert!(!out.contains("-label"));
    let (a, b) = (t.window("a").shift, t.window("b").shift);
    assert!(a.scale < 0.8 && a.scale == b.scale);
    has(&t.later(100), "@view overview opacity=1");
    has(&t.later(400), "+view app_-a-label");
    // What is in the windows doesn't get anything.
    has(
        &t.pointer("pointerdown", "app_-a-root", 200, 300),
        "handled=true",
    );
    let out = t.pointer("pointerup", "app_-a-root", 200, 300);
    has(&out, "app:a seat=c:s");
    has(&out, "-view overview-front");
    assert_eq!(t.window("a").shift, Default::default());
    has(&t.later(400), "-view overview\n");

    // Dragging one to the place for a new space
    t.send("!activate 0 w:show-all seat=c:s");
    t.pointer("pointerdown", "app_-a-root", 200, 300);
    let out = t.pointer("pointermove", "app_-a-root", 580, 60);
    has(&out, "skin-overview-space-over");
    t.pointer("pointerup", "app_-a-root", 580, 60);
    assert_eq!((t.window("a").space, t.window("b").space), (2, 1));
    has(
        &t.send("!click 0 w:space-remove-2 seat=c:s"),
        "-space space-2",
    );
    assert_eq!(t.window("a").space, 1);
    // With keys
    let chosen = |t: &Test| t.window("a").active;
    t.send("!keydown 0 w:overview key=ArrowRight seat=c:s");
    t.send("!keydown 0 w:overview key=ArrowLeft seat=c:s");
    t.send("!keydown 0 w:overview key=Enter seat=c:s");
    assert!(chosen(&t) && t.0.overview.is_none());
}

#[test]
fn minimized_windows_go_to_the_dock() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.send(".minimize app:a");
    assert!(t.window("a").shift.scale < 0.2 && !t.window("a").is_gone);
    has(&t.later(400), "class=\"absolute hidden");
    let out = t.send(".activate app:a");
    assert!(t.window("a").shift.scale < 0.2, "{out}");
    has(&t.later(100), "scale=1.0000 opacity=1");
}

#[test]
fn swiping_up_from_the_bottom() {
    let mut t = Test::new();
    t.0.set("handle", "always").unwrap();
    t.open("a", "width=400 height=300 decorations=overlay");
    t.open("b", "width=400 height=300 decorations=overlay");
    t.send(".maximize app:b");
    t.open("b", "width=1000 height=800 decorations=overlay");
    let swipe = |t: &mut Test, x: i32| {
        t.pointer("pointerdown", "app_-b-handle", 500, 790);
        t.send("!pointermove 0 app_-b-root client-x=500 client-y=780 buttons=1 seat=c:s");
        t.send(&format!(
            "!pointermove 0 app_-b-root client-x={x} client-y=600 buttons=1 seat=c:s"
        ));
    };
    swipe(&mut t, 500);
    assert!(t.window("b").shift.scale < 0.9 && t.window("b").shift.is_direct);
    // Staying there shows all.
    has(&t.later(500), "+view overview ");
    t.pointer("pointerup", "app_-b-root", 500, 600);
    t.send("!keydown 0 w:overview key=Escape seat=c:s");
    // At a side, it fills that half, and one picks something for the other.
    swipe(&mut t, 100);
    has(&t.later(500), "+view snap-hint");
    has(
        &t.pointer("pointerup", "app_-b-root", 100, 600),
        "mode=left",
    );
    t.pointer("pointerdown", "app_-a-root", 500, 500);
    t.pointer("pointerup", "app_-a-root", 500, 500);
    assert_eq!(t.window("a").mode.name(), "right");
    // Without waiting, it is put away.
    t.send(".maximize app:b");
    t.send(".activate app:b");
    swipe(&mut t, 500);
    t.pointer("pointerup", "app_-b-root", 500, 600);
    assert!(t.window("b").minimized);
}

#[test]
fn dragging_from_a_window_behind_others() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    let down = "!pointerdown 0 app_-a-root button=0 on-draggable seat=c:s";
    has(&t.send(down), "keydown capture, click capture");
    assert!(t.window("b").active);
    // Without dragging it, it is only later.
    t.pointer("click", "app_-a-root", 0, 0);
    assert!(t.window("a").active);
}

#[test]
fn sheets_hang_below_the_bar_of_their_window() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    let out = t.open("b", "width=300 height=200 parent=a sheet modal");
    // The bar is 36 high.
    assert_eq!(t.at("b"), (250.0, 136.0));
    // It slides out of that and back.
    has(&out, "+view app_-b-clip ");
    has(&out, "enter=emerge-0 exit=emerge-0");
    assert!(!out.contains("app_-b-bar") && !out.contains("app_-b-close"));
    has(&out, "app_-b-content");
    // It moves with its window, whichever of them is dragged.
    t.pointer("pointerdown", "app_-a-bar", 150, 110);
    t.pointer("pointermove", "app_-a-root", 150, 110);
    let out = t.pointer("pointermove", "app_-a-root", 160, 130);
    has(&out, "@view app_-b-clip ");
    assert_eq!(t.at("b"), (260.0, 156.0));
    t.pointer("pointerup", "app_-a-root", 160, 130);
    has(&t.send(".move app:b seat=c:s"), ".capture app_-a-root");
    t.pointer("pointerup", "app_-a-root", 160, 130);
    // It has no modes of its own, and stays in the middle.
    t.send(".maximize app:b");
    assert_eq!(t.window("b").mode, Mode::Floating);
    t.open("b", "width=400 height=200 parent=a sheet modal");
    assert_eq!(t.at("b"), (210.0, 156.0));
    t.send(".maximize app:a");
    t.open("a", "width=1000 height=764 x=100 y=136");
    assert_eq!(t.at("b"), (300.0, 36.0));
    // As large as there is space below the bar
    let out = t.open("c", "width=400 height=900 parent=a sheet");
    has(&out, "width=400 height=764 ");
    t.send(".minimize app:b");
    assert!(t.window("a").minimized);
    // Nor can windows be sheets of each other.
    t.open("a", "width=600 height=400 parent=b sheet");
    assert!(!t.window("a").is_sheet() && t.window("b").is_sheet());
    // One that has no parent is an ordinary window.
    let out = t.open("d", "width=300 height=200 parent=nobody sheet");
    has(&out, "app_-d-bar");
}

#[test]
fn dialogs_of_other_toolkits_are_sheets() {
    let mut t = Test::new();
    // The app draws its title bar, with a place for our buttons in the middle of it.
    t.open(
        "a",
        "width=600 height=400 decorations=none controls=\"8 6 84 24\"",
    );
    let (_, top) = t.at("a");
    let out = t.open(
        "b",
        "width=300 height=200 parent=a sheet modal decorations=none controls=\"8 6 84 24\" shape=rect",
    );
    assert_eq!(t.at("b").1, top + 36.0);
    // It can only be closed.
    assert!(
        out.contains("-b-close") && !out.contains("-b-minimize"),
        "{out}"
    );
    let out = t.open("c", "width=300 height=200 parent=a sheet modal");
    assert!(!out.contains("-c-close"), "{out}");
}

#[test]
fn sheets_leave_a_toolbar_visible() {
    let mut t = Test::new();
    let look = "decorations=overlay bar-height=50";
    t.open("a", &format!("width=600 height=400 x=100 y=100 {look}"));
    t.open("b", "width=300 height=200 parent=a sheet");
    assert_eq!(t.at("b"), (250.0, 150.0));
}

/// Everything can be reached without keys: others send messages, and windows have a menu.
#[test]
fn messages_for_all_windows() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    let out = t.send(".show-windows windows:manager seat=c:s");
    has(&out, "+view overview ");
    has(&out, "+window-manager manager overview");
    // Again goes back.
    let out = t.send(".show-windows windows:manager seat=c:s");
    has(&out, "!activate 1 app:a seat=c:s");
    assert!(t.0.overview.is_none());
    has(
        &t.send(".new-space windows:manager seat=c:s"),
        "order=1 current",
    );
    t.send(".previous-space windows:manager");
    assert_eq!(t.window("a").shift.x, 0.0);

    let press = |t: &mut Test, part: &str| {
        t.send(&format!(
            "!pointerdown 0 app_-a-{part} button=2 client-x=5 client-y=6 seat=c:s"
        ))
    };
    has(&press(&mut t, "bar"), "+popup window-menu x=5 y=6 seat=c:s");
    has(
        &press(&mut t, "maximize"),
        "+popup window-menu at=app_-a-maximize",
    );
    let out = t.send("!activate 0 windows:window-menu-fullscreen seat=c:s");
    has(&out, "mode=fullscreen");
    has(
        &t.send("!close 0 windows:window-menu"),
        "-popup window-menu",
    );
    // Only pointing at the button is enough, if one waits.
    t.pointer("pointerenter", "app_-a-maximize", 0, 0);
    has(&t.later(1100), "+popup window-menu ");
    t.pointer("pointerleave", "app_-a-maximize", 0, 0);
    assert!(!t.later(2500).contains("+popup"));
}

#[test]
fn corners_of_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    let out = t.send("!change 0 windows:corner-top-left value=windows");
    has(&out, "+view hot-top-left ");
    t.send("!pointerenter 0 windows:hot-top-left seat=c:s");
    assert!(t.0.overview.is_some());
    has(
        &t.send("!change 1 windows:corner-top-left value=none"),
        "-view hot-top-left",
    );
}

#[test]
fn the_desktop_and_back() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=0 y=136");
    t.open("b", "width=400 height=300 x=600 y=136");
    let show = ".show-desktop windows:manager seat=c:s";
    has(&t.send(show), "desktop-shown");
    // Each goes to the side that is closest, and nothing is active that wasn't.
    assert!(t.window("a").shift.x <= -400.0 && t.window("b").shift.x >= 400.0);
    assert!(t.window("b").active);
    let out = t.send(show);
    assert!(!out.contains("!activate"), "{out}");
    assert_eq!(t.window("a").shift, Default::default());
    // Whoever uses a window sees all of them again.
    t.send(show);
    t.send(".activate app:a");
    assert_eq!(t.window("b").shift, Default::default());
    // From the full screen, one goes to the desktop, and back there.
    t.send(".fullscreen app:a");
    t.send(show);
    assert_eq!(t.0.spaces.current, 1);
    t.send("!keydown 0 app_-a-root key=Escape seat=c:s");
    assert_eq!(t.0.spaces.current, t.window("a").space);
}

#[test]
fn windows_grow_from_where_they_were() {
    let mut t = Test::new();
    t.open("a", "width=400 height=364 x=100 y=136");
    let before = t.window("a").frame();
    let seen = |t: &Test| {
        let window = t.window("a");
        window.shift.of(window.frame())
    };
    t.send(".maximize app:a");
    // The app hasn't drawn anything yet, so it looks like before.
    let shift = t.window("a").shift;
    assert!(shift.is_direct && shift.stretch == (1.0, 1.0));
    t.open("a", "width=1000 height=764 x=100 y=136");
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    let from = seen(&t);
    assert!(near(from.at.x, before.at.x) && near(from.at.y, before.at.y));
    assert!(near(from.size.w, before.size.w) && near(from.size.h, before.size.h));
    has(&t.later(100), "scale-x=1.0000 scale-y=1.0000");
    t.later(1000);
    assert!(t.window("a").morph.is_none());
    // One that is dragged is where the pointer is.
    t.send(".unmaximize app:a");
    t.pointer("pointerdown", "app_-a-bar", 150, 110);
    assert_eq!(t.window("a").shift, Default::default());
}

#[test]
fn docks_say_where_windows_go() {
    let mut t = Test::new();
    t.send("+dock-place launcher:place-1 window=app:a x=300 y=750 width=40 height=40");
    t.open("a", "width=400 height=300 x=100 y=136");
    t.send(".minimize app:a");
    let shift = t.window("a").shift;
    assert_eq!((shift.x, shift.opacity), (20.0, 0.0));
    // It stays there, in front of the dock, if that has space for it.
    let out = t.send("@dock-place launcher:place-1 x=400 shows");
    has(&out, "order=651");
    let shift = t.window("a").shift;
    assert_eq!((shift.x, shift.opacity), (120.0, 1.0));
    assert!(!t.later(500).contains("hidden"));
    // All windows are also those that are minimized.
    t.send(".show-windows windows:manager seat=c:s");
    assert!(t.0.is_picked_from("app:a") && t.window("a").minimized);
    t.send("!keydown 0 w:overview key=Enter seat=c:s");
    assert!(!t.window("a").minimized);
    assert_eq!(t.window("a").shift, Default::default());
}

#[test]
fn swiping_between_windows() {
    let mut t = Test::new();
    t.0.set("handle", "always").unwrap();
    for name in ["a", "b", "c"] {
        t.open(name, "width=400 height=300 decorations=overlay");
        t.send(&format!(".maximize app:{name}"));
        t.open(name, "width=1000 height=800 decorations=overlay");
    }
    t.send(".minimize app:b");
    t.send(".activate app:a");
    t.send(".activate app:c");
    // It follows from the first pixel, and the one that was used before is next to it.
    t.pointer("pointerdown", "app_-c-handle", 500, 790);
    let moved = |t: &mut Test, name: &str, x: i32| {
        t.send(&format!(
            "!pointermove 0 app_-{name}-root client-x={x} client-y=790 buttons=1 seat=c:s"
        ))
    };
    moved(&mut t, "c", 502);
    assert_eq!(t.window("c").shift.x, 2.0);
    moved(&mut t, "c", 800);
    assert_eq!(
        (t.window("c").shift.x, t.window("a").shift.x),
        (300.0, -740.0)
    );
    let out = t.pointer("pointerup", "app_-c-root", 800, 790);
    has(&out, "+view swipe-catch");
    assert!(t.window("a").active && t.window("a").shift.speed.is_some());
    // While that is on its way, one can go on to the next one, although it was put away.
    t.pointer("pointerdown", "swipe-catch", 500, 790);
    moved(&mut t, "a", 501);
    assert!(t.window("a").shift.is_direct && t.window("a").shift.x < -300.0);
    moved(&mut t, "a", 1600);
    t.pointer("pointerup", "app_-a-root", 1600, 790);
    assert!(t.window("b").active && !t.window("b").minimized);
    has(&t.later(1000), "-view swipe-catch");
    assert_eq!(t.window("b").shift, Default::default());
}

#[test]
fn panels_that_stay_in_the_full_screen() {
    let mut t = Test::new();
    t.send("+reserve panel:space top=32 always +reserve launcher:space side=left dock");
    t.open("a", "width=400 height=300");
    has(&t.send(".fullscreen app:a"), "width=1000 height=768");
    assert_eq!(t.at("a"), (0.0, 32.0));
    assert_eq!(t.window("a").look.dock, Side::Left);
    has(&t.send("@reserve panel:space ~always"), "height=800");
}

#[test]
fn sheets_get_another_size_step_by_step() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    let out = t.open("b", "width=300 height=200 parent=a sheet modal");
    has(&out, "transition=\"emerge 350ms ease-in-out\"");
    assert!(!out.contains("clip-corners=true"), "{out}");

    // The content has its final size, and the frame gets there, also while it still slides out.
    let out = t.open("b", "width=400 height=320 parent=a sheet modal");
    has(
        &out,
        "emerge 350ms ease-in-out, width 200ms ease-out, height 200ms ease-out",
    );
    has(&out, "top=0 clip-corners=true");
    has(
        &out,
        "top=0 width=400 height=320 class=\"absolute self-center @window\"",
    );
    assert!(!out.contains("!configure"), "{out}");
    assert_eq!(t.at("b"), (200.0, 136.0));

    // Smaller again, before it is there: there is space for all of that, around the same middle.
    let out = t.open("b", "width=300 height=100 parent=a sheet modal");
    has(&out, "left=160 top=136 width=480 height=370");
    assert_eq!(t.window("b").room(), Size { w: 400.0, h: 320.0 });
    // Something else that changes doesn't matter.
    let out = t.open("b", "width=300 height=100 parent=a sheet modal title=B");
    has(&out, "height 200ms");
    // Its window is dragged meanwhile, which it follows at once.
    t.pointer("pointerdown", "app_-a-bar", 150, 110);
    t.pointer("pointermove", "app_-a-root", 150, 110);
    let out = t.pointer("pointermove", "app_-a-root", 160, 130);
    has(&out, "left=170 top=156 ");
    assert!(!out.contains("left 200ms"), "{out}");
    t.pointer("pointerup", "app_-a-root", 160, 130);

    let out = t.later(1000);
    has(&out, "left=220 top=156 width=380 height=150");
    has(&out, "transition=\"emerge 350ms ease-in-out\"");
    has(&out, "clip-corners=false");
    assert!(t.window("b").growth.is_none());
}

#[test]
fn sheets_that_are_too_high_are_cut_off() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    t.open("b", "width=300 height=200 parent=a sheet");
    let out = t.open("b", "width=300 height=900 parent=a sheet");
    assert_eq!(out.matches("!configure").count(), 1, "{out}");
    has(&out, "width=300 height=664 x=250");
    let drawn = |t: &Test| t.window("b").drawn().h;
    assert_eq!(drawn(&t), 664.0);
    // If the app doesn't do that, it isn't asked again.
    let out = t.later(1000);
    has(&out, "clip-corners=true");
    assert!(!out.contains("!configure"), "{out}");
    // The frame is there already when it does.
    let out = t.open("b", "width=300 height=664 parent=a sheet");
    assert!(
        !out.contains("!configure") && !out.contains("height 200ms"),
        "{out}"
    );
    has(&out, "clip-corners=false");
    assert_eq!(drawn(&t), 664.0);
}

#[test]
fn only_windows_that_people_cannot_resize_grow() {
    let mut t = Test::new();
    let place = "x=100 y=136";
    t.open("a", &format!("width=400 height=300 {place} fixed"));
    let out = t.open("a", &format!("width=400 height=500 {place} fixed"));
    has(&out, "height 200ms ease-out, left 200ms ease-out");
    has(&out, "+view app_-a-mask ");
    has(&out, "top=36 clip-corners=true");
    assert_eq!(t.at("a"), (100.0, 100.0));
    // Whoever moves it doesn't want to wait for that.
    t.send(".move app:a seat=c:s");
    assert!(t.window("a").growth.is_none());
    t.pointer("pointerup", "app_-a-root", 0, 0);

    t.open("b", "width=400 height=300");
    let out = t.open("b", "width=400 height=500");
    assert!(!out.contains("200ms ease-out, left"), "{out}");
    assert!(!out.contains("app_-b-mask"), "{out}");
    t.open("c", "width=400 height=300 fixed decorations=none");
    let out = t.open("c", "width=400 height=500 fixed decorations=none");
    assert!(!out.contains("height 200ms"), "{out}");
}

const SQUARES: &str =
    "titlebars=always window-buttons=right window-title=left window-signs=squares";
const BOXES: &str = "titlebars=always window-signs=boxes";

#[test]
fn without_a_theme_nothing_says_how_windows_are_built() {
    let mut t = Test::new();
    t.open(
        "a",
        "width=400 height=300 decorations=overlay bar-height=44",
    );
    let out = t.send("+appearance settings:look color-scheme=light");
    assert!(!out.contains("app_-a"), "{out}");
    let window = t.window("a");
    assert_eq!((window.bar(), window.radius()), (0.0, 12.0));
}

#[test]
fn title_bars_for_all_windows() {
    let mut t = Test::new();
    let overlay = "width=400 height=300 x=100 y=200 decorations=overlay bar-height=44";
    let out = t.open("a", overlay);
    has(&out, "safe-area=\"44 0 0 0\"");
    let out = t.send("+appearance settings:look titlebars=always");
    // The content stays where it is, and nothing is on top of it any more.
    assert_eq!(t.at("a"), (100.0, 164.0));
    assert_eq!(t.window("a").content().y, 200.0);
    has(&out, "-view app_-a-buttons");
    has(&out, "+view app_-a-bar ");
    has(&out, "safe-area=\"0 0 0 0\" safe-corners=\"0 0 0 0\"");
    has(&out, "height=336");
    // Its toolbar still moves it.
    let toolbar = "!pointerdown 0 app_-a-content client-x=300 client-y=230 button=0 seat=c:s";
    has(&t.send(toolbar), "handled=true");
    assert!(!t.0.drags.is_empty());
    t.pointer("pointerup", "app_-a-root", 300, 230);
    let below = "!pointerdown 0 app_-a-content client-x=300 client-y=260 button=0 seat=c:s";
    has(&t.send(below), "handled=false");

    // Sheets hang below the toolbar, where they were.
    t.open("s", "width=200 height=100 parent=a sheet");
    assert_eq!(t.at("s").1, 244.0);
    let out = t.send("-appearance settings:look");
    has(&out, "-view app_-a-bar");
    assert_eq!((t.at("a"), t.at("s").1), ((100.0, 200.0), 244.0));

    // Those that draw everything themselves stay as they are.
    let mut t = Test::new();
    t.open("n", "width=400 height=300 x=100 y=200 decorations=none");
    let out = t.send("+appearance settings:look titlebars=always");
    assert!(!out.contains("app_-n-bar"), "{out}");
    assert_eq!(t.at("n"), (100.0, 200.0));
}

#[test]
fn windows_that_fill_something_get_another_size_with_a_theme() {
    let mut t = Test::new();
    let overlay = "width=400 height=300 x=100 y=200 decorations=overlay";
    t.open("a", overlay);
    t.send(".maximize app:a");
    t.open("a", "width=1000 height=800 x=100 y=200 decorations=overlay");
    let out = t.send(&format!("+appearance settings:look {SQUARES}"));
    has(&out, "width=1000 height=774 ");
    assert_eq!(t.at("a"), (0.0, 0.0));
    let place = t.window("a").floating.0;
    assert_eq!((place.x, place.y), (100.0, 174.0));

    // One at the top can't go further up, so its content goes down, once.
    let mut t = Test::new();
    t.open("b", "width=400 height=300 x=100 y=0 decorations=overlay");
    for y in [26.0, 26.0] {
        t.send(&format!("+appearance settings:look {SQUARES}"));
        assert_eq!(t.window("b").content().y, y);
        t.send("-appearance settings:look");
        assert_eq!(t.window("b").content().y, y);
    }
}

#[test]
fn buttons_with_signs() {
    let mut t = Test::new();
    t.send(&format!("+appearance settings:look {SQUARES}"));
    let out = t.open("a", "width=400 height=300 icon=\"$img(1)\"");
    has(&out, "height=26");
    // Three of them, and a bit of space before the last one
    has(&out, "top=0 right=0 width=70 height=26");
    has(&out, "left-[4px] top-[4px] w-[20px] h-[18px]");
    has(&out, "+view app_-a-closesign1 ");
    has(&out, "+view app_-a-appicon ");
    has(&out, "skin-window-frame");
    has(&out, "box-shadow=none");
    assert!(!out.contains("app_-a-tray"), "{out}");
    let out = t.pointer("pointerenter", "app_-a-close", 0, 0);
    has(&out, "skin-window-button-hover");
    // Fingers see what there is, so they don't have to show it first.
    let touch = "client-x=0 client-y=0 button=0 seat=c:s pointer-type=touch";
    t.send(&format!("!pointerdown 0 app_-a-close {touch}"));
    has(
        &t.send(&format!("!click 0 app_-a-close {touch}")),
        "!close 0 app:a",
    );

    let out = t.send(&format!("+appearance settings:look {BOXES}"));
    has(&out, "-view app_-a-bar");
    has(&out, "+view app_-a-buttons2 ");
    has(&out, "+view app_-a-lineleft ");
    has(&out, "skin-titlebar-lines-active");
    let out = t.send("-appearance settings:look");
    has(&out, "+view app_-a-tray ");
    assert!(!out.contains("+view app_-a-buttons2"), "{out}");
}

#[test]
fn a_window_from_before_a_crash_gets_its_title_bar_later() {
    let mut t = Test::new();
    t.send("+state a for=app:a x=100 y=174 mode=floating bar=26");
    t.open("a", "width=400 height=300 decorations=overlay");
    assert_eq!(t.window("a").content().y, 200.0);
    t.send(&format!("+appearance settings:look {SQUARES}"));
    assert_eq!(t.at("a").1, 174.0);
}

#[test]
fn title_bars_with_the_sizes_of_a_theme() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=200");
    let sizes =
        "titlebar-height=18 window-button-width=16 window-button-height=14 window-frame-width=4";
    let out = t.send(&format!("+appearance settings:look {SQUARES} {sizes}"));
    assert_eq!(t.window("a").content().y, 200.0);
    has(&out, "height=18");
    has(&out, "w-[16px] h-[14px]");
    // The buttons are 2 px from the edges, and all of that is theirs.
    has(&out, "top=0 right=0 width=54 height=18");
    let sizes =
        "titlebar-height=20 window-frame-width=6 window-frame-top=2 window-button-height=13";
    let out = t.send(&format!("+appearance settings:look {BOXES} {sizes}"));
    has(&out, "left-[-6px] top-[-2px] right-[-6px] bottom-[-6px]");
    has(&out, "border-[6px] border-t-[2px]");
    has(&out, "h-[12px]");
    assert_eq!(t.window("a").content().y, 200.0);
}

#[test]
fn sizes_that_make_no_sense() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    for (value, bar, button, frame) in [
        ("0", 16.0, (11.0, 11.0), 2.0),
        ("-5", 16.0, (11.0, 11.0), 2.0),
        ("1000000", 48.0, (24.0, 24.0), 8.0),
        ("nan", 26.0, (20.0, 18.0), 4.0),
        ("inf", 26.0, (20.0, 18.0), 4.0),
        ("''", 26.0, (20.0, 18.0), 4.0),
    ] {
        t.send(&format!(
            "+appearance settings:look {SQUARES} titlebar-height={value} window-button-width={value} \
             window-button-height={value} window-frame-width={value}"
        ));
        let look = t.window("a").look;
        let found = (look.bar(), look.button(), look.frame());
        assert_eq!(found, (bar, button, (frame, frame)), "{value}");
    }
    // The title fits, also if text is larger, and the dots do.
    t.send(&format!(
        "+appearance settings:look {SQUARES} titlebar-height=18 text-scale=1.5"
    ));
    assert_eq!(t.window("a").bar(), 24.0);
    t.send("+appearance settings:look titlebar-height=0");
    assert_eq!(t.window("a").bar(), 28.0);
    t.send("+appearance settings:look");
    assert_eq!(t.window("a").bar(), 36.0);
}

#[test]
fn hidden_boxes_show_up_first() {
    let mut t = Test::new();
    t.send(&format!("+appearance settings:look {BOXES}"));
    t.open("a", "width=400 height=300");
    let out = t.open("b", "width=400 height=300");
    has(&out, "@view app_-a-line");
    has(&out, "skin-window-button skin-window-button-inactive");
    // All of them show up if one points at any.
    let out = t.pointer("pointerenter", "app_-a-buttons2", 0, 0);
    assert!(!out.contains("skin-window-button-inactive"), "{out}");
    has(&out, "+view app_-a-close ");
    let out = t.pointer("pointerleave", "app_-a-buttons2", 0, 0);
    has(&out, "skin-window-sign-inactive");

    let touch = "client-x=0 client-y=0 button=0 seat=c:s pointer-type=touch";
    let mut tap = || {
        t.send(&format!(
            "!pointerdown 0 app_-a-root target=w:app_-a-close {touch}"
        ));
        t.send(&format!("!pointerdown 0 app_-a-close {touch}"));
        t.send(&format!("!click 0 app_-a-close {touch}"))
    };
    assert!(!tap().contains("!close"));
    has(&tap(), "!close 0 app:a");
}

#[test]
fn title_bars_without_a_theme() {
    let mut t = Test::new();
    t.send("+appearance settings:look titlebars=always");
    let out = t.open(
        "a",
        "width=400 height=300 decorations=overlay bar-height=52",
    );
    has(&out, "+view app_-a-tray ");
    has(&out, "skin-titlebar-active");
    has(&out, "safe-area=\"0 0 0 0\" safe-corners=\"0 0 0 0\"");
    // What is in it would be round at the top otherwise.
    has(&out, "@window rounded-b-window");
    assert!(!out.contains("skin-window-frame"), "{out}");
    let out = t.send("+appearance settings:look");
    assert!(!out.contains("@window rounded-b-window"), "{out}");
    has(&out, "safe-area=\"52 0 0 0\"");
}
