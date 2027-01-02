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
        let buttons = if kind == "pointermove" {
            "buttons=1"
        } else {
            ""
        };
        self.send(&format!(
            "!{kind} 0 {part} client-x={x} client-y={y} button=0 {buttons} seat=c:s"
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

#[test]
fn apps_hear_how_people_write() {
    let mut t = Test::new();
    let out = t.open("a", "width=400 height=300");
    assert!(!out.contains("direction="), "{out}");
    let out = t.send("+appearance settings:a direction=vertical");
    has(&out, "!configure");
    has(&out, "direction=vertical");
    let out = t.send("@appearance settings:a color-scheme=dark");
    assert!(!out.contains("direction="), "{out}");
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
    let out = t.open("b", "width=400 height=300 parent=a modal");
    has(&out, " focus-instead=app_-a-root");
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
    // It may still be a click.
    let out = t.pointer("pointerdown", "app_-a-bar", 150, 110);
    assert!(!out.contains(".capture"), "{out}");
    t.pointer("pointermove", "app_-a-root", 150, 112);
    assert_eq!(t.at("a"), (100.0, 100.0));
    let out = t.pointer("pointermove", "app_-a-root", 160, 130);
    has(&out, ".capture app_-a-root");
    has(&out, "left=110 top=120");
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
fn windows_get_smaller_below_the_pointer() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.pointer("dblclick", "app_-a-bar", 150, 110);
    assert_eq!(t.window("a").mode, Mode::Maximized);
    t.open("a", "width=1000 height=764 x=100 y=136");
    t.later(1000);
    t.later(2000);
    assert!(t.window("a").morph.is_none());

    t.pointer("pointerdown", "app_-a-bar", 500, 10);
    t.pointer("pointermove", "app_-a-root", 500, 40);
    // It is where it was, but for what the pointer has moved, until the app has drawn it.
    let from = |t: &Test| {
        let shift = t.window("a").shift;
        assert!(shift.is_direct);
        (shift.x, shift.y)
    };
    assert_eq!((t.at("a"), from(&t)), ((300.0, 22.0), (-300.0, 8.0)));
    t.pointer("pointermove", "app_-a-root", 600, 140);
    assert_eq!((t.at("a"), from(&t)), ((400.0, 122.0), (-300.0, 8.0)));
    let out = t.open("a", "width=400 height=300 x=100 y=136");
    has(&out, "width spring(500,44) 40ms");
    assert!(!out.contains("left physics-spring"), "{out}");
    from(&t);
    // Now it gets to the pointer, which goes on moving it.
    has(&t.later(100), "translate-x=0.0");
    t.pointer("pointermove", "app_-a-root", 610, 140);
    assert_eq!(t.at("a"), (410.0, 122.0));
    assert_eq!(t.window("a").shift, Default::default());
    t.pointer("pointerup", "app_-a-root", 610, 140);
    t.later(1000);
    t.later(2000);
    assert!(t.window("a").morph.is_none() && !t.window("a").is_torn);
}

#[test]
fn edges_stop_where_they_meet() {
    let start = || {
        let mut t = Test::new();
        t.open("b", "width=300 height=300 x=600 y=136");
        t.open("a", "width=300 height=300 x=200 y=136");
        t
    };
    let moved = |t: &mut Test, x: i32, flags: &str| {
        t.send(&format!(
            "!pointermove 0 app_-a-root client-x={x} client-y=110 buttons=1 seat=c:s {flags}"
        ))
    };
    let mut t = start();
    t.pointer("pointerdown", "app_-a-bar", 250, 110);
    for (x, flags, at) in [
        (345, "", 295.0),
        (352, "", 300.0),
        (356, "", 306.0),
        (340, "", 290.0),
        (352, "mod-meta", 302.0),
    ] {
        moved(&mut t, x, flags);
        assert_eq!(t.at("a").0, at, "{x} {flags}");
    }

    let mut t = start();
    t.pointer("pointerdown", "app_-a-right", 500, 110);
    moved(&mut t, 500, "");
    has(&moved(&mut t, 602, ""), "width=400 height=300");
    has(&moved(&mut t, 602, "mod-meta"), "width=402 height=300");
    // In proportion, and then around the middle
    has(&moved(&mut t, 530, "mod-shift"), "width=330 height=330");
    has(&moved(&mut t, 550, "mod-alt"), "width=400 height=300");
    assert_eq!(t.at("a"), (200.0, 100.0));
    t.open("a", "width=400 height=300 x=200 y=136");
    assert_eq!(t.at("a"), (150.0, 100.0));
    has(&moved(&mut t, 550, ""), "width=350 height=300");
    t.open("a", "width=350 height=300 x=200 y=136");
    assert_eq!(t.at("a"), (200.0, 100.0));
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
fn windows_make_room_for_a_panel_at_the_left() {
    let mut t = Test::new();
    t.open("a", "width=800 height=300");
    let before = t.window("a").at;
    assert!(before.x < 144.0);
    has(&t.send("+reserve panel:menu-space left=144"), "left=144 ");
    assert_eq!(t.window("a").at.y, before.y);
    // It stays there.
    t.send("-reserve panel:menu-space");
    assert_eq!(t.window("a").at.x, 144.0);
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

/// A keyboard that is always there makes the screen lower.
#[test]
fn windows_get_lower_above_a_keyboard() {
    let screen = |t: &mut Test, height: u32, inset: u32| {
        let inset_prop = if inset > 0 {
            format!("inset-bottom={inset}")
        } else {
            String::new()
        };
        t.send(&format!(
            "!resize 0 screen width=1000 height={height} \
             +screen c:s name=S x=0 y=0 width=1000 height={height} scale=1 main {inset_prop}"
        ))
    };
    let mut t = Test::new();
    screen(&mut t, 800, 0);
    t.open("a", "width=400 height=600 x=100 y=136");
    t.open("small", "width=400 height=100 x=100 y=136");
    t.open("moved", "width=400 height=600 x=100 y=136");
    let out = screen(&mut t, 400, 400);
    has(&out, "width=400 height=364");
    assert_eq!(t.at("a"), (100.0, 0.0));
    assert_eq!(t.at("small"), (100.0, 100.0));
    for name in ["a", "moved"] {
        t.send(&format!("@app-window app:{name} width=400 height=364"));
    }
    t.0.windows.get_mut("app:moved").unwrap().at.x = 300.0;
    let out = screen(&mut t, 800, 0);
    has(&out, "width=400 height=600");
    assert_eq!(t.at("a"), (100.0, 100.0));
    // Someone wanted that one there.
    assert_eq!(t.at("moved"), (300.0, 0.0));
    assert!(t.window("moved").shrunk.is_none());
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
    let out = t.open("b", "width=400 height=300 parent=a modal");
    // Nothing in it gets anything, such as a button that only waits for the pointer to be released.
    has(
        &out,
        "+view app_-a-cover class=\"absolute inset-0 pointer-events-auto\"",
    );
    let click = "!pointerdown 0 windows:app_-a-root button=0 seat=c:s";
    let out = t.send(&format!("{click} target=app:content"));
    has(&out, "!activate 2 app:b");
    has(&out, "handled=true");
    assert!(t.window("b").active);
    // Its bar still works.
    let out = t.send(&format!("{click} target=windows:app_-a-close"));
    has(&out, "handled=false");
    has(&t.send("!click 0 windows:app_-a-close"), "!close 0 app:a");
    // It is the content for whoever wants to move the window.
    let out = t.send(&format!("{click} target=windows:app_-a-cover"));
    has(&out, "handled=true");
    has(&t.send("-app-window app:b"), "-view app_-a-cover");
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

    // With a controller, whoever asks says when it is done.
    t.send(".switch-next windows:manager seat=c:s");
    has(&t.later(200), "+view switcher ");
    has(
        &t.send(".switch-done windows:manager seat=c:s"),
        "!activate",
    );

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
fn windows_fit_when_everything_gets_larger() {
    let mut t = Test::new();
    t.send("+display c:display scale=1");
    t.open("a", "width=700 height=500 x=250 y=136");
    t.open("b", "width=300 height=200 x=100 y=136");
    // Only a smaller screen changes nothing about sizes.
    let out = t.send("!resize 0 screen width=600 height=400");
    assert!(!out.contains("!configure"), "{out}");
    t.send("!resize 1 screen width=1000 height=800");
    let at = t.at("b");
    t.send("+display c:display scale=2");
    let out = t.send("!resize 2 screen width=500 height=400");
    has(&out, "width=500 height=364");
    assert_eq!(t.at("a"), (0.0, 0.0));
    assert_eq!(t.at("b"), at);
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
    let sign = |alpha| {
        format!("dark:border-[#00e600]/{alpha} light:border-[#00a82d]/{alpha} transition-colors")
    };
    has(&out, &sign(100));
    let out = t.send("!pointerleave 0 app_-a-buttons seat=c:s");
    has(&out, &sign(0));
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
    // Something else was clicked there before.
    t.pointer("click", "app_-a-content", 150, 130);
    t.pointer("pointerdown", "app_-a-root", 150, 130);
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
    touch(&mut t, "pointerdown", "root", 120);
    touch(&mut t, "pointerdown", "close", 120);
    assert!(!touch(&mut t, "click", "close", 120).contains("!close"));
    touch(&mut t, "pointerleave", "buttons", 120);
    assert!(t.window("a").usage.is_open);
    touch(&mut t, "pointerdown", "close", 120);
    has(&touch(&mut t, "click", "close", 120), "!close 0 app:a");

    // The bar at the bottom is only there in the full screen.
    assert!(!t.window("a").has_handle());
    t.send(".fullscreen app:a");
    let out = t.open("a", "width=1000 height=800 decorations=overlay");
    has(&out, "safe-area=\"0 0 20 0\"");

    // One can want it always, never, or the buttons on the other side.
    let out = t.send("!change 0 windows:handle value=never");
    has(&out, "safe-area=\"0 0 0 0\"");
    t.send(".unfullscreen app:a");
    let out = t.send("!change 0 windows:buttons value=right");
    has(&out, "safe-corners=\"0 80 0 0\"");
}

#[test]
fn a_quick_click_on_the_title_bar_is_no_drag() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=100");
    let leave = "!pointerleave 0 app_-a-root client-x=600 client-y=400 seat=c:s";
    // Nobody says that the button was released, as nothing has the pointer yet.
    t.pointer("pointerdown", "app_-a-bar", 300, 110);
    assert!(!t.send(leave).contains(".capture"));
    t.pointer("pointermove", "app_-a-root", 600, 400);
    assert_eq!(t.window("a").at.x, 100.0);
    // With the button, it is a fast drag.
    t.pointer("pointerdown", "app_-a-bar", 300, 110);
    has(
        &t.send(&format!("{leave} buttons=1")),
        ".capture app_-a-root",
    );
    assert_eq!(t.window("a").at.x, 400.0);
}

/// The menu bar comes to the front of a window in the full screen, and the title bar with it.
#[test]
fn a_title_bar_in_the_full_screen() {
    let mut t = Test::new();
    t.send("+reserve panel:space top=32");
    t.open("a", "width=400 height=300 title=A");
    t.open("b", "width=400 height=300 title=B decorations=overlay");
    // A theme can want a title bar for windows with a toolbar at the top, too.
    for (name, look) in [("a", ""), ("b", "decorations=overlay")] {
        if name == "b" {
            t.send("+appearance settings:look titlebars=always");
        }
        t.send(&format!(".fullscreen app:{name}"));
        t.open(name, &format!("width=1000 height=800 {look}"));
        let out = t.send("@reserve panel:space over=32");
        has(&out, &format!("+view app_-{name}-fullbar "));
        assert!(!out.contains("!configure"), "{out}");
        assert_eq!(out.matches("-fullbar ").count(), 1, "{out}");
        has(&out, "top=32 height=36");
        has(&out, &format!("+view app_-{name}-buttons "));
        // The menu bar stays while the pointer is at it.
        let bar = format!("app_-{name}-fullbar");
        has(&t.pointer("pointerenter", &bar, 500, 50), "title-bar-used");
        let out = t.pointer("pointerleave", &bar, 500, 100);
        has(&out, "+window-manager manager");
        assert!(!out.contains("title-bar-used"), "{out}");
        has(
            &t.send("@reserve panel:space ~over"),
            &format!("-view app_-{name}-fullbar"),
        );
        t.send(&format!(".unfullscreen app:{name}"));
        t.open(name, &format!("width=400 height=300 {look}"));
    }
}

/// A window with a toolbar at the top gets no title bar on top of that, but goes down with all that is in it.
#[test]
fn the_menu_bar_pushes_toolbars_down() {
    let mut t = Test::new();
    let look = "decorations=overlay bar-height=44";
    t.send("+reserve panel:space top=32");
    t.open("a", &format!("width=400 height=300 {look}"));
    let floating = t.window("a").covered();
    t.send(".fullscreen app:a");
    t.open("a", &format!("width=1000 height=800 {look}"));
    assert_eq!(t.window("a").covered().top, 0.0);
    let out = t.send("@reserve panel:space over=32");
    assert!(!out.contains("fullbar"), "{out}");
    has(&out, "translate-y-[32px]");
    has(&out, "overflow-clip");
    has(&out, "opacity-100");
    // Its size stays, but it hears what will be covered.
    let told = out.split("!configure").nth(1).expect("it is told");
    let told = told.split('\x1b').next().unwrap();
    assert!(
        !told.contains(" width=") && !told.contains(" height="),
        "{told}"
    );
    has(told, "y=32 ");
    has(told, "safe-area=\"44 0 0 0\"");

    // The toolbar makes room bit by bit.
    let left = |t: &Test| t.window("a").covered().left;
    has(&t.later(60), "safe-corners=");
    assert!(left(&t) > 0.0 && left(&t) < floating.left);
    t.later(300);
    assert_eq!(t.window("a").covered(), floating);

    // The menu bar stays while the pointer is at the toolbar, which can't be dragged.
    let at = |t: &mut Test, y: i32| t.pointer("pointermove", "app_-a-root", 500, y);
    has(&at(&mut t, 70), "title-bar-used");
    let out = at(&mut t, 74);
    assert!(!out.contains("+window-manager"), "{out}");
    t.pointer("pointerdown", "app_-a-content", 500, 60);
    assert!(!t.window("a").is_grabbed);
    let out = at(&mut t, 90);
    has(&out, "+window-manager manager");
    assert!(!out.contains("title-bar-used"), "{out}");

    let out = t.send("@reserve panel:space ~over");
    has(&out, "translate-y-[0px]");
    has(&out, "opacity-0");
    // The buttons are there until they have faded.
    assert!(t.window("a").around_buttons() > 0.0);
    has(&t.later(300), "safe-corners=\"0 0 0 0\"");
    assert_eq!(t.window("a").around_buttons(), 0.0);
    assert!(!t.window("a").has_room());

    // The button leaves the full screen, and nothing is left of it.
    t.send("@reserve panel:space over=32");
    t.later(300);
    let (_, mode) = t.press_size("a", "");
    assert_eq!(mode, Mode::Floating);
    let out = t.open("a", &format!("width=400 height=300 {look}"));
    assert!(!out.contains("translate-y-["), "{out}");
    assert_eq!(t.window("a").covered(), floating);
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
    // It has to be pressed for a moment. Otherwise, that moves the window.
    let press = |t: &mut Test| {
        has(
            &t.pointer("pointerdown", "app_-a-proxy", 200, 80),
            "handled=false",
        );
        t.pointer("pointerdown", "app_-a-bar", 200, 80);
    };
    press(&mut t);
    let moved = |t: &mut Test, x: i32| {
        t.send(&format!(
            "!pointermove 0 app_-a-proxy client-x={x} client-y=80 buttons=1 seat=c:s"
        ))
    };
    let out = moved(&mut t, 210);
    assert!(
        out.contains("handled=false") && !out.contains("+drag"),
        "{out}"
    );
    t.pointer("pointermove", "app_-a-root", 210, 80);
    t.pointer("pointerup", "app_-a-root", 210, 80);
    press(&mut t);
    std::thread::sleep(proxy::HOLD);
    assert!(!moved(&mut t, 202).contains("+drag"));
    has(&moved(&mut t, 210), "+drag file1 types=");
    assert!(t.0.drags.is_empty() && !t.window("a").is_grabbed);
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
fn menus_of_titles_have_the_folders() {
    let mut t = Test::new();
    t.send("+application apps:byo-explorer app-id=org.byo.Explorer");
    t.open("a", "width=400 height=300 x=100 y=100 path=/tmp/a.txt");
    let out = t.send("!pointerdown 0 app_-a-clip client-x=200 client-y=80 button=2 seat=c:s");
    has(&out, "+popup path-menu x=200 y=80 seat=c:s");
    has(&out, "+menu-item path-menu-0 label=a.txt");
    has(&out, "+menu-item path-menu-1 label=tmp");
    has(&out, "+menu-item path-menu-2 label=Computer");
    let out = t.send("!activate 0 path-menu-1 seat=c:s");
    has(&out, "?launch 0 apps:byo-explorer paths=\"/tmp\" seat=c:s");
    has(&t.send("!close 0 path-menu"), "-popup path-menu");

    // ⌘ does that, too, as long as the window isn't moved with it.
    for (x, opens) in [(200, true), (300, false)] {
        t.send(
            "!pointerdown 0 app_-a-root client-x=200 client-y=80 button=0 mod-meta seat=c:s \
             target=windows:app_-a-title",
        );
        for x in [200, x] {
            t.send(&format!(
                "!pointermove 0 app_-a-root client-x={x} client-y=80 buttons=1 seat=c:s"
            ));
        }
        let out = t.pointer("pointerup", "app_-a-root", x, 80);
        assert_eq!(out.contains("+popup path-menu"), opens, "{out}");
    }
}

#[test]
fn titles_in_toolbars() {
    let mut t = Test::new();
    let out = t.send(
        "?expand 1 app:t kind=document-title path=/tmp/a.png title=a.png note=\"3 of 4\" edited",
    );
    has(&out, "+file-icon title1-file path=\"/tmp/a.png\"");
    has(&out, "content=\"3 of 4  ·  Edited\"");
    let out = t.send("!pointerdown 0 title1-texts client-x=5 client-y=5 button=2 seat=c:s");
    has(&out, "+popup path-menu");
    // It keeps its IDs.
    let out = t.send("?expand 2 app:t kind=document-title title=New");
    assert!(
        out.contains("+text title1-name content=New") && !out.contains("+file-icon"),
        "{out}"
    );
    t.send("-document-title app:t");
    has(
        &t.send("!pointerdown 0 title1-texts button=2 seat=c:s"),
        "handled=false",
    );
}

#[test]
fn title_bars_say_what_toolbars_would() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 decorations=overlay title=Viewer");
    let title = "kind=document-title window=a path=/tmp/a.png note=\"3 of 4\"";
    let out = t.send(&format!("?expand 1 app:t {title}"));
    has(
        &out,
        "+view title1-root class=\"min-w-0 max-w-full flex-row items-center gap-1.5\"",
    );
    let out = t.send("+appearance settings:look titlebars=always");
    has(&out, "gap-1.5 hidden");
    has(&out, "+file-icon app_-a-file path=\"/tmp/a.png\"");
    has(&out, "a.png  —  3 of 4");
    let out = t.send(&format!("?expand 2 app:t {title} edited"));
    has(&out, "a.png  —  3 of 4  ·  Edited");
    // Its icon is that of the file.
    has(
        &t.pointer("pointerdown", "app_-a-proxy", 5, 5),
        ".capture app_-a-proxy",
    );
    let out = t.send("+appearance settings:look");
    has(
        &out,
        "@view title1-root class=\"min-w-0 max-w-full flex-row items-center gap-1.5\"",
    );
    // One that is somewhere else stays.
    t.send("+appearance settings:look titlebars=always");
    has_not_hidden(&t.send("?expand 3 app:u kind=document-title path=/tmp/b.png"));
}

#[track_caller]
fn has_not_hidden(out: &str) {
    assert!(!out.contains("hidden"), "{out}");
}

#[test]
fn windows_come_out_of_what_was_opened() {
    let mut t = Test::new();
    let opened = ".opens manager app=apps:viewer paths=/tmp/a.png from=\"10 20 64 64\"";
    t.send(opened);
    // Something else that opens at the same time isn't from there.
    let out = t.open("other", "width=400 height=300 path=/tmp/b.png");
    assert!(!out.contains("opacity=0"), "{out}");
    let out = t.open("a", "width=400 height=364 x=300 y=200 path=/tmp/a.png");
    has(&out, "scale=0.1600 opacity=0");
    let out = t.later(60);
    has(&out, "scale=1.0000 opacity=1");
    assert!(!out.contains("exit="), "{out}");
    // It only counts once.
    let out = t.open("again", "width=400 height=300 path=/tmp/a.png");
    assert!(!out.contains("opacity=0"), "{out}");
    // One that takes too long appears as always.
    t.send(opened);
    t.0.expect_window(&[], Instant::now() + Duration::from_secs(3));
    let out = t.open("late", "width=400 height=300 path=/tmp/a.png");
    assert!(!out.contains("opacity=0"), "{out}");
}

#[test]
fn slow_windows_say_what_they_are_for() {
    let mut t = Test::new();
    let opens = |token: &str, more: &str| format!(".opens manager token={token} {more}");
    let late = |t: &mut Test| {
        t.0.expect_window(&[], Instant::now() + Duration::from_secs(60))
    };
    let props = "width=400 height=364 x=300 y=200";
    t.send(&opens("a1", "client=app from=\"10 20 64 64\""));
    t.send(&opens("b2", "from=\"900 20 64 64\""));
    late(&mut t);
    // Another window of the same app, and one with a token that nobody knows
    for other in ["", "token=c3"] {
        let out = t.open("other", &format!("{props} {other}"));
        assert!(!out.contains("opacity=0"), "{out}");
        t.send("-app-window app:other");
    }
    has(
        &t.open("a", &format!("{props} token=a1")),
        "translate-x=-458.0",
    );
    has(
        &t.open("b", &format!("{props} token=b2")),
        "translate-x=432",
    );
    t.later(60);
    // It only counts once.
    let out = t.open("again", &format!("{props} token=a1"));
    assert!(!out.contains("opacity=0"), "{out}");
    assert!(t.0.opened.is_empty());
}

#[test]
fn a_window_that_was_guessed_leaves_the_token() {
    let mut t = Test::new();
    let props = "width=400 height=364 x=300 y=200";
    t.send(".opens manager token=a1 client=app from=\"10 20 64 64\"");
    // It doesn't pass on the token, so it could be the one.
    has(&t.open("a", props), "opacity=0");
    t.later(60);
    let out = t.open("b", props);
    assert!(!out.contains("opacity=0"), "{out}");
    has(&t.open("c", &format!("{props} token=a1")), "opacity=0");
    // Two files, which are in two windows
    t.send(".opens manager token=b2 paths=\"/a\n/b\" from=\"10 20 64 64\"");
    for name in ["d", "e"] {
        let out = t.open(name, &format!("{props} token=b2"));
        has(&out, "opacity=0");
    }
    t.later(60);
    let out = t.open("f", &format!("{props} token=b2"));
    assert!(!out.contains("opacity=0"), "{out}");
}

#[test]
fn a_window_that_is_there_uses_the_token() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    let opens = ".opens manager token=a1 from=\"10 20 64 64\"";
    // Someone else who wants to be in front has to know it.
    t.send(opens);
    t.send(".activate app:a token=c3 needs-token");
    assert!(t.window("b").active);
    t.send(".activate app:a token=a1 needs-token");
    assert!(t.window("a").active && t.0.opened.is_empty());
    // The oldest are forgotten.
    t.send(opens);
    for i in 0..64 {
        t.send(&opens.replace("a1", &format!("n{i}")));
    }
    assert!(t.0.opened.len() == 64 && !t.0.knows_token("a1") && t.0.knows_token("n0"));
}

#[test]
fn windows_come_out_of_tabs() {
    let mut t = Test::new();
    t.send(".opens manager client=app from=\"10 20 320 240\"");
    // It doesn't matter which file is in it.
    let out = t.open("a", "width=400 height=364 x=300 y=200 path=/tmp/a.png");
    has(&out, "opacity=0");
    has(&t.later(60), "scale=1.0000 opacity=1");
    // Not for others
    t.send(".opens manager client=other from=\"10 20 320 240\"");
    let out = t.open("b", "width=400 height=300");
    assert!(!out.contains("opacity=0"), "{out}");
}

#[test]
fn windows_go_back_to_where_they_are_from() {
    let mut t = Test::new();
    let props = "width=400 height=364 x=300 y=200";
    let out = t.open("a", &format!("{props} from=\"10 20 64 64\""));
    has(&out, "scale=0.1600 opacity=0");
    has(&out, "exit=\"translate-x-[-458.0]");
    // The icon was scrolled away.
    let out = t.open("a", &format!("{props} from=\"\""));
    has(
        &out,
        "exit=\"translate-x-[0.0] translate-y-[0.0] scale-x-[0.9500]",
    );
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
    // What was shown goes away, also if the window hasn't moved at all.
    t.open("b", "width=400 height=300 x=300 y=30");
    t.send(".move app:b seat=c:s");
    has(
        &t.pointer("pointermove", "app_-b-root", 500, 40),
        "+view snap-picker",
    );
    let out = t.pointer("pointerup", "app_-b-root", 500, 40);
    has(&out, "-view snap-picker");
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
    t.send("+key-bindings settings:keys style=mac");
    assert_eq!(press(&mut t, "ArrowLeft", "ArrowLeft"), "left");
    assert_eq!(press(&mut t, "ArrowUp", "ArrowUp"), "top-left");
    assert_eq!(press(&mut t, "ArrowRight", "ArrowRight"), "top-right");
    assert_eq!(press(&mut t, "ArrowDown", "ArrowDown"), "right");
    assert_eq!(press(&mut t, "g", "KeyG"), "right-third");
    assert_eq!(press(&mut t, "Enter", "Enter"), "maximized");
    assert_eq!(press(&mut t, "ArrowDown", "ArrowDown"), "floating");
    // Without a Command key, these are for menus of apps, such as Ctrl+Alt+F for full screen.
    t.send("+key-bindings settings:keys style=pc");
    assert_eq!(press(&mut t, "f", "KeyF"), "floating");
    t.send("!keydown 0 app_-a-root key=f code=KeyF mod-meta mod-alt seat=c:s");
    assert_eq!(t.window("a").mode.name(), "center-third");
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
    // What is behind them gets out of focus from nothing on.
    has(&out, "backdrop-blur=0.00");
    assert!(!out.contains("-label content"));
    let (a, b) = (t.window("a").shift, t.window("b").shift);
    assert!(a.scale < 0.8 && a.scale == b.scale);
    has(&t.later(100), "~backdrop-blur ~background-color");
    has(&t.later(400), "+view app_-a-label");
    // What is in the windows doesn't get anything.
    has(
        &t.pointer("pointerdown", "app_-a-root", 200, 300),
        "handled=true",
    );
    let out = t.pointer("pointerup", "app_-a-root", 200, 300);
    has(&out, "app:a seat=c:s");
    has(&out, "-view overview-front");
    has(&out, "backdrop-blur=0.00");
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
    t.send(".fullscreen app:a");
    t.open("a", "width=1000 height=800 decorations=overlay");
    let down = |t: &mut Test| t.pointer("pointerdown", "app_-a-handle", 500, 790);
    has(&down(&mut t), ".capture app_-a-handle");
    // All windows are shown bit by bit, as far as the finger goes.
    let out = t.pointer("pointermove", "app_-a-handle", 500, 630);
    has(&out, "backdrop-blur=7.00");
    has(&out, "opacity=0.500");
    let halfway = t.window("a").shift;
    assert!(halfway.is_direct && halfway.scale < 1.0);
    assert!(!t.0.is_overview_open());
    let out = t.pointer("pointerup", "app_-a-handle", 500, 630);
    has(&out, ".focus overview seat=c:s");
    has(&out, "~backdrop-blur");
    assert!(t.0.is_overview_open() && t.window("a").shift.scale < halfway.scale);
    t.send("!keydown 0 w:overview key=Escape seat=c:s");
    t.later(1000);

    // The finger goes back, and so does everything else.
    down(&mut t);
    t.pointer("pointermove", "app_-a-handle", 500, 630);
    t.pointer("pointermove", "app_-a-handle", 500, 795);
    has(
        &t.pointer("pointerup", "app_-a-handle", 500, 795),
        "backdrop-blur=0.00",
    );
    assert!(t.0.overview.is_none() && !t.window("a").minimized);
    assert_eq!(t.window("a").shift.scale, 1.0);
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
    // It slides out of that and back, and only gets narrower for that if it is wider than its window.
    has(&out, "+view app_-b-wrap ");
    has(&out, "emerge-flat=true");
    has(
        &t.open("wide", "width=800 height=200 parent=a sheet"),
        "emerge-flat=false",
    );
    t.send("-app-window app:wide");
    has(&out, "enter=emerge-0 exit=emerge-0");
    assert!(!out.contains("app_-b-bar") && !out.contains("app_-b-close"));
    has(&out, "app_-b-content");
    // It moves with its window, whichever of them is dragged.
    t.pointer("pointerdown", "app_-a-bar", 150, 110);
    t.pointer("pointermove", "app_-a-root", 150, 110);
    let out = t.pointer("pointermove", "app_-a-root", 160, 130);
    has(&out, "@view app_-b-wrap ");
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
fn windows_with_sheets_can_be_moved() {
    let mut t = Test::new();
    let overlay = "width=600 height=400 x=100 y=100 decorations=overlay bar-height=44";
    t.open("a", overlay);
    t.open("b", "width=300 height=200 parent=a sheet modal");
    assert_eq!(t.at("b"), (250.0, 144.0));
    let press = |t: &mut Test, y: i32| {
        t.send(&format!(
            "!pointerdown 0 app_-a-root button=0 seat=c:s target=app:x client-x=150 client-y={y}"
        ))
    };
    // What is in it waits, but not the window itself.
    let out = press(&mut t, 200);
    has(&out, "handled=true");
    assert!(!out.contains(".capture"), "{out}");
    let out = press(&mut t, 120);
    has(&out, "handled=true");
    // It may be meant for a button there, so it doesn't move right away.
    t.pointer("pointermove", "app_-a-root", 151, 120);
    assert_eq!(t.at("a"), (100.0, 100.0));
    has(
        &t.pointer("pointermove", "app_-a-root", 160, 130),
        ".capture app_-a-root",
    );
    assert_eq!((t.at("a"), t.at("b")), ((110.0, 110.0), (260.0, 154.0)));
    t.pointer("pointerup", "app_-a-root", 160, 130);
    // The sheet stays in the middle while someone drags an edge.
    t.pointer("pointerdown", "app_-a-right", 710, 200);
    t.pointer("pointermove", "app_-a-root", 710, 200);
    let out = t.pointer("pointermove", "app_-a-root", 750, 200);
    has(&out, "width=640 height=400");
    t.open("a", &overlay.replace("600", "640"));
    assert_eq!(t.at("b"), (280.0, 154.0));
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
    let out = press(&mut t, "bar");
    has(&out, "window-menu-close");
    has(&out, "window-menu-maximize");
    // What the buttons do isn't in their menu, but the full screen is.
    let out = press(&mut t, "maximize");
    has(&out, "+popup window-menu at=app_-a-maximize");
    has(&out, "window-menu-fullscreen");
    has(&out, "window-menu-maximize");
    for name in ["close", "minimize"] {
        assert!(!out.contains(&format!("window-menu-{name}")), "{out}");
    }
    // They stay open below it, although the pointer isn't at them any more.
    t.pointer("pointerleave", "app_-a-buttons", 0, 0);
    assert!(t.window("a").usage.is_open);
    let out = t.send("!activate 0 windows:window-menu-fullscreen seat=c:s");
    has(&out, "mode=fullscreen");
    has(
        &t.send("!close 0 windows:window-menu"),
        "-popup window-menu",
    );
    t.later(1000);
    assert!(!t.window("a").usage.is_open);
    // Only pointing at the button is enough, if one waits.
    t.pointer("pointerenter", "app_-a-maximize", 0, 0);
    has(&t.later(1100), "+popup window-menu ");
    t.pointer("pointerleave", "app_-a-maximize", 0, 0);
    assert!(!t.later(2500).contains("+popup"));
}

#[test]
fn a_press_on_the_button_counts_although_its_menu_is_open() {
    let mut t = Test::new();
    t.send("+appearance settings:look window-zoom=fit");
    t.open("a", "width=400 height=300 x=100 y=200");
    t.pointer("pointerenter", "app_-a-maximize", 300, 170);
    has(&t.later(1100), "+popup window-menu ");
    // The menu is above everything.
    t.send("!close 0 windows:window-menu reason=dismissed x=300 y=170");
    let out = t.pointer("pointerenter", "app_-a-maximize", 300, 170);
    has(&out, "?measure");

    // Pressed somewhere else, it only closes.
    t.pointer("pointerenter", "app_-a-maximize", 300, 170);
    has(&t.later(1100), "+popup window-menu ");
    t.send("!close 1 windows:window-menu reason=dismissed x=700 y=500");
    let out = t.pointer("pointerenter", "app_-a-maximize", 300, 170);
    assert!(!out.contains("?measure"), "{out}");
}

#[test]
fn the_desktop_is_in_front() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    let out = t.send(".deactivate windows:manager seat=c:s");
    has(&out, "desktop-used");
    assert!(!t.window("a").active, "{out}");
    t.send("!pointerdown 0 app_-a-root button=0 client-x=5 client-y=6 seat=c:s");
    assert!(t.window("a").active);
    // It is again, too, once all of them are back.
    t.send(".show-desktop windows:manager seat=c:s");
    t.send(".deactivate windows:manager seat=c:s");
    t.send(".show-desktop windows:manager seat=c:s");
    assert!(t.window("a").active);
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
fn windows_get_another_size_step_by_step() {
    let mut t = Test::new();
    t.open("a", "width=400 height=364 x=100 y=136");
    // The app hasn't drawn anything yet, so the frame stays where it is.
    has(&t.send(".maximize app:a"), "left=100 top=100 ");
    let out = t.open("a", "width=1000 height=764 x=100 y=136");
    has(&out, "left=0 top=0 width=1000 height=800");
    has(&out, "width physics-spring(500,44)");
    has(&out, "left physics-spring(500,44)");
    // Nothing is stretched.
    let shift = t.window("a").shift;
    assert!(shift.scale == 1.0 && shift.stretch == (1.0, 1.0));

    // It goes back before it is there. An app that is slow doesn't hold it up forever.
    has(&t.send(".unmaximize app:a"), "left=0 top=0 ");
    has(&t.later(300), "left=100 top=100 ");
    t.later(1000);
    let out = t.later(1600);
    assert!(t.window("a").morph.is_none());
    has(&out, "app_-a-root");
    assert!(!out.contains("width physics-spring"), "{out}");
}

/// Those are pictures that other programs draw.
#[test]
fn pictures_grow_from_where_they_were() {
    let mut t = Test::new();
    t.open("a", "width=400 height=364 x=100 y=136 picture");
    let before = t.window("a").frame();
    let seen = |t: &Test| {
        let window = t.window("a");
        window.shift.of(window.frame())
    };
    t.send(".maximize app:a");
    // The app hasn't drawn anything yet, so it looks like before.
    let shift = t.window("a").shift;
    assert!(shift.is_direct && shift.stretch == (1.0, 1.0));
    t.open("a", "width=1000 height=764 x=100 y=136 picture");
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    let from = seen(&t);
    assert!(near(from.at.x, before.at.x) && near(from.at.y, before.at.y));
    assert!(near(from.size.w, before.size.w) && near(from.size.h, before.size.h));
    has(&t.later(100), "scale-x=1.0000 scale-y=1.0000");
    t.later(1000);
    assert!(t.window("a").morph.is_none());
}

#[test]
fn windows_want_attention_until_someone_looks() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    let wants = "width=400 height=300 attention";
    let out = t.open("a", wants);
    has(&out, "view=app_-a-root attention");
    let out = t.send(".activate app:a");
    has(&out, "+window-info app_-a-info");
    assert!(!out.contains("attention"));
    // It doesn't again before the app says so again.
    assert!(!t.send(".activate app:b").contains("attention"));
    t.open("a", "width=400 height=300");
    has(&t.open("a", wants), "attention");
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
    // Nobody sees it there, until someone shows what it looks like.
    t.send("@dock-place launcher:place-1 ~shows");
    t.later(500);
    assert!(t.window("a").is_gone);
    t.send("@dock-place launcher:place-1 draws");
    t.later(500);
    let window = t.window("a");
    assert!(!window.is_gone && window.shift.opacity == 0.0);
    t.send("@dock-place launcher:place-1 ~draws shows");
    // All windows are also those that are minimized.
    t.send(".show-windows windows:manager seat=c:s");
    assert!(t.0.is_picked_from("app:a") && t.window("a").minimized);
    t.send("!keydown 0 w:overview key=Enter seat=c:s");
    assert!(!t.window("a").minimized);
    assert_eq!(t.window("a").shift, Default::default());
}

#[test]
fn swiping_between_spaces() {
    let mut t = Test::new();
    t.0.set("handle", "always").unwrap();
    t.open("a", "width=400 height=300 decorations=overlay");
    t.send(".fullscreen app:a");
    t.open("a", "width=1000 height=800 decorations=overlay");
    let (desktop, its) = (t.0.space_beside(-1), t.0.spaces.current);
    assert!(desktop.is_some());
    let swipe = |t: &mut Test, x: i32| {
        t.pointer("pointerdown", "app_-a-handle", 500, 790);
        t.pointer("pointermove", "app_-a-handle", x, 780);
    };
    swipe(&mut t, 600);
    let shift = t.window("a").shift;
    assert!(shift.is_direct && shift.x == 100.0);
    // The finger goes back.
    t.pointer("pointermove", "app_-a-handle", 495, 780);
    t.pointer("pointerup", "app_-a-handle", 495, 780);
    assert_eq!((t.0.spaces.current, t.window("a").shift.x), (its, 0.0));
    // Nothing is there, so it only gives way a bit.
    swipe(&mut t, 100);
    assert!((-120.0..0.0).contains(&t.window("a").shift.x));
    t.pointer("pointerup", "app_-a-handle", 100, 780);
    assert_eq!(t.0.spaces.current, its);
    swipe(&mut t, 800);
    t.pointer("pointerup", "app_-a-handle", 800, 780);
    assert_eq!(Some(t.0.spaces.current), desktop);
    assert_eq!(t.window("a").shift.x, 1040.0);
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
    let out = t.send("+appearance settings:look color-scheme=light window-animation=none");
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
    // The title bar moves it now, and not its toolbar.
    let out = t.pointer("pointerdown", "app_-a-content", 300, 230);
    has(&out, "handled=false");
    assert!(t.0.drags.is_empty());
    t.pointer("click", "app_-a-content", 300, 230);
    t.pointer("dblclick", "app_-a-content", 300, 230);
    assert_eq!(t.window("a").mode, Mode::Floating);
    t.pointer("pointerdown", "app_-a-bar", 300, 170);
    assert!(!t.0.drags.is_empty());
    t.pointer("pointerup", "app_-a-root", 300, 170);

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

    // One at the top can't go further up, so its content goes down, once, by the frame and the title bar.
    let mut t = Test::new();
    t.open("b", "width=400 height=300 x=100 y=0 decorations=overlay");
    for y in [30.0, 30.0] {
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
    has(&out, "top=0 end=0 width=70 height=26");
    has(&out, "start-[4px] top-[4px] w-[20px] h-[18px]");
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
fn flat_buttons_need_no_frame() {
    let mut t = Test::new();
    let theme = "titlebars=always window-title=left window-signs=flat";
    t.send(&format!("+appearance settings:look {theme}"));
    let out = t.open("a", "width=400 height=300 icon=\"$img(1)\"");
    has(&out, "height=40");
    // Three of 32 pixels, 4 between them, and as much around as above them
    has(&out, "top=0 end=0 width=112 height=40");
    has(&out, "start-[4px] top-[4px] w-[32px] h-[32px]");
    has(&out, "rounded-t-window");
    assert!(!out.contains("skin-window-frame"), "{out}");
    has(&out, "+view app_-a-closesign1 ");
    // The sign after the title opens the menu of the window, and never closes that.
    has(&out, "+view app_-a-menusign ");
    for _ in 0..2 {
        let out = t.pointer("pointerdown", "app_-a-menu", 105, 190);
        has(&out, "+popup window-menu at=app_-a-menu seat=c:s");
        let out = t.send("!close 0 windows:window-menu reason=dismissed x=105 y=190");
        assert!(!out.contains("!close 0 app:a"), "{out}");
    }
    // What is pressed stays where it is.
    let out = t.pointer("pointerenter", "app_-a-close", 0, 0);
    has(&out, "left=10 top=18 width=16 height=4");
    let out = t.pointer("pointerdown", "app_-a-close", 0, 0);
    has(&out, "skin-window-button-close-pressed");
    has(&out, "left=10 top=18 width=16 height=4");
    let out = t.open("s", "width=200 height=100 parent=a sheet");
    assert!(!out.contains("app_-s-menusign"), "{out}");
}

#[test]
fn toolbars_as_high_as_the_theme_says() {
    let mut t = Test::new();
    let look = "width=400 height=300 decorations=overlay bar-height=toolbar-sm";
    has(&t.open("a", look), "safe-area=\"44 0 0 0\"");
    let out = t.send("+appearance settings:look toolbar-size=36 toolbar-sm-size=32");
    has(&out, "safe-area=\"32 0 0 0\"");
    assert_eq!(t.window("a").toolbar(), 32.0);
    let out = t.send("-appearance settings:look");
    has(&out, "safe-area=\"44 0 0 0\"");
}

#[test]
fn buttons_with_signs_at_any_side() {
    let mut t = Test::new();
    let look = |t: &mut Test, theme: &str, side: &str| {
        let theme = theme.replace(" window-buttons=right", "");
        t.send(&format!(
            "+appearance settings:look {theme} window-buttons={side}"
        ))
    };
    look(&mut t, SQUARES, "right");
    t.open("a", "width=400 height=300 icon=\"$img(1)\"");
    let names = |t: &Test| -> Vec<Vec<&'static str>> {
        let groups = t.window("a").groups();
        groups.into_iter().map(|g| g.buttons).collect()
    };
    assert_eq!(names(&t), [["minimize", "maximize", "close"]]);
    // The icon and the title come after them.
    let out = look(&mut t, SQUARES, "left");
    has(&out, "top=0 start=0 width=70 height=26");
    has(&out, "ps-[74px] pe-[8px]");
    assert_eq!(names(&t), [["close", "minimize", "maximize"]]);
    look(&mut t, SQUARES, "split");
    assert_eq!(names(&t), [vec!["close"], vec!["minimize", "maximize"]]);
    look(&mut t, BOXES, "split");
    assert_eq!(names(&t), [vec!["close"], vec!["maximize", "minimize"]]);
    for side in ["left", "right"] {
        let out = look(&mut t, BOXES, side);
        assert_eq!(names(&t).len(), 1);
        has(&out, "app_-a-lineleft ");
        has(&out, "app_-a-lineright ");
    }
}

const ARROWS: &str = "titlebars=always window-buttons=menu window-signs=arrows titlebar-height=19 \
                      window-button-width=19 window-button-height=18";

#[test]
fn a_button_with_the_menu_of_the_window() {
    let mut t = Test::new();
    let out = t.send(&format!("+appearance settings:look {ARROWS}"));
    assert_eq!(out.matches("+view").count(), 0, "{out}");
    let out = t.open("a", "width=400 height=300 x=100 y=200");
    has(&out, "skin-window-button-menu");
    has(&out, "skin-window-menu-sign");
    // They are as high as the title bar without the line below it.
    has(&out, "top=0 start=0 width=19 height=18");
    has(&out, "top=0 end=0 width=38 height=18");
    assert!(!out.contains("app_-a-close"), "{out}");
    let press = |t: &mut Test, x: i32| t.pointer("pointerdown", "app_-a-menu", x, 190);
    let away = |t: &mut Test, x: i32| {
        t.send(&format!(
            "!close 0 windows:window-menu reason=dismissed x={x} y=191"
        ))
    };
    let out = press(&mut t, 105);
    has(&out, "+popup window-menu at=app_-a-menu seat=c:s");
    has(&out, "window-menu-close");
    // Twice at the same place closes the window, and elsewhere only the menu.
    assert!(!away(&mut t, 300).contains("!close"));
    press(&mut t, 105);
    has(&away(&mut t, 106), "!close 0 app:a");
    assert!(!away(&mut t, 106).contains("!close"));
    // The second button only opens it.
    t.send("!pointerdown 0 app_-a-menu button=2 client-x=105 client-y=190 seat=c:s");
    assert!(!away(&mut t, 105).contains("!close"));

    // Dialogs have a cross at that place.
    t.send(&format!(
        "+appearance settings:look {ARROWS} sheet-look=window"
    ));
    let out = t.open("s", "width=200 height=100 parent=a sheet");
    has(&out, "+view app_-s-closesign1 ");
    has(&out, "skin-window-button-menu");
    assert!(!out.contains("app_-s-menu"), "{out}");

    let only = ARROWS.replace("=menu", "=menu-only");
    t.send(&format!("+appearance settings:look {only}"));
    let groups = t.window("a").groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].buttons, ["menu"]);
}

#[test]
fn marks_at_the_corners_of_frames() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=200");
    let out = t.send(&format!(
        "+appearance settings:look {ARROWS} window-frame-corners=notches"
    ));
    has(&out, "+view app_-a-marktopleft ");
    has(&out, "left-[18px] top-[-4px] w-[2px] h-[4px]");
    has(&out, "right-[17px] top-[-4px]");
    has(&out, "left-[-4px] top-[18px] w-[4px] h-[2px]");
    let mut out = t.send(".maximize app:a");
    out += &t.open("a", "width=1000 height=781");
    has(&out, "app_-a-marktopleft class=hidden");
    t.send(".unmaximize app:a");
    t.open("a", "width=400 height=300");
    let out = t.send(&format!(
        "+appearance settings:look {ARROWS} window-frame-corners=arms"
    ));
    has(&out, "-view app_-a-marktopleft");
    has(&out, "w-[12px] h-[4px]");
    let out = t.send("-appearance settings:look");
    has(&out, "-view app_-a-markrightbottom");
    assert!(!out.contains("skin-window-frame-mark"), "{out}");
}

#[test]
fn words_on_buttons_and_labels_on_the_frame() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=200");
    let look = "titlebars=always window-signs=squares window-frame-width=8 window-frame-bottom=24";
    let out = t.send(&format!(
        "+appearance settings:look {look} window-words=stern window-labels=frame"
    ));
    has(&out, "content=Terminate");
    has(&out, "content=Maximize");
    has(&out, "skin-window-label-active");
    has(&out, "400 × 3");
    let out = t.send(&format!(
        "+appearance settings:look {look} window-words=usual"
    ));
    has(&out, "content=Close");
    assert!(!out.contains("skin-window-label"), "{out}");
}

#[test]
fn frames_that_move_windows() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=200");
    let out = t.send(&format!("+appearance settings:look {BOXES}"));
    has(&out, "cursor=default events=pointerdown order=-1");
    has(&out, "cursor=nwse-resize events=pointerdown order=-1");
    t.pointer("pointerdown", "app_-a-left", 96, 300);
    assert!(t.window("a").is_grabbed && !t.window("a").resizing);
    t.pointer("pointerup", "app_-a-root", 96, 300);
    t.pointer("pointerdown", "app_-a-topleft", 96, 170);
    assert!(t.window("a").resizing);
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
    has(&out, "top=0 end=0 width=54 height=18");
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
        ("0", 16.0, (11.0, 11.0), 1.0),
        ("-5", 16.0, (11.0, 11.0), 1.0),
        ("1000000", 48.0, (48.0, 32.0), 40.0),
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
fn a_wide_button_to_close() {
    let mut t = Test::new();
    let wide = "window-button-width=26 window-close-width=46 window-button-height=18";
    t.send(&format!("+appearance settings:look {SQUARES} {wide}"));
    let out = t.open("a", "width=400 height=300");
    // Three of them, and a bit of space before the last one
    has(&out, "top=0 end=0 width=108 height=26");
    has(&out, "w-[46px] h-[18px]");
    has(&out, "skin-window-button-close");
    has(&out, "skin-titlebar-title-active");
    let out = t.pointer("pointerenter", "app_-a-close", 0, 0);
    has(&out, "skin-window-button-close-hover");
}

#[test]
fn buttons_in_one_strip() {
    let mut t = Test::new();
    t.send(
        "+appearance settings:look window-signs=strip window-frame-width=8 window-frame-top=8 \
         window-button-width=28 window-close-width=48 window-button-height=18",
    );
    let out = t.open("a", "width=400 height=300");
    // Right below the line around the window, and close to its corner. No button is next to a gap.
    has(&out, "top=-7 end=-1 width=104 height=18");
    has(&out, "start=28 top=0 width=1 height=17");
    has(&out, "start=56 top=0 width=1 height=17");
    has(&out, "skin-window-strip");
    has(&out, "skin-window-sign-line");
    // The last one ends before the line at the side, and is round there.
    has(
        &out,
        "w-[46px] h-[17px] pointer-events-none rounded-ee-[3px]",
    );
}

#[test]
fn space_between_buttons() {
    let mut t = Test::new();
    let wedges = "window-signs=wedges window-button-width=15 window-button-height=15";
    t.send(&format!(
        "+appearance settings:look {wedges} window-button-gap=6"
    ));
    let out = t.open("a", "width=400 height=300");
    // Three of them, and what one can hit around them
    has(&out, "width=67 height=25");
}

#[test]
fn frames_of_windows_that_fill_something() {
    let mut t = Test::new();
    t.send(&format!("+appearance settings:look {SQUARES}"));
    let out = t.open("a", "width=400 height=300 decorations=overlay");
    assert!(!out.contains("skin-window-frame-filled"), "{out}");
    let mut out = t.send(".maximize app:a");
    out += &t.open("a", "width=1000 height=800 decorations=overlay");
    has(&out, "skin-window-frame-filled border-0");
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

const DIALOGS: &str =
    "titlebars=always window-buttons=right window-signs=squares sheet-look=window";
const DIALOG_BOXES: &str =
    "titlebars=always window-signs=boxes window-frame-width=6 sheet-look=box";

#[test]
fn sheets_that_are_windows() {
    let mut t = Test::new();
    t.send(&format!("+appearance s:look {DIALOGS}"));
    t.send("+application apps:notes name=Notes app-id=org.notes");
    t.open("a", "width=600 height=400 x=100 y=136");
    let out = t.open(
        "b",
        "width=300 height=200 parent=a sheet modal title=Ask app-id=org.notes",
    );
    // In the middle of its parent, with a title bar of 26 pixels
    assert_eq!(t.at("b"), (250.0, 223.0));
    has(&out, "+view app_-b-bar ");
    has(&out, "content=Ask");
    has(&out, "+view app_-b-close ");
    for other in ["app_-b-minimize", "app_-b-bottomright", "emerge-0"] {
        assert!(!out.contains(other), "{out}");
    }
    has(&t.pointer("click", "app_-b-close", 0, 0), "!close 0 app:b");
    // It moves alone, and doesn't fill anything.
    t.pointer("pointerdown", "app_-b-bar", 300, 230);
    t.pointer("pointermove", "app_-b-root", 300, 230);
    t.pointer("pointermove", "app_-b-root", 340, 270);
    t.pointer("pointerup", "app_-b-root", 340, 270);
    assert_eq!((t.at("a"), t.at("b")), ((100.0, 110.0), (290.0, 263.0)));
    t.send(".maximize app:b");
    assert_eq!(t.window("b").mode, Mode::Floating);
    // It says where it is if someone presses what waits for it.
    has(
        &t.pointer("pointerdown", "app_-a-root", 120, 300),
        "app:b seat=c:s",
    );
    assert!(t.window("b").active && !t.window("b").looks_active());
    t.later(100);
    assert!(t.window("b").looks_active());
    for ms in [200, 300, 400] {
        t.later(ms);
    }
    assert!(t.window("b").flashes.is_none());
    // Without a title, it has the name of the app. This one can be resized.
    let more = "min-width=200 min-height=100 app-id=org.notes";
    let out = t.open(
        "c",
        &format!("width=300 height=200 parent=b sheet modal {more}"),
    );
    has(&out, "content=Notes");
    has(&out, "+view app_-c-bottomright ");
    // So has one that says its title itself.
    let out = t.open(
        "d",
        "width=300 height=200 parent=c sheet title=Sure heading",
    );
    has(&out, "content=Notes");
    t.send("-app-window d");
    // A question that isn't about a window, too
    let out = t.open(
        "e",
        "width=300 height=200 title=Sure heading fixed app-id=org.notes",
    );
    has(&out, "content=Notes");
    t.send("-app-window e");
    // All of them are parts of the first one.
    t.send(".show-windows windows:manager seat=c:s");
    let shown = ["a", "b", "c"].map(|w| t.0.is_picked_from(&format!("app:{w}")));
    assert_eq!(shown, [true, false, false]);
    t.send(".show-windows windows:manager seat=c:s");
    t.send(".minimize app:c");
    assert!(["a", "b", "c"].iter().all(|w| t.window(w).minimized));
}

#[test]
fn sheets_that_are_boxes() {
    let mut t = Test::new();
    t.send(&format!("+appearance s:look {DIALOG_BOXES}"));
    t.open("a", "width=600 height=400 x=10 y=136");
    let out = t.open("b", "width=300 height=200 parent=a sheet modal");
    // In the middle of the screen, and a bit above that
    assert_eq!(t.at("b"), (350.0, 241.0));
    has(&out, "skin-window-frame-box");
    has(&out, "border-t-[6px]");
    assert!(!out.contains("app_-b-bar"), "{out}");
    let out = t.send(".move app:b seat=c:s");
    assert!(!out.contains(".capture"), "{out}");
    // One that is too large and can't be smaller
    let out = t.open("c", "width=300 height=2000 parent=b sheet modal fixed");
    assert_eq!(t.at("c"), (350.0, 6.0));
    has(&out, "width=300 height=788 ");
    has(&out, "overflow-y-scroll");
    t.send("!resize 0 screen width=800 height=600");
    assert_eq!(t.at("b"), (250.0, 161.0));
    // People need what is behind this one.
    let out = t.open("d", "width=300 height=200 parent=a sheet");
    has(&out, "+view app_-d-bar ");
}

#[test]
fn themes_change_dialogs_that_are_open() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    t.open("b", "width=300 height=200 parent=a sheet modal");
    let stays = |out: &str| {
        for part in ["root", "mask", "content", "wrap"] {
            let gone = format!("-view app_-b-{part}\n");
            assert!(!out.contains(&gone), "{out}");
        }
    };
    let out = t.send(&format!("+appearance s:look {DIALOGS}"));
    stays(&out);
    has(&out, "+view app_-b-bar ");
    has(&out, "+view app_-b-shade class=hidden");
    assert_eq!(t.at("b"), (250.0, 223.0));
    let out = t.send(&format!("+appearance s:look {DIALOG_BOXES}"));
    stays(&out);
    has(&out, "-view app_-b-bar\n");
    assert_eq!(t.at("b"), (350.0, 241.0));
    let out = t.send("-appearance s:look");
    stays(&out);
    has(&out, "emerge-flat=true");
    assert!(t.window("b").is_sheet());
    assert_eq!(t.at("b"), (250.0, 136.0));
}

const REMOTE: &str = "app-remote_office_notes";

fn remote_window(t: &mut Test, props: &str) -> String {
    t.send(&format!(
        "?expand 900 {REMOTE}:w kind=app-window width=400 height=300 {props}"
    ))
}

#[test]
fn windows_of_other_computers_say_so() {
    let mut t = Test::new();
    // An app can't get rid of it, also if nobody has said yet where it is from.
    let out = remote_window(&mut t, "title=Notes");
    has(&out, "-badge class=\"absolute");
    has(&out, "content=Remote ");
    let object = format!("remote:s1 process={REMOTE} computer=office name=Office can-wait");
    let out = t.send(&format!("+remote-app {object} state=on"));
    has(&out, "content=Office ");
    assert!(!out.contains("-lost"), "{out}");
    // It is still there while `byo-remote` starts again.
    let out = t.send("-remote-app remote:s1");
    assert!(!out.contains("content=Remote"), "{out}");
    // Others don't have one.
    let out = t.open("a", "width=400 height=300 title=Office");
    assert!(!out.contains("app_-a-badge"), "{out}");
}

#[test]
fn the_badge_is_next_to_a_toolbar() {
    let mut t = Test::new();
    remote_window(&mut t, "decorations=overlay bar-height=toolbar");
    let id = format!("{REMOTE}:w");
    let alone = t.0.windows[&id].covered().right;
    t.send(&format!(
        "+remote-app remote:s1 process={REMOTE} name=\"Computer in the attic\" state=on"
    ));
    let window = &t.0.windows[&id];
    assert!(window.covered().right > alone && alone > 0.0);
    let out = remote_window(&mut t, "decorations=none");
    has(&out, "-badge class=\"absolute");
}

#[test]
fn a_lost_connection() {
    let mut t = Test::new();
    remote_window(&mut t, "");
    let prefix = t.0.windows[&format!("{REMOTE}:w")].prefix.clone();
    let object = format!("+remote-app remote:s1 process={REMOTE} name=Office");
    t.send(&format!("{object} state=on"));
    let out = t.send(&format!("{object} state=lost can-wait trying"));
    has(&out, "Connection to “Office” lost");
    has(&out, "Reconnecting…");
    has(&out, &format!("+button {prefix}-reconnect label=Reconnect"));
    has(
        &t.send(&format!("!press 0 {prefix}-reconnect")),
        ".reconnect remote:s1",
    );
    let out = t.send(&format!("{object} state=gone"));
    has(&out, &format!("-view {prefix}-lost"));
    has(&out, "The app is no longer running on “Office”");
    has(
        &t.send(&format!("!press 1 {prefix}-reopen")),
        ".reopen remote:s1",
    );
    has(
        &t.send(&format!("!press 2 {prefix}-endremote")),
        ".end remote:s1",
    );
    let out = t.send(&format!("{object} state=on"));
    has(&out, &format!("-view {prefix}-lost"));
    assert!(!out.contains("no longer"), "{out}");
}

/// Two screens next to each other. The second one has no panel.
fn two_screens() -> Test {
    let mut t = Test::new();
    let out = t.send(TWO);
    has(&out, "#tap view!pointerdown");
    t.send("+reserve panel:space top=30");
    t
}

const TWO: &str = "+screen c:dp-1 name=Left x=0 y=0 width=1000 height=800 scale=1 main \
                   +screen c:dp-2 name=Right x=1000 y=0 width=600 height=500 scale=1";

#[test]
fn windows_open_on_the_screen_that_someone_uses() {
    let mut t = two_screens();
    t.open("a", "width=400 height=300");
    assert!(t.at("a").0 < 1000.0 && t.at("a").1 >= 30.0);
    // Someone presses something of another program there.
    t.send("!pointerdown 5 panel:bar tap client-x=1200 client-y=10 seat=c:s");
    let out = t.open("b", "width=400 height=300");
    has(&out, "max-width=600 max-height=464 ");
    has(&out, "c:dp-2");
    assert!(t.at("b").0 >= 1000.0, "{:?}", t.at("b"));
    // Or the app says where.
    t.open("c", "width=200 height=100 x=20 y=200");
    assert_eq!(t.0.display(t.window("c").space).key, "dp-1");
    // Each screen shows its own desktop.
    assert_eq!(t.window("a").shift.opacity, 1.0);
    assert_eq!(t.window("b").shift.opacity, 1.0);
    t.open("d", "width=200 height=100 parent=b");
    assert_eq!(t.window("d").space, t.window("b").space);
}

#[test]
fn dragging_to_another_screen() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=500 y=236");
    t.pointer("pointerdown", "app_-a-bar", 550, 210);
    t.pointer("pointermove", "app_-a-root", 560, 210);
    t.pointer("pointermove", "app_-a-root", 1100, 210);
    assert_eq!(t.0.display(t.window("a").space).key, "dp-2");
    // At the right edge of that one
    t.pointer("pointermove", "app_-a-root", 1599, 250);
    let out = t.pointer("pointerup", "app_-a-root", 1599, 250);
    has(&out, "width=300 height=464 x=1300 y=36 radius=0 mode=right");
    // It is still there when it gets smaller.
    t.send(".unmaximize app:a");
    assert!(t.at("a").0 > 1000.0, "{:?}", t.at("a"));
}

#[test]
fn the_full_screen_is_only_one_of_them() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=100 y=136");
    t.open("b", "width=300 height=200 x=1100 y=136");
    let out = t.send(".fullscreen app:b");
    has(&out, "width=600 height=500 x=1000 y=0 ");
    t.later(1000);
    assert_eq!(t.window("a").shift.opacity, 1.0);
    // What is on another desktop isn't drawn on the screen next to it.
    t.send(".unfullscreen app:b");
    t.send(".activate app:a");
    t.send(".new-space c:manager");
    t.later(1000);
    assert!(t.window("a").is_gone);
    assert!(!t.window("b").is_gone);
}

#[test]
fn moving_to_another_screen() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=100 y=136");
    let menu = t.send("!pointerdown 0 app_-a-bar client-x=150 client-y=110 button=2 seat=c:s");
    has(
        &menu,
        "+menu-item window-menu-screen-dp-2 label=\"Move to Right\"",
    );
    t.send("!activate 0 window-menu-screen-dp-2 seat=c:s");
    assert_eq!(t.at("a"), (1100.0, 100.0));
    t.send(".maximize app:a");
    let out = t.send(".to-screen app:a to=next");
    has(&out, "width=1000 height=734 x=0 y=66 ");
    assert_eq!(t.window("a").mode, Mode::Maximized);
}

#[test]
fn a_screen_vanishes_and_comes_back() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=1100 y=136");
    t.open("b", "width=300 height=200 x=1200 y=236");
    let out = t.send("-screen c:dp-2");
    has(&out, "#untap view!pointerdown");
    assert_eq!(t.at("a"), (100.0, 100.0));
    assert_eq!(t.window("a").space, t.0.spaces.current);
    assert_eq!(t.0.spaces.list.len(), 1);
    // Whoever moves one of them wants it to stay.
    t.pointer("pointerdown", "app_-b-bar", 250, 210);
    t.pointer("pointermove", "app_-b-root", 300, 250);
    t.pointer("pointermove", "app_-b-root", 350, 250);
    t.pointer("pointerup", "app_-b-root", 350, 250);
    let b = t.at("b");
    t.send("+screen c:dp-2 name=Right x=1000 y=100 width=600 height=500 scale=1");
    assert_eq!(t.at("a"), (1100.0, 200.0));
    assert_eq!(t.0.display(t.window("a").space).key, "dp-2");
    assert_eq!(t.at("b"), b);
    // All that is on a screen moves with it.
    t.send("+screen c:dp-2 name=Right x=-600 y=0 width=600 height=500 scale=1");
    assert_eq!(t.at("a"), (-500.0, 100.0));
}

#[test]
fn zoom_fits_a_window_to_its_content() {
    let mut t = Test::new();
    t.send("+appearance settings:look color-scheme=light");
    t.open("a", "width=400 height=300 x=100 y=136 title=A");
    let content = format!("{}-content", t.window("a").prefix);
    let out = t.send(".zoom app:a");
    has(&out, &format!("?measure 1 {content} fit"));
    // It has more than there is space for, so it goes up.
    let out = t.send(".measure 1 width=460 height=700.4");
    has(&out, "width=460 height=700 ");
    assert!(t.window("a").at.y < 136.0 && t.window("a").at.x == 100.0);
    t.open("a", "width=460 height=700 title=A");
    // The next time, it is as before.
    let out = t.send(".zoom app:a");
    has(&out, "width=400 height=300 ");
    assert_eq!(t.window("a").at.x, 100.0);
    t.open("a", "width=400 height=300 title=A");

    // All of it can be seen already.
    t.send(".zoom app:a");
    assert!(
        !t.send(".measure 2 width=400 height=300")
            .contains("!configure")
    );
    // What doesn't scroll fills the screen.
    t.send(".zoom app:a");
    t.send(".measure 3 error=unknown");
    assert_eq!(t.window("a").mode, Mode::Maximized);
    t.send(".zoom app:a");
    assert_eq!(t.window("a").mode, Mode::Floating);
    // Also a map, and in some themes, all windows.
    t.open("b", "width=400 height=300 zoom=fill");
    t.send(".zoom app:b");
    assert_eq!(t.window("b").mode, Mode::Maximized);
    t.send("+appearance settings:look color-scheme=light window-zoom=fill .zoom app:a");
    assert_eq!(t.window("a").mode, Mode::Maximized);
}

impl Test {
    /// Presses the button for the size of a window, or with Alt.
    fn press_size(&mut self, name: &str, more: &str) -> (String, Mode) {
        let out = self.send(&format!(
            "!click 0 app_-{name}-maximize client-x=0 client-y=0 button=0 {more} seat=c:s"
        ));
        (out, self.window(name).mode)
    }
}

#[test]
fn what_the_button_for_the_size_does() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 title=A");
    // Without anything that says something else, it is the full screen, in a space for itself.
    let desktop = t.0.spaces.current;
    let (out, mode) = t.press_size("a", "");
    assert_eq!(mode, Mode::Fullscreen);
    has(&out, "mode=fullscreen");
    assert_ne!(t.0.spaces.current, desktop);
    // The same button goes back.
    assert_eq!(t.press_size("a", "").1, Mode::Floating);
    assert_eq!(t.0.spaces.current, desktop);
    // With Alt, it does something else.
    assert_eq!(t.press_size("a", "mod-alt").1, Mode::Maximized);
    // It goes back to that from the full screen.
    assert_eq!(t.press_size("a", "").1, Mode::Fullscreen);
    assert_eq!(t.press_size("a", "mod-alt").1, Mode::Maximized);
    assert_eq!(t.press_size("a", "mod-alt").1, Mode::Floating);
    // Two clicks on the title maximize the window.
    t.pointer("dblclick", "app_-a-bar", 150, 110);
    assert_eq!(t.window("a").mode, Mode::Maximized);
    t.pointer("dblclick", "app_-a-bar", 150, 10);
    assert_eq!(t.window("a").mode, Mode::Floating);

    t.send("+appearance settings:look window-zoom=fill");
    assert_eq!(t.press_size("a", "mod-alt").1, Mode::Fullscreen);
    assert_eq!(t.press_size("a", "").1, Mode::Floating);
    assert_eq!(t.press_size("a", "").1, Mode::Maximized);
    assert_eq!(t.press_size("a", "").1, Mode::Floating);
    t.send("+appearance settings:look window-zoom=fit");
    has(&t.press_size("a", "").0, "?measure 1 ");
    has(
        &t.pointer("dblclick", "app_-a-bar", 150, 110),
        "?measure 2 ",
    );
    assert_eq!(t.press_size("a", "mod-alt").1, Mode::Fullscreen);
}

#[test]
fn windows_that_arent_for_the_full_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 title=A");
    // It belongs to the other one, and stays with it.
    t.open("b", "width=300 height=200 parent=a");
    assert_eq!(t.press_size("b", "").1, Mode::Maximized);
    // It can't get larger than this.
    t.open("c", "width=300 height=200 max-width=500 max-height=400");
    has(&t.press_size("c", "").0, "?measure 1 ");
    // There is no button, and two clicks do nothing.
    let out = t.open("d", "width=300 height=200 fixed");
    assert!(!out.contains("app_-d-maximize"), "{out}");
    t.pointer("dblclick", "app_-d-bar", 150, 110);
    assert_eq!(t.window("d").mode, Mode::Floating);
}

#[test]
fn the_sign_of_the_button_for_the_size() {
    let mut t = Test::new();
    let has_dot = |out: &str| {
        let dot = out.split("+view app_-a-maximizeb ").nth(1);
        let dot = dot.unwrap_or_else(|| panic!("no dot in {out}"));
        dot.split('+').next().unwrap().contains("scale-100")
    };
    // It is the same circle, whatever it does.
    let out = t.open("a", "width=400 height=300");
    assert!(!has_dot(&out));
    has(&out, "+view app_-a-maximizea ");
    for zoom in ["fill", "fit", "full"] {
        let look = format!("+appearance settings:look window-zoom={zoom}");
        assert!(!has_dot(&t.send(&look)), "{zoom}");
    }
    // Alt only counts while someone is at the buttons.
    let out = t.send("!keydown 0 app_-a-root key=Alt code=AltLeft seat=c:s");
    assert!(!out.contains("maximize") && out.contains("handled=false"));
    let out = t.pointer("pointerenter", "app_-a-buttons", 10, 10);
    assert!(!has_dot(&out));
    has(&out, "keyup capture");
    let out = t.send("!keydown 1 app_-a-root key=Alt code=AltLeft seat=c:s");
    assert!(has_dot(&out));
    has(&out, "!ack keydown 1 handled=false");
    let out = t.send("!keyup 0 app_-a-root key=Alt code=AltLeft seat=c:s");
    assert!(!has_dot(&out));
    let out = t.send("!pointerenter 1 app_-a-maximize client-x=0 client-y=0 mod-alt seat=c:s");
    assert!(has_dot(&out));
    let out = t.pointer("pointerleave", "app_-a-buttons", 10, 90);
    assert!(!has_dot(&out));
    has(&out, "events=\"pointerdown capture, keydown capture\"");
    // It always leaves the full screen, so there is nothing else to show.
    t.send(".fullscreen app:a");
    let out = t.send("!pointerenter 2 app_-a-buttons client-x=0 client-y=0 mod-alt seat=c:s");
    assert!(!out.contains("scale-100"), "{out}");
}

/// A taskbar has all that a panel would, so nothing at the top brings the title bar.
#[test]
fn a_title_bar_in_the_full_screen_without_a_panel() {
    let mut t = Test::new();
    t.send("+reserve panel:space side=top");
    t.open("a", "width=400 height=300 title=A decorations=overlay");
    let out = t.send(".fullscreen app:a");
    let space = t.0.spaces.current;
    let edge = format!("full-edge-{space}");
    has(&out, &format!("+view {edge} "));
    t.open("a", "width=1000 height=800 decorations=overlay");

    // Whoever only passes there doesn't want it.
    t.pointer("pointerenter", &edge, 500, 1);
    t.pointer("pointerleave", &edge, 500, 9);
    assert!(!t.later(300).contains("fullbar"));
    t.pointer("pointerenter", &edge, 500, 1);
    let out = t.later(300);
    has(&out, "+view app_-a-fullbar ");
    has(&out, "top=0 height=36");
    has(&out, "+view app_-a-buttons ");
    has(&out, &format!("-view {edge}"));
    // It stays while the pointer is there.
    t.pointer("pointerenter", "app_-a-fullbar", 500, 9);
    assert!(!t.later(5000).contains("-view app_-a-fullbar"));
    t.pointer("pointerleave", "app_-a-fullbar", 500, 90);
    let out = t.later(10_000);
    has(&out, "-view app_-a-fullbar");
    has(&out, &format!("+view {edge} "));

    // A finger doesn't wait, and the button leaves the full screen.
    let out = t.pointer("pointerdown", &edge, 500, 1);
    has(&out, "+view app_-a-fullbar ");
    let (out, mode) = t.press_size("a", "");
    assert_eq!(mode, Mode::Floating);
    has(&out, "-view app_-a-fullbar");
    assert!(!out.contains(&format!("+view {edge}")), "{out}");
    has(&t.send(".fullscreen app:a"), "+view full-edge-");
    has(&t.send(".unfullscreen app:a"), "-view full-edge-");
}

#[test]
fn keys_for_the_full_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.send(".maximize app:a");
    let press = |t: &mut Test| {
        t.send("!keydown 0 app_-a-root key=f code=KeyF mod-ctrl mod-meta seat=c:s");
        t.window("a").mode
    };
    for style in ["mac", "pc"] {
        t.send(&format!("+key-bindings settings:keys style={style}"));
        assert_eq!(press(&mut t), Mode::Fullscreen);
        assert_eq!(press(&mut t), Mode::Maximized);
    }
}

const TABS: &str = "titlebars=always window-signs=boxes window-buttons=split-zoom titlebar-shape=tab \
    titlebar-height=24 window-frame-width=5";

#[test]
fn title_bars_that_are_tabs() {
    let mut t = Test::new();
    t.send(&format!("+appearance settings:look {TABS}"));
    let out = t.open("a", "width=400 height=300 x=100 y=200 title=A");
    // The window is below it, and one can use what is next to it.
    has(&out, "+view app_-a-back ");
    has(&out, "class=\"absolute   pointer-events-none\"");
    has(
        &out,
        "absolute top-0 start-[-5px] max-w-[410px] pointer-events-auto",
    );
    has(&out, "height=19");
    has(&out, "left-[-5px] top-[19px] right-[-5px] bottom-[-5px]");
    assert!(!out.contains("app_-a-lineleft"), "{out}");
    let names = t.window("a").groups().into_iter().map(|g| g.buttons);
    assert_eq!(names.collect::<Vec<_>>(), [["close"], ["maximize"]]);

    // It goes along the window with Shift, but no further than that.
    t.send("!resize 0 app_-a-bar width=110 height=19");
    let press = "client-x=120 client-y=205 button=0 mod-shift seat=c:s";
    let out = t.send(&format!("!pointerdown 0 app_-a-bar {press}"));
    has(&out, ".capture app_-a-bar");
    assert!(t.0.drags.is_empty());
    let out = t.pointer("pointermove", "app_-a-bar", 170, 205);
    has(&out, "start-[45px]");
    let out = t.pointer("pointermove", "app_-a-bar", 900, 205);
    has(&out, "start-[295px]");
    t.pointer("pointerup", "app_-a-bar", 900, 205);
    assert!(
        !t.pointer("pointermove", "app_-a-bar", 170, 205)
            .contains("app_-a-bar class")
    );
    // Without it, the window is moved.
    t.pointer("pointerdown", "app_-a-bar", 400, 205);
    assert!(!t.0.drags.is_empty());
    t.pointer("pointerup", "app_-a-root", 400, 205);
    // There is no button to minimize it.
    t.pointer("dblclick", "app_-a-bar", 400, 205);
    assert!(t.window("a").minimized);

    let out = t.send("-appearance settings:look");
    has(&out, "-view app_-a-back");
    has(&out, "skin-window");
}

#[test]
fn titles_that_stick_out() {
    let mut t = Test::new();
    let look = format!("{SQUARES} titlebar-shape=bubble titlebar-height=24 titlebar-raise=6");
    t.send(&format!("+appearance settings:look {look}"));
    let out = t.open("a", "width=400 height=300 title=A");
    has(&out, "+view app_-a-bubble ");
    has(
        &out,
        "h-[30px] mt-[-6px] skin-titlebar-bubble skin-titlebar-bubble-active",
    );
    // Not above the screen
    has(&t.send(".maximize app:a"), "h-[24px] mt-[-0px]");
}

#[test]
fn title_bars_across_the_frame() {
    let mut t = Test::new();
    let sizes = "window-frame-width=4 window-frame-top=2 titlebar-height=28";
    t.send(&format!(
        "+appearance settings:look {SQUARES} titlebar-shape=wide {sizes}"
    ));
    let out = t.open("a", "width=400 height=300 title=A");
    let wide = "absolute left-[-4px] right-[-4px] top-[-2px] skin-titlebar-wide \
                skin-titlebar-wide-active\" height=30";
    has(&out, &format!("@view app_-a-wide class=\"{wide}"));
    // The lines at the sides go down to the end of the window.
    let sides = "right-[-4px] top-[-2px] bottom-[-4px] skin-titlebar-wide-sides ";
    has(
        &out,
        &format!("@view app_-a-sides class=\"absolute left-[-4px] {sides}"),
    );
    // Only a bit is behind the title itself then.
    let bar = |out: &str| {
        let at = out.rfind("view app_-a-bar class=").unwrap();
        out[at..].split(" height=").next().unwrap().to_owned()
    };
    assert!(!bar(&out).contains("skin-titlebar-active"));
    assert!(bar(&out).contains("skin-titlebar-wide-bar-active"));
    // It comes and goes with the theme.
    let out = t.send(&format!("+appearance settings:look {SQUARES} {sizes}"));
    has(&out, "-view app_-a-wide");
    let theme = format!("{SQUARES} titlebar-shape=wide {sizes}");
    let out = t.send(&format!("+appearance settings:look {theme}"));
    has(&out, &format!("+view app_-a-wide class=\"{wide}"));
    // Without a frame, there is.
    let out = t.send(".maximize app:a");
    has(
        &out,
        "@view app_-a-wide class=\"absolute left-[-4px] right-[-4px] top-[-2px] hidden\"",
    );
    assert!(
        bar(&out).contains("skin-titlebar skin-titlebar-active"),
        "{out}"
    );
}

#[test]
fn buttons_at_both_sides() {
    let mut t = Test::new();
    let look = SQUARES.replace("=right", "=split-minimize");
    let sizes = "window-frame-width=1 window-frame-bottom=8 window-zoom=fill";
    t.send(&format!("+appearance settings:look {look} {sizes}"));
    let out = t.open("a", "width=400 height=300");
    let names = t.window("a").groups().into_iter().map(|g| g.buttons);
    assert_eq!(names.collect::<Vec<_>>(), [["minimize"], ["close"]]);
    has(&out, "right-[-1px] bottom-[-8px]");
    has(&out, "border-[1px] border-t-[1px] border-b-[8px]");
    t.pointer("dblclick", "app_-a-bar", 200, 205);
    assert_eq!(t.window("a").mode, Mode::Maximized);
}

const APP_MENUS: &str = "+menu app:bar window=a {
        +menu-item app:file label=File { +menu-item app:new label=New }
        +menu-item app:view label=View
    }";

#[test]
fn menus_in_windows() {
    let mut t = Test::new();
    t.open(
        "a",
        "width=400 height=300 x=100 y=200 decorations=overlay bar-height=44",
    );
    let out = t.send(&format!(
        "+appearance settings:look {SQUARES} menu-bar=window"
    ));
    has(&out, "#observe menu");
    has(&out, "+view app_-a-menus ");
    has(&out, "menu-bar ");
    // A title bar, and the menus below it. The content stays where it is.
    assert_eq!(t.window("a").bar(), 50.0);
    assert_eq!(t.window("a").content().y, 200.0);

    let out = t.send(APP_MENUS);
    has(&out, "+view app_-a-menus0 ");
    has(&out, "content=View");
    let out = t.pointer("pointerdown", "app_-a-menus0", 110, 190);
    let popup = "+popup app-menu-0 menu=app:file at=app_-a-menus0 \
        bar=\"app_-a-menus0 app_-a-menus1\" window=app:a seat=c:s";
    has(&out, popup);
    has(&out, "skin-pulldown skin-menu-bar-item-active");
    let out = t.send("!switch 0 app-menu-0 to=w:app_-a-menus1 seat=c:s");
    has(&out, "-popup app-menu-0");
    has(&out, "+popup app-menu-1 menu=app:view");
    // This one is about the first, which is gone.
    assert!(!t.send("!close 0 app-menu-0").contains("-popup"));
    has(&t.send("!close 0 app-menu-1"), "-popup app-menu-1");
    has(&t.send(".show-menu app:a seat=c:s"), "+popup app-menu-0 ");

    // The standard ones are only there for the active window, but it looks the same without them.
    t.send("+menu m:app window=app:a standard=app label=Notes +menu m:edit window=app:a standard=edit label=Edit");
    assert_eq!(t.window("a").titles.titles.len(), 4);
    t.send("-menu m:app -menu m:edit");
    assert_eq!(t.window("a").titles.titles.len(), 4);

    // One that nobody has used since then has them as well, with the name of its own app.
    t.open("d", "width=400 height=300 app-id=x.y");
    t.send("+application p:xy app-id=x.y name=Paint +menu m:edit window=app:a standard=edit label=Edit");
    let titles = &t.window("d").titles.titles;
    let titles: Vec<_> = titles.iter().map(|t| (&*t.id, &*t.label)).collect();
    assert_eq!(titles, [("m:app", "Paint"), ("m:edit", "Edit")]);
    t.send("-menu m:edit -app-window app:d");

    // Dialogs and those that draw everything themselves have none, and neither has the full screen.
    t.open("b", "width=400 height=300 decorations=none");
    t.open("c", "width=400 height=300 parent=a");
    assert!(!t.window("b").shows_menus() && !t.window("c").shows_menus());
    t.send(".fullscreen app:a");
    assert!(!t.window("a").shows_menus());

    let out = t.send("-appearance settings:look");
    has(&out, "#unobserve menu");
    assert_eq!(t.window("a").usual_bar(), 0.0);
}

const STANDARD: &str = "+menu m:app window=app:a standard=app label=Notes {
        +menu-item m:app-about label='About Notes'
        +menu-item m:app-start-0 label=Settings… shortcut='Ctrl+,'
        +menu-item m:app-hide label='Hide Notes'
        +menu-item m:app-quit label='Quit Notes'
    }
    +menu m:edit window=app:a standard=edit label=Edit
    +menu m:window window=app:a standard=window label=Window
    +menu m:help window=app:a standard=help label=Help";

#[test]
fn the_menu_of_the_app_is_in_the_others() {
    let mut t = Test::new();
    t.send("+appearance settings:look menu-bar=window");
    t.open("a", "width=600 height=300 x=100 y=200");
    t.send(APP_MENUS);
    let out = t.send(STANDARD);
    // File, Edit, View, Window and Help
    has(&out, "+view app_-a-menus4 ");
    assert!(!out.contains("-menus5") && !out.contains("=Notes"), "{out}");
    let out = t.pointer("pointerdown", "app_-a-menus0", 110, 190);
    has(&out, "+popup app-menu-0 menu=app:file ");
    has(&out, "+menu-item app-menu-0-line0 type=separator");
    has(
        &out,
        "+menu-item app-menu-0-app0-0 type=item from=m:app-quit",
    );
    // What comes while it is open
    let out = t.send("@menu m:app { +menu-item m:app-own-0 label=Sync }");
    has(&out, "content=Tools");
    let out = t.send("@menu-item app:file { +menu-item app:exit label=Exit }");
    has(&out, "-menu-item app-menu-0-app0-0");
    t.send("!close 0 app-menu-0");
    let out = t.pointer("pointerdown", "app_-a-menus3", 110, 190);
    has(&out, "+popup app-menu-3 at=");
    has(&out, "type=item from=m:app-own-0");
    // It looks the same while others are used.
    t.send("-menu m:app -menu m:edit -menu m:window -menu m:help");
    assert_eq!(t.window("a").titles.app_items.len(), 4);

    let mut t = Test::new();
    t.send("+appearance settings:look menu-bar=window menu-bar-style=button");
    t.open(
        "a",
        "width=600 height=300 decorations=overlay bar-height=44",
    );
    t.send(&format!("{APP_MENUS} {STANDARD}"));
    let out = t.pointer("pointerdown", "app_-a-menusbutton", 110, 190);
    has(&out, "label=Help type=menu from=m:help");
    has(
        &out,
        "+menu-item app-menu-more-app2-1 type=item from=m:app-quit",
    );
    assert!(!out.contains("from=m:app\n") && !out.contains("from=m:app "));
}

#[test]
fn menus_depend_on_the_window() {
    let mut t = Test::new();
    let look = "window-signs=squares window-buttons=right menu-bar=window menu-bar-style=auto";
    t.send(&format!("+appearance settings:look {look}"));
    let overlay = "width=400 height=300 decorations=overlay bar-height=44";
    let out = t.open("a", &format!("{overlay} app-id=notes"));
    // Its toolbar is at the top, with a button.
    has(&out, "+view app_-a-menusbutton ");
    assert_eq!(t.window("a").bar(), 0.0);
    t.open("b", &format!("{overlay} app-id=paint menus=bar"));
    assert_eq!(t.window("b").bar(), 50.0);
    t.open("c", "width=400 height=300 app-id=editor");
    assert_eq!(t.window("c").bar(), 50.0);

    // Someone wants it otherwise.
    let out = t.pointer("pointerdown", "app_-a-menusbutton", 110, 190);
    has(
        &out,
        "+menu-item app-menu-more-bar label=\"Menu Bar\" type=checkbox",
    );
    let out = t.send("!activate 0 app-menu-more-bar");
    has(&out, "-popup app-menu-more");
    has(&out, ".set menu-bars value=\"notes=bar\"");
    has(&out, "+view app_-a-menus ");
    assert_eq!(t.window("a").bar(), 50.0);
    t.send(&format!(
        "!pointerdown 0 app_-a-menus x=110 y=190 button=2 seat=c:s"
    ));
    let out = t.send("!activate 1 app-menu-choice-bar");
    has(&out, ".set menu-bars value=\"notes=button\"");
    assert_eq!(t.window("a").bar(), 0.0);
    // Also for what is opened later
    t.send("!change 0 windows:menu-bars value=\"notes=bar evil:x=bar\"");
    t.open("d", &format!("{overlay} app-id=notes"));
    assert_eq!((t.window("a").bar(), t.window("d").bar()), (50.0, 50.0));
}

#[test]
fn menus_behind_a_button() {
    let mut t = Test::new();
    t.send("+appearance settings:look menu-bar=window menu-bar-style=button");
    t.send(APP_MENUS);
    let out = t.open(
        "a",
        "width=400 height=300 decorations=overlay bar-height=44",
    );
    // After the dots, and the app leaves space for it.
    has(&out, "+view app_-a-menusbutton ");
    has(&out, "safe-corners=\"116 0 0 0\"");
    let out = t.pointer("pointerdown", "app_-a-menusbutton", 110, 190);
    has(
        &out,
        "+popup app-menu-more at=app_-a-menusbutton window=app:a",
    );
    has(
        &out,
        "+menu-item app-menu-more-0 label=File type=menu from=app:file",
    );
    has(&t.send("!close 0 app-menu-more"), "-popup app-menu-more");
    let out = t.send("+appearance settings:look");
    has(&out, "-view app_-a-menusbutton");
}

const SMALL: &str =
    "+theme c:theme-dark current font-size=11 control-size=23 item-size=20 toolbar-size=36";
const USUAL: &str =
    "+theme c:theme-dark current font-size=14 control-size=24 item-size=28 toolbar-size=52";

#[test]
fn windows_follow_the_sizes_of_a_theme() {
    let mut t = Test::new();
    t.send(USUAL);
    t.open("a", "width=600 height=400 x=100 y=136");
    let out = t.send(SMALL);
    has(&out, "width=536 height=315 x=100 y=136");
    t.open("a", "width=536 height=315 x=100 y=136");
    // It only draws something else.
    t.open("a", "width=536 height=315 x=100 y=136 title=B");
    let out = t.send(USUAL);
    has(&out, "width=600 height=400 x=100 y=136");
    t.open("a", "width=600 height=400 x=100 y=136");

    // New ones are like that from the start.
    t.send(SMALL);
    has(&t.open("b", "width=400 height=300"), "width=357 height=236");
    let out = t.open("c", "width=400 height=300 keep-size");
    assert!(!out.contains("width=357"), "{out}");
    let out = t.open("d", "width=400 height=300 fixed");
    assert!(!out.contains("width=357"), "{out}");
    // Never smaller than the app can be
    let out = t.open("e", "width=400 height=300 min-width=380 min-height=290");
    has(&out, "width=380 height=290");
}

#[test]
fn windows_that_someone_has_resized_stay_as_they_are() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.pointer("pointerdown", "app_-a-right", 500, 200);
    t.pointer("pointermove", "app_-a-root", 500, 200);
    t.pointer("pointermove", "app_-a-root", 560, 200);
    t.open("a", "width=460 height=300 x=100 y=136");
    t.pointer("pointerup", "app_-a-root", 560, 200);
    assert_eq!(t.window("a").usual, None);
    assert!(!t.send(SMALL).contains("!configure"));

    // The app has changed its mind.
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.open("a", "width=500 height=300 x=100 y=136");
    assert!(!t.send(SMALL).contains("!configure"));

    // One that fills the screen has the other size afterwards.
    let mut t = Test::new();
    t.open("a", "width=600 height=400 x=100 y=136");
    t.send(".maximize app:a");
    t.open("a", "width=1000 height=764 x=100 y=136");
    assert!(!t.send(SMALL).contains("!configure"));
    has(&t.send(".unmaximize app:a"), "width=536 height=315");
}

#[test]
fn windows_from_before_the_panels_get_out_of_their_way() {
    let mut t = Test::new();
    // It is as high as the screen.
    t.open("a", "width=400 height=900");
    t.open("a", "width=400 height=764");
    // Someone has put this one there.
    t.open("b", "width=400 height=300 x=100 y=700");
    let out = t.send("+reserve w:panels top=30 bottom=80");
    has(&out, "width=400 height=654");
    assert_eq!(t.at("a").1, 30.0);
    assert_eq!(t.at("b").1, 664.0);
}

#[test]
fn title_bars_fly_to_the_taskbar() {
    let mut t = Test::new();
    t.send(&format!(
        "+appearance settings:look {SQUARES} window-animation=title"
    ));
    let out = t.open("a", "width=400 height=300 x=100 y=136 title=Cats");
    // It opens at once.
    assert!(
        !out.contains("opacity=0") && !out.contains("exit="),
        "{out}"
    );
    t.send("+dock-place d:a window=app:a x=300 y=770 width=160 height=28");
    let out = t.send(".minimize app:a");
    has(&out, "+view flight1-0 ");
    has(&out, "content=Cats");
    has(&out, "left=300.0 top=771.0 width=160.0 height=26.0");
    assert!(t.window("a").is_gone);
    has(&t.later(400), "-view flight1-0");
    // It is there again when the title bar is.
    let out = t.send(".activate app:a");
    has(&out, "+view flight2-0 ");
    assert_eq!(t.window("a").shift.opacity, 0.0);
    // Whatever happens meanwhile, it is where it belongs.
    has(&t.send(".minimize app:a"), "-view flight2-0");
    assert!(t.window("a").is_gone);
    t.send(".activate app:a");
    t.later(2000);
    let window = t.window("a");
    assert_eq!((window.shift, window.pace), (views::Shift::default(), None));
    assert!(!window.is_gone && t.0.flights.next().is_none());

    has(&t.send(".maximize app:a"), "+view flight");
    t.open("a", "width=1000 height=774 title=Cats");
    assert!(t.window("a").morph.is_none());
    // Someone doesn't want that.
    t.send(&format!(
        "+appearance settings:look {SQUARES} window-animation=title reduced-motion"
    ));
    let out = t.send(".minimize app:a");
    assert!(!out.contains("flight") && t.window("a").is_gone, "{out}");
}

#[test]
fn outlines_come_out_of_icons() {
    let mut t = Test::new();
    t.send("+appearance settings:look window-animation=outlines");
    let props = "width=400 height=300 x=300 y=200";
    let out = t.open("a", &format!("{props} from=\"10 20 64 64\""));
    has(&out, "+view flight1-3 ");
    has(&out, "translate-x-[-290.0px]");
    has(&out, "opacity=0");
    has(&t.later(600), "opacity=1");
    let out = t.send("-app-window app:a");
    has(&out, "+view flight2-0 ");
    has(&out, "left=10.0 top=20.0 width=64.0 height=64.0");
    has(&t.later(600), "-view flight2-3");
    // Without an icon, there is nothing that they could come from.
    assert!(!t.open("b", props).contains("flight"));

    let mut t = Test::new();
    t.send("+appearance settings:look window-animation=minimize-outlines");
    let out = t.open("a", &format!("{props} from=\"10 20 64 64\""));
    assert!(!out.contains("flight"), "{out}");
    has(&t.send(".minimize app:a"), "+view flight1-0 ");
}

#[test]
fn only_an_outline_follows_the_pointer() {
    let mut t = Test::new();
    t.send(&format!(
        "+appearance settings:look {SQUARES} window-drag=frame"
    ));
    t.open("a", "width=400 height=300 x=100 y=136");
    let start = t.at("a");
    t.pointer("pointerdown", "app_-a-bar", 150, 120);
    let out = t.pointer("pointermove", "app_-a-root", 160, 140);
    has(&out, "+view outline1 ");
    has(
        &out,
        "edges=\"dotted inverted, dotted inverted, dotted inverted, dotted inverted\"",
    );
    let out = t.pointer("pointermove", "app_-a-root", 180, 150);
    has(&out, "@view outline1 ");
    assert!(!out.contains("app_-a-root"), "{out}");
    assert_eq!(t.at("a"), start);
    let out = t.pointer("pointerup", "app_-a-root", 180, 150);
    has(&out, "-view outline1");
    assert_eq!(t.at("a"), (start.0 + 30.0, start.1 + 30.0));

    // The app only hears of the size that it gets in the end.
    let start = t.at("a");
    t.pointer("pointerdown", "app_-a-top-left", 130, 150);
    t.pointer("pointermove", "app_-a-root", 130, 150);
    let out = t.pointer("pointermove", "app_-a-root", 90, 130);
    has(&out, "view outline2 ");
    assert!(!out.contains("!configure"), "{out}");
    let out = t.pointer("pointerup", "app_-a-root", 90, 130);
    has(&out, "-view outline2");
    has(&out, "width=440 height=320");
    assert_eq!(t.at("a"), start);
    t.open("a", "width=440 height=320 x=100 y=136");
    assert_eq!(t.at("a"), (start.0 - 40.0, start.1 - 20.0));
}

#[test]
fn outlines_go_with_their_window() {
    let mut t = Test::new();
    t.send("+appearance settings:look window-drag=outline");
    t.open("a", "width=400 height=300 x=100 y=136");
    t.pointer("pointerdown", "app_-a-bar", 150, 110);
    let out = t.pointer("pointermove", "app_-a-root", 190, 190);
    has(&out, "edges=\"dotted inverted\"");
    has(&t.send("-app-window app:a"), "-view outline1");
    // What filled the screen is there below the pointer at once.
    t.open("b", "width=400 height=300 x=100 y=136");
    t.send(".maximize app:b");
    t.open("b", "width=1000 height=764");
    t.pointer("pointerdown", "app_-b-bar", 150, 10);
    t.pointer("pointermove", "app_-b-root", 190, 90);
    let out = t.pointer("pointermove", "app_-b-root", 200, 120);
    assert!(!out.contains("view outline"), "{out}");
}

#[test]
fn windows_of_glass_come_closer() {
    let mut t = Test::new();
    t.send("+appearance settings:look window-animation=glass");
    let out = t.open("a", "width=400 height=300 from=\"10 20 64 64\"");
    has(&out, "scale=0.9000 opacity=0");
    has(&out, "scale-x-[0.9000] scale-y-[0.8550] opacity-0");
    has(&t.later(60), "opacity 250ms ease-out");
    t.send(".minimize app:a");
    assert_eq!(t.window("a").shift.scale, 0.6);
    has(&t.later(400), "class=\"absolute hidden");
    t.send(".activate app:a");
    t.later(2000);
    assert_eq!(t.window("a").shift, views::Shift::default());
}

/// What each screen shows, by the name of its desktop
fn shown(t: &Test) -> Vec<String> {
    let spaces = &t.0.spaces;
    let shown = t.0.displays.iter().map(|d| spaces.shown_on(&d.key));
    let of = |id| spaces.list.iter().find(|s| s.id == id).unwrap();
    shown.map(|id| t.0.space_name(of(id))).collect()
}

#[test]
fn all_screens_change_spaces_together() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=100 y=136 title=A");
    t.open("b", "width=300 height=200 x=1100 y=136 title=B");
    // Each has its own ones without the setting.
    t.send(".new-space w:manager");
    assert_eq!(t.0.spaces.list.len(), 3);
    t.send("!change 0 windows:spaces value=together");
    assert_eq!(t.0.spaces.list.len(), 4);
    assert_eq!(shown(&t), ["Desktop 2", "Desktop 2"]);
    t.later(1000);
    assert!(t.window("a").is_gone && t.window("b").is_gone);
    t.send(".previous-space w:manager seat=c:s");
    assert_eq!(shown(&t), ["Desktop 1", "Desktop 1"]);

    // A window goes to another set, on its own screen.
    t.send(".activate app:b");
    t.send(".to-space app:b to=next");
    assert_eq!(shown(&t), ["Desktop 2", "Desktop 2"]);
    assert_eq!(t.0.display(t.window("b").space).key, "dp-2");
    let other = t.window("b").space;
    t.send(&format!(".to-space app:a to={other}"));
    assert_eq!(t.0.display(t.window("a").space).key, "dp-1");

    // One in the full screen is a part of its set.
    t.send(".fullscreen app:b");
    assert_eq!(shown(&t), ["Desktop 2", "B"]);
    t.send(".activate app:a");
    t.send(".previous-space w:manager");
    assert_eq!(shown(&t), ["Desktop 1", "Desktop 1"]);
    t.send(".next-space w:manager");
    assert_eq!(shown(&t), ["Desktop 2", "B"]);
    t.send(".unfullscreen app:b");
    assert_eq!(shown(&t), ["Desktop 2", "Desktop 2"]);

    // Without the other screen, its windows are in the same set.
    t.send("-screen c:dp-2");
    assert_eq!(t.0.spaces.list.len(), 2);
    assert_eq!(t.window("b").space, t.window("a").space);
    t.send(TWO);
    assert_eq!(shown(&t), ["Desktop 2", "Desktop 2"]);
    assert_eq!(t.0.display(t.window("b").space).key, "dp-2");
    assert_eq!(t.at("b").0, 1100.0);

    // All of a set is removed.
    let last = t.window("a").space;
    t.0.remove_desktop(last, "").unwrap();
    assert_eq!(t.0.spaces.list.len(), 2);
    assert_eq!(shown(&t), ["Desktop 1", "Desktop 1"]);
    assert!(t.0.spaces.is_shown(t.window("b").space));
}

#[test]
fn screens_show_their_numbers() {
    let mut t = Test::new();
    // The order in which they come doesn't matter.
    t.send(
        "+screen c:dp-2 name=Right x=1000 y=0 width=600 height=500 scale=1 \
         +screen c:hdmi-1 name=Beamer x=1600 y=0 width=600 height=500 scale=1 \
         +screen c:dp-1 name=Left x=0 y=0 width=1000 height=800 scale=1 main \
         +screen c:virtual-a-v name=Remote x=0 y=900 width=600 height=500 scale=1 of=a:v",
    );
    let out = t.send(".identify w:manager");
    has(&out, "+view identify0 ");
    has(&out, "left=360.0 top=290.0 width=280.0 height=220.0");
    has(&out, "+text identify1-name content=Right");
    has(&out, "+text identify2-name content=Beamer");
    assert!(!out.contains("Remote"), "{out}");
    assert!(!t.later(2000).contains("identify"));
    let out = t.later(4000);
    has(&out, "-view identify0");
    has(&out, "-view identify2");
}

/// Without a desktop
mod alone;
/// Phones next to desktops
mod devices;
mod fitted;
/// Small panels next to something
mod panels;
#[test]
fn a_window_vanishes_while_someone_holds_it() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=200");
    t.open("b", "width=400 height=300 x=200 y=300");
    t.pointer("pointerdown", "app_-a-bar", 200, 190);
    let out = t.pointer("pointermove", "app_-a-root", 2, 400);
    has(&out, "+view snap-hint");
    has(&t.send("-app-window app:a"), "-view snap-hint");
    // The same in the overview
    t.open("a", "width=400 height=300 x=100 y=200");
    t.send("!activate 0 w:show-all seat=c:s");
    t.pointer("pointerdown", "app_-a-root", 200, 300);
    t.send("-app-window app:a");
    t.pointer("pointerup", "app_-b-root", 200, 300);
    assert!(t.0.is_overview_open());
}

#[test]
fn minimized_windows_dont_take_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    t.send(".minimize app:b");
    t.send(".fullscreen app:b");
    assert_eq!(t.0.spaces.current, t.window("a").space);
    t.send(".activate app:b");
    assert_eq!(t.0.spaces.current, t.window("b").space);
    assert_ne!(t.window("b").space, t.window("a").space);
}

#[test]
fn the_full_screen_of_another_screen_isnt_left_empty() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=100 y=136");
    t.open("b", "width=300 height=200 x=1100 y=136");
    t.open("c", "width=300 height=200 x=1200 y=136");
    t.send(".fullscreen app:b");
    t.send(".activate app:a");
    t.send(".minimize app:b");
    assert!(t.0.spaces.is_shown(t.window("c").space));
    assert!(t.window("a").active);
}

#[test]
fn the_full_screen_of_a_screen_that_vanishes_is_still_seen() {
    let mut t = two_screens();
    t.open("a", "width=300 height=200 x=100 y=136");
    t.open("b", "width=300 height=200 x=1100 y=136");
    t.send(".fullscreen app:b");
    t.send("-screen c:dp-2");
    assert!(t.window("b").active);
    assert!(t.0.spaces.is_shown(t.window("b").space));
}

#[test]
fn windows_stay_in_the_space_that_they_were_moved_to() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    let out = t.send(".to-space app:b to=new");
    let state = out.lines().rfind(|l| l.contains("for=app:b"));
    has(state.expect("it is saved"), "space=2");
}

#[test]
fn beads_show_their_signs_together() {
    let mut t = Test::new();
    t.send("+appearance s:look titlebars=always window-buttons=left window-signs=beads");
    let out = t.open("a", "width=600 height=300 x=100 y=136");
    has(&out, "skin-window-button-minimize");
    has(&out, "skin-window-button-maximize");
    // It stands on its lower edge, and has a shadow instead of a frame.
    has(&out, "rounded-t-window");
    assert!(!out.contains("skin-window-frame"));
    let sign = "+view app_-a-closesign0 class=\"absolute border";
    assert!(!out.contains(sign));
    // Whichever one the pointer is at, all show what they do.
    let out = t.pointer("pointerenter", "app_-a-buttons", 0, 0);
    has(&out, sign);
    has(&out, "+view app_-a-maximizesign1 class=\"absolute border");
    assert!(
        !t.pointer("pointerleave", "app_-a-buttons", 0, 0)
            .contains(sign)
    );
}

#[test]
fn questions_of_the_desktop_stay_above_apps() {
    let mut t = Test::new();
    t.open("a", "width=600 height=400");
    let out = t.send(
        "?expand 99 controls:ask kind=app-window width=300 height=200 title=Sure heading fixed over",
    );
    has(&out, "over");
    has(&out, "unlisted");
    t.send(".activate app:a");
    let order = |t: &Test, id: &str| t.0.windows[id].order;
    assert!(order(&t, "controls:ask") > order(&t, "app:a"));
    // Apps can't cover others like that.
    t.open("b", "width=300 height=200 over");
    assert!(!t.window("b").is_over && order(&t, "app:b") < order(&t, "controls:ask"));
}

#[test]
fn tools_are_small_and_in_no_list() {
    let mut t = Test::new();
    t.send("+appearance s:look titlebars=always window-buttons=left window-signs=beads titlebar-height=22");
    t.open("a", "width=600 height=400 x=100 y=136");
    let out = t.open("b", "width=200 height=300 x=200 y=200 parent=a tool");
    has(&out, "unlisted");
    has(&out, "app_-b-close");
    assert!(!out.contains("app_-b-minimize"));
    let bar = |t: &Test, id: &str| t.window(id).look.bar();
    assert!(bar(&t, "b") < bar(&t, "a"));
    t.send(".minimize app:b");
    assert!(!t.window("b").minimized);
    // It stays small in another theme.
    t.send("@appearance s:look titlebar-height=30");
    assert!(bar(&t, "b") < bar(&t, "a"));
    t.send("!activate 0 w:show-all seat=c:s");
    assert!(t.0.is_picked_from("app:a") && !t.0.is_picked_from("app:b"));
}

#[test]
fn windows_that_wait_for_a_box_get_darker() {
    let mut t = Test::new();
    t.open("a", "width=600 height=300 x=100 y=136");
    assert!(
        !&t.open("b", "width=300 height=200 parent=a sheet modal")
            .contains("scrim")
    );
    // With another theme, while it is open
    let out = t.send(&format!("+appearance s:look {DIALOG_BOXES}"));
    has(&out, "@view app_-a-root {");
    has(&out, "+view app_-a-scrim ");
    // It is drawn again, so it needs that again, too.
    has(
        &t.open("a", "width=640 height=300 x=100 y=136"),
        "+view app_-a-scrim ",
    );
    assert!(!&t.send("@app-window app:b title=B").contains("scrim"));
    has(&t.send("-app-window app:b"), "-view app_-a-scrim");
    // Nothing waits for one that isn't modal.
    assert!(
        !&t.open("c", "width=300 height=200 parent=a sheet")
            .contains("scrim")
    );
}

#[test]
fn sheets_fit_on_a_smaller_screen() {
    let mut t = Test::new();
    t.open("a", "width=600 height=300 x=100 y=136");
    t.open("b", "width=300 height=600 parent=a sheet");
    let out = t.send("!resize 0 screen width=1000 height=500");
    has(&out, "!configure");
    assert!(t.window("b").limit.is_some_and(|l| l.h < 500.0), "{out}");
}

#[test]
fn the_lower_end_of_sheets_is_on_the_screen() {
    let mut t = Test::new();
    t.open("a", "width=600 height=500 x=100 y=236");
    let height = |t: &Test| t.window("b").drawn().h;
    let out = t.open("b", "width=300 height=700 parent=a sheet");
    let (at, high) = (t.at("b").1, height(&t));
    has(&out, &format!("width=300 height={high} x=250 y=236"));
    assert!(high < 700.0 && at + high <= 800.0, "{at} {high}");
    // With a theme whose title bars are higher, a window at the top gets lower.
    t.send(".maximize app:a");
    t.open("a", "width=1000 height=764 x=100 y=236");
    t.open("b", "width=300 height=790 parent=a sheet");
    let old = height(&t);
    let out = t.send("+appearance settings:look titlebars=always titlebar-height=60");
    let (at, high) = (t.at("b").1, height(&t));
    assert!(high < old && at + high <= 800.0, "{at} {high} {out}");
}

/// Windows on a phone
mod phone;

#[test]
fn windows_that_go_while_all_are_shown() {
    let mut t = Test::new();
    for id in ["a", "b", "c"] {
        t.open(id, "width=600 height=500 x=100 y=136 app-id=x.y");
    }
    // Those of one app, whose newest window is closed
    t.0.open_overview(Some("app:c".into()), "c:s").unwrap();
    t.send("-app-window app:c");
    let app = |t: &Test| t.0.overview.as_ref().unwrap().app.clone();
    assert_eq!(app(&t).as_deref(), Some("app:b"));
    t.send("-app-window app:b -app-window app:a");
    assert_eq!(app(&t), None);
}

#[test]
fn a_window_that_is_dragged_stays_there_in_the_overview() {
    let mut t = Test::new();
    t.open("a", "width=600 height=500 x=100 y=136");
    t.pointer("pointerdown", "app_-a-bar", 300, 120);
    t.pointer("pointermove", "app_-a-bar", 340, 160);
    assert!(!t.0.drags.is_empty());
    t.send("!activate 0 w:show-all seat=c:s");
    assert!(t.0.drags.is_empty());
}

#[test]
fn borders_of_buttons_do_not_move_their_signs() {
    let mut t = Test::new();
    let size = "window-button-width=21 window-button-height=21";
    t.send(&format!("+appearance settings:look {SQUARES} {size}"));
    let out = t.open("a", "width=400 height=300 title=A");
    // They are beside the button and not in it: that is closed before.
    let at = out.find("+view app_-a-maximizeface").unwrap();
    let (_, inside) = out[at..].split_once("{\n").unwrap();
    let sign = "}\n+view app_-a-maximizesign0 ";
    assert!(inside.starts_with(sign), "{inside}");
}
