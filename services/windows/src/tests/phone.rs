use super::*;
use crate::cards::View;

const BAR: &str = "phone-home";

fn phone() -> Test {
    let mut t = Test::new();
    t.send("!resize 0 screen width=390 height=844");
    t.send("+reserve panel:space top=44 safe +appearance s:look device=phone");
    t
}

fn view(t: &Test) -> View {
    t.0.stages.first().expect("it is a phone").view
}

fn current(t: &Test) -> Option<String> {
    t.0.stages.first().and_then(|stage| stage.current.clone())
}

/// One that knows about what covers its content
const OVERLAY: &str = "width=600 height=400 decorations=overlay";

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

/// A finger that goes from one place to another, and stops there
fn drag(t: &mut Test, part: &str, root: &str, from: (i32, i32), to: (i32, i32)) -> String {
    t.pointer("pointerdown", part, from.0, from.1);
    let sign = |a: i32, b: i32| (b - a).signum() * 13;
    // The first step says which way it goes.
    let first = (
        from.0 + sign(from.0, to.0) * i32::from((to.0 - from.0).abs() > (to.1 - from.1).abs()),
        from.1 + sign(from.1, to.1) * i32::from((to.0 - from.0).abs() <= (to.1 - from.1).abs()),
    );
    t.pointer("pointermove", root, first.0, first.1);
    t.pointer("pointermove", root, to.0, to.1);
    t.pointer("pointerup", root, to.0, to.1)
}

#[test]
fn windows_fill_a_phone() {
    let mut t = phone();
    let out = t.open("a", OVERLAY);
    has(
        &out,
        "max-width=390 max-height=844 x=0 y=0 radius=0 mode=maximized",
    );
    has(&out, "safe-area=\"44 0 20 0\"");
    has(&out, "device=phone width=390 height=844");
    has_no(&out, "app_-a-buttons");
    has_no(&out, "app_-a-row");
    let out = t.open(
        "a",
        "width=390 height=844 decorations=overlay status-bar=light",
    );
    has_no(&out, "!configure");
    has(&out, "status-bar=light");

    // A keyboard doesn't change the size.
    let out = t.send("+reserve keys:space bottom=273 keyboard");
    has(&out, "safe-area=\"44 0 273 0\"");
    has_no(&out, "device=phone width=");
    has(&out, "transition=\"safe-area physics-spring");
    // What is at the bottom goes down with a finger that pulls it, and then as fast as the keyboard.
    let out = t.send("+reserve keys:space bottom=100 keyboard pulled");
    has(&out, "safe-area=\"44 0 100 0\"");
    has_no(&out, "transition=\"safe-area");
    let out = t.send("-reserve keys:space");
    has(&out, "safe-area=\"44 0 20 0\"");
    has(&out, "transition=\"safe-area physics-spring");
}

#[test]
fn a_phone_on_its_side() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.open("b", "width=300 height=200 title=Old orientation=landscape");
    assert_eq!(t.window("b").orientation, Some("landscape"));
    t.send("!resize 1 screen width=844 height=390");
    // The camera is at the left now.
    let out = t.send("+reserve panel:space top=28 left=44 safe");
    has(&out, "x=44 y=72 radius=0 mode=maximized");
    has(&out, "width=800 height=298");
    has(&out, "safe-area=\"28 0 20 0\"");
    has(&out, "x=44 y=0 radius=0 mode=maximized");
    has(&t.send(".fullscreen app:b"), "x=0 y=0");
    t.send(".unfullscreen app:b");
    // A sheet isn't as wide as all of it.
    let out = t.open("c", "width=300 height=200 parent=b sheet");
    has(&out, "left=124.0");
    has(&out, "width=640");
}

#[test]
fn a_window_wants_the_phone_on_its_side() {
    let mut t = phone();
    let out = t.open(
        "a",
        "width=390 height=844 decorations=overlay orientation=landscape",
    );
    has(&out, "+screen-orientation phone-orientation to=landscape");
    let out = t.open("a", "width=390 height=844 decorations=overlay");
    has(&out, "-screen-orientation phone-orientation");
    t.open(
        "a",
        "width=390 height=844 decorations=overlay orientation=portrait",
    );
    has(&t.send(".minimize app:a"), "-screen-orientation");
}

#[test]
fn what_does_not_know_about_the_status_bar_is_below_it() {
    let mut t = phone();
    let out = t.open("a", "width=500 height=300 title=Old");
    has(&out, "+view app_-a-row");
    has(&out, "+view app_-a-menusbutton");
    has(
        &out,
        "y=88 radius=0 mode=maximized device=phone width=390 height=736",
    );
    let out = t.send(".fullscreen app:a");
    has(&out, "-view app_-a-row");
    has(&out, "mode=fullscreen");
    has(&out, "width=390 height=844");
    has(&t.send(".unfullscreen app:a"), "+view app_-a-row");
}

#[test]
fn pictures_are_made_smaller_if_they_do_not_fit() {
    let mut t = phone();
    let out = t.open("a", "width=780 height=400 decorations=none fixed picture");
    has(&out, "scale=0.5000");
    has_no(&out, "device=phone width=");
    let out = t.open("b", "width=200 height=300 decorations=none fixed picture");
    has_no(&out, "app_-b-row");
    let content = out.lines().find(|l| l.contains("+view app_-b-content"));
    has_no(content.expect("it has content"), " scale=");
}

#[test]
fn windows_are_where_they_were_on_the_desktop() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    t.open("b", "width=300 height=200 x=500 y=136");
    t.send(".maximize app:b");
    let (a, b) = (t.at("a"), t.at("b"));
    let out = t.send("+appearance s:look device=phone");
    has(&out, "-view app_-a-bar");
    has(&out, "+view phone-home");
    t.open("a", "width=1000 height=736 x=0 y=44");
    t.open("b", "width=1000 height=736 x=0 y=44");
    assert_eq!((t.at("a"), t.at("b")), (a, b));

    let out = t.send("+appearance s:look");
    has(&out, "-view phone-home");
    has(&out, "+view app_-a-bar");
    has(&out, "width=400 height=300 x=100 y=136");
    assert_eq!(t.at("a"), a);
    assert_eq!(t.window("a").size, Size { w: 400.0, h: 300.0 });
    assert_eq!(t.window("b").mode, Mode::Maximized);
    has(
        &t.send(".unmaximize app:b"),
        "width=300 height=200 x=500 y=136",
    );
    // One that hasn't been on a desktop gets a place there.
    t.send("+appearance s:look device=phone");
    t.open("c", "width=320 height=240");
    assert!(!t.window("c").is_placed);
    has(&t.send("+appearance s:look"), "width=320 height=240");
    assert!(t.window("c").is_placed && t.window("c").phone.is_none());
}

#[test]
fn the_desktop_survives_a_crash_on_a_phone() {
    let mut t = Test::new();
    t.open("a", "width=400 height=300 x=100 y=136");
    let out = t.send("+appearance s:look device=phone");
    let states = out.lines().filter(|l| l.starts_with("+state app_-a"));
    let state = states.last().expect("it is remembered").to_owned();
    has(&state, "desk-width=400 desk-height=300");
    let mut t = Test::new();
    t.send(&state);
    t.send("+appearance s:look device=phone");
    t.open("a", "width=1000 height=736 x=100 y=136");
    has(
        &t.send("+appearance s:look"),
        "width=400 height=300 x=100 y=136",
    );
}

#[test]
fn dialogs_come_from_below() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    let out = t.open("b", "width=300 height=200 parent=a sheet modal");
    // With the grip, and the space for the bar
    has(&out, "+view app_-b-grip");
    has(&out, "enter=translate-y-[240.0]");
    has(&out, "sheet device=phone width=390 height=200");
    let place = t.window("b").phone.as_ref().expect("on a phone").place;
    assert_eq!(place.frame.at.y, 604.0);
    // The window behind it gets smaller and darker.
    assert!(t.window("a").shift.scale < 1.0 && t.window("a").shift.is_lifted);
    assert!(t.window("b").active);

    // It is above the keyboard.
    t.send("+reserve keys:space bottom=273 keyboard");
    let place = t.window("b").phone.as_ref().expect("on a phone").place;
    assert_eq!(place.frame.at.y, 844.0 - 273.0 - 220.0);
    let out = t.send("+reserve keys:space bottom=200 keyboard pulled");
    has_no(&out, "top physics-spring");
    has(
        &t.send("+reserve keys:space bottom=273 keyboard"),
        "top physics-spring",
    );
    t.send("-app-window app:b");
    assert!(t.window("a").active);
    assert_eq!(t.window("a").shift.scale, 1.0);
}

#[test]
fn sheets_as_high_as_what_is_in_them() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    let props = "width=390 height=200 parent=a sheet modal fit-height";
    let out = t.open("b", props);
    has(&out, "events=\"pointerdown,scroll,fit\"");
    // It is below the screen, and the app doesn't hear how high it is there.
    has_no(&out, "sheet device=phone width=");
    let place = |t: &Test, name: &str| t.window(name).phone.as_ref().expect("on a phone").place;
    assert_eq!(place(&t, "b").content.size.h, place(&t, "b").most.h);
    assert_eq!(t.window("b").shift.y, place(&t, "b").height());
    let out = t.send("!fit 0 app_-b-content width=390 height=300.0");
    has(&out, "sheet device=phone width=390 height=300");
    assert_eq!(place(&t, "b").frame.at.y, 504.0);
    assert_eq!(t.window("b").shift.y, place(&t, "b").height());
    t.later(100);
    assert_eq!(t.window("b").shift.y, 0.0);
    // Whatever the app says
    t.open("b", &props.replace("200", "250"));
    assert_eq!(place(&t, "b").frame.at.y, 504.0);
    t.send("!fit 1 app_-b-content width=390 height=5000.0");
    assert_eq!(place(&t, "b").content.size.h, place(&t, "b").most.h);
    let before = place(&t, "b").most.h;
    t.send("+reserve keys:space bottom=273 keyboard");
    let now = place(&t, "b");
    assert!(now.content.size.h == now.most.h && now.most.h < before);
    t.send("-reserve keys:space");

    // One that can't have the width of the screen is smaller, so there is space for more of it.
    t.open("c", "width=780 height=200 parent=a sheet fixed fit-height");
    t.send("!fit 2 app_-c-content width=780 height=400.0");
    let now = place(&t, "c");
    assert_eq!((now.scale, now.content.size.h), (0.5, 400.0));
    t.send("!fit 3 app_-c-content width=780 height=5000.0");
    let now = place(&t, "c");
    assert!(now.scale == 0.5 && now.content.size.h * 0.5 <= now.most.h);
}

#[test]
fn sheets_are_pulled_down() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    let props = "width=390 height=400 parent=a sheet modal";
    t.open("b", props);
    let (grip, root) = ("app_-b-grip", "app_-b-root");
    t.pointer("pointerdown", grip, 100, 410);
    has(
        &t.pointer("pointermove", root, 100, 460),
        "translate-y=50.0",
    );
    let on = t.window("b").phone.as_ref().expect("on a phone");
    assert_eq!(on.held, Some(50.0));
    has_no(&t.pointer("pointerup", root, 100, 460), "!close");
    assert_eq!(t.window("b").shift.y, 0.0);

    // Far enough. As the app doesn't close it, it comes back.
    has(
        &drag(&mut t, grip, root, (100, 410), (100, 700)),
        "!close 0 app:b",
    );
    assert!(t.window("b").shift.y > 400.0);
    t.later(800);
    assert_eq!(t.window("b").shift.y, 0.0);

    // One that can't be closed only gives way a bit.
    t.open("b", &format!("{props} closable=false"));
    let out = drag(&mut t, "app_-b-content", root, (100, 500), (100, 800));
    has_no(&out, "!close");
    // Such as a question without a button to cancel.
    t.send("-app-window app:b");
    t.open(
        "q",
        "width=260 height=150 parent=a sheet modal heading fixed closable=false",
    );
    let out = drag(&mut t, "app_-q-grip", "app_-q-root", (100, 700), (100, 840));
    has_no(&out, "!close");
}

#[test]
fn a_list_at_its_top_pulls_its_sheet() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    t.open("b", "width=390 height=600 parent=a sheet");
    let scroll = |t: &mut Test, part: &str, phase: &str, by: i32| {
        t.send(&format!(
            "!scroll 0 app_-b-{part} delta-y={by} phase={phase} client-x=9 client-y=400 seat=c:s"
        ))
    };
    has(&scroll(&mut t, "content", "move", -10), "handled=false");
    let out = scroll(&mut t, "content", "move", 30);
    has(&out, "handled=true");
    has(&out, "scroll capture");
    assert_eq!(t.window("b").shift.y, 30.0);
    scroll(&mut t, "root", "move", 300);
    has(&scroll(&mut t, "root", "end", 0), "!close");
}

#[test]
fn sheets_with_half_the_height() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.open(
        "b",
        "width=390 height=300 parent=a sheet detents=\"medium large\"",
    );
    let lower = |t: &Test| t.window("b").phone.as_ref().expect("a phone").place.lower;
    let half = lower(&t);
    assert!(half > 300.0);
    let (grip, root) = ("app_-b-grip", "app_-b-root");
    has_no(&drag(&mut t, grip, root, (100, 430), (100, 100)), "!close");
    assert_eq!(lower(&t), 0.0);
    // Down again, and then away
    has_no(&drag(&mut t, grip, root, (100, 60), (100, 360)), "!close");
    assert_eq!(lower(&t), half);
    has(&drag(&mut t, grip, root, (100, 430), (100, 800)), "!close");
}

#[test]
fn questions_belong_to_what_one_sees_of_an_app() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.open("q", "width=260 height=150 heading fixed buttons=close");
    assert!(t.window("q").phone.as_ref().is_some_and(|on| on.is_sheet()));
    assert_eq!(current(&t).as_deref(), Some("app:a"));
    // Something else without a parent is a window of its own.
    t.open("about", "width=300 height=200 fixed");
    assert_eq!(current(&t).as_deref(), Some("app:about"));
}

#[test]
fn pages_that_stay_where_they_are_behind_a_sheet() {
    let sheet = "width=300 height=600 parent=a sheet modal";
    for (look, is_still) in [("", false), (" sheet-backdrop=still", true)] {
        let mut t = phone();
        t.send(&format!("+appearance s:look device=phone{look}"));
        t.open("a", OVERLAY);
        t.open("s", sheet);
        t.later(1000);
        assert_eq!(t.window("a").shift.scale == 1.0, is_still);
        // It is darker either way.
        assert_eq!(t.0.covered_part("app:a").0, 1.0);
    }
}

#[test]
fn questions_in_the_middle_of_the_screen() {
    let mut t = phone();
    t.send("+appearance s:look device=phone sheet-look=box");
    t.open("a", OVERLAY);
    let out = t.open(
        "q",
        "width=260 height=150 parent=a sheet modal heading fixed",
    );
    has(&out, "rounded-window skin-sheet");
    has(&out, "enter=\"opacity-0 scale-95\"");
    has_no(&out, "app_-q-grip");
    let place = t.window("q").phone.as_ref().unwrap().place;
    let middle = place.frame.center();
    assert_eq!((place.frame.size.w, place.frame.size.h), (260.0, 150.0));
    assert!((middle.x - 195.0).abs() < 1.0 && (300.0..500.0).contains(&middle.y));
    // What is behind it is darker, but as large as before.
    t.later(1000);
    let behind = t.window("a");
    assert_eq!(behind.shift.scale, 1.0);
    assert_eq!(t.0.covered_part("app:a").0, 1.0);
    // Larger things still come from below.
    t.send("-app-window app:q");
    let out = t.open("s", "width=300 height=400 parent=a sheet modal");
    has(&out, "app_-s-grip");
}

#[test]
fn going_home_and_back() {
    let mut t = phone();
    assert_eq!(view(&t), View::Home);
    t.send(
        "+application apps:org_a name=A app-id=org.a
         +dock-place l:home-place-1 app=apps:org_a x=20 y=100 width=60 height=60",
    );
    t.send(".opens windows:manager app=apps:org_a from=\"20 100 60 60\"");
    let props = format!("{OVERLAY} app-id=org.a");
    let out = t.open("a", &props);
    // It grows out of its icon.
    has(&out, "opacity=0");
    has(&out, "translate-x=-145.0");
    assert_eq!(view(&t), View::Page);
    has(&t.later(100), "translate-x=0.0");

    let out = t.send(".go-home windows:manager seat=c:s");
    has(&out, "+window-manager manager home");
    has(&out, ".focus screen seat=c:s");
    assert_eq!(t.window("a").shift.x, -145.0);
    assert_eq!(t.window("a").shift.opacity, 0.0);
    assert!(!t.window("a").active);
    t.later(1200);
    assert!(t.window("a").is_gone);

    has(&t.send(".activate app:a"), "!activate");
    assert_eq!((view(&t), t.window("a").is_gone), (View::Page, false));
    // An app that ends leaves the home screen.
    t.send("-app-window app:a");
    assert_eq!((view(&t), current(&t)), (View::Home, None));
}

#[test]
fn all_windows_as_cards() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    t.open("b", OVERLAY);
    t.later(1000);
    assert_eq!(current(&t).as_deref(), Some("app:b"));
    // Up, and stop
    t.pointer("pointerdown", BAR, 195, 834);
    t.pointer("pointermove", BAR, 195, 814);
    t.pointer("pointermove", BAR, 195, 514);
    let shift = t.window("b").shift;
    assert!(shift.is_direct && shift.scale < 0.8 && shift.scale > 0.6);
    assert!(!t.window("a").is_gone && t.window("a").shift.x < -200.0);
    let out = t.pointer("pointerup", BAR, 195, 514);
    has(&out, "+view phone-cards");
    has(&out, "overview");
    assert_eq!(view(&t), View::Cards);
    t.later(1000);
    assert_eq!(t.window("b").shift.scale, 0.72);

    // Pushed up, it is closed.
    let out = drag(&mut t, "phone-cards", "phone-cards", (195, 500), (195, 100));
    has(&out, "!close 0 app:b");
    t.send("-app-window app:b");
    assert_eq!((view(&t), current(&t)), (View::Cards, Some("app:a".into())));
    t.later(2000);
    t.pointer("pointerdown", "phone-cards", 195, 400);
    let out = t.pointer("pointerup", "phone-cards", 195, 400);
    has(&out, "!activate");
    has(&out, "-view phone-cards");
    assert_eq!(view(&t), View::Page);
}

#[test]
fn a_touchpad_moves_the_cards() {
    let mut t = phone();
    for name in ["a", "b", "c"] {
        t.open(name, OVERLAY);
        t.later(1000);
    }
    t.send(".show-windows windows:manager seat=c:s");
    assert_eq!(view(&t), View::Cards);
    t.later(2000);
    let scroll = |t: &mut Test, more: &str| {
        t.send(&format!(
            "!scroll 0 phone-cards client-x=195 client-y=450 seat=c:s {more}"
        ))
    };
    // It goes where the fingers go.
    scroll(&mut t, "phase=move");
    scroll(&mut t, "delta-x=10 phase=move");
    scroll(&mut t, "delta-x=200 phase=move");
    let shift = t.window("c").shift;
    assert!(
        shift.is_direct && (shift.x - 200.0).abs() < 1.0,
        "{shift:?}"
    );
    std::thread::sleep(std::time::Duration::from_millis(100));
    scroll(&mut t, "phase=end");
    assert_eq!(current(&t).as_deref(), Some("app:b"));
    // Our spring does that already.
    scroll(&mut t, "delta-x=500 phase=momentum");
    scroll(&mut t, "phase=end");
    assert_eq!(current(&t).as_deref(), Some("app:b"));
    t.later(1000);
    // Fingers that only rest press nothing.
    scroll(&mut t, "phase=move");
    scroll(&mut t, "phase=end");
    assert_eq!(view(&t), View::Cards);

    // Up closes the one that the pointer is on.
    scroll(&mut t, "delta-y=-20 phase=move");
    scroll(&mut t, "delta-y=-300 phase=move");
    has(&scroll(&mut t, "phase=end"), "!close 0 app:b");

    // A wheel goes from one to the next.
    scroll(&mut t, "delta-y=20");
    assert_eq!(current(&t).as_deref(), Some("app:a"));
    assert_eq!(view(&t), View::Cards);
}

#[test]
fn sideways_to_the_app_before() {
    let mut t = phone();
    for name in ["a", "b", "c"] {
        t.open(name, OVERLAY);
        t.later(1000);
    }
    let right = ((100, 834), (320, 834));
    let left = ((320, 834), (100, 834));
    drag(&mut t, BAR, BAR, right.0, right.1);
    assert_eq!(current(&t).as_deref(), Some("app:b"));
    t.later(1000);
    drag(&mut t, BAR, BAR, right.0, right.1);
    assert_eq!(current(&t).as_deref(), Some("app:a"));
    assert!(t.window("a").active);
    t.later(1000);
    // There is none before that, and the others are where they were.
    drag(&mut t, BAR, BAR, right.0, right.1);
    assert_eq!(current(&t).as_deref(), Some("app:a"));
    t.later(1000);
    drag(&mut t, BAR, BAR, left.0, left.1);
    assert_eq!(current(&t).as_deref(), Some("app:b"));
    // Whoever uses one begins anew.
    t.later(1000);
    t.pointer("pointerdown", "app_-b-root", 100, 400);
    drag(&mut t, BAR, BAR, right.0, right.1);
    assert_eq!(current(&t).as_deref(), Some("app:c"));
}

#[test]
fn a_finger_catches_what_moves() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.later(1000);
    t.send(".go-home windows:manager");
    t.pointer("pointerdown", BAR, 195, 834);
    t.pointer("pointermove", BAR, 195, 820);
    // It has hardly begun to move.
    let shift = t.window("a").shift;
    assert!(shift.is_direct && shift.opacity == 1.0 && shift.scale > 0.6);
    t.pointer("pointerup", BAR, 195, 820);
    assert_eq!(view(&t), View::Page);
    assert!(t.window("a").active);
}

#[test]
fn nothing_of_a_desktop_is_on_a_phone() {
    let mut t = phone();
    t.send("!change 0 corner-top-left value=windows");
    t.open("a", OVERLAY);
    for message in [".maximize", ".zoom", ".move", ".tile"] {
        t.send(&format!("{message} app:a to=left"));
        assert_eq!(t.window("a").mode, Mode::Floating, "{message}");
        assert!(!t.window("a").is_grabbed);
    }
    t.send(".next-space windows:manager");
    assert_eq!(t.0.spaces.list.len(), 1);
    has(&t.send("+appearance s:look"), "+view hot-top-left");
    has(
        &t.send("+appearance s:look device=phone"),
        "-view hot-top-left",
    );
}

#[test]
fn an_app_ends_while_someone_presses_its_card() {
    let mut t = phone();
    t.open("a", OVERLAY);
    t.open("b", OVERLAY);
    t.pointer("pointerdown", BAR, 195, 834);
    t.pointer("pointermove", BAR, 195, 814);
    t.pointer("pointermove", BAR, 195, 514);
    t.pointer("pointerup", BAR, 195, 514);
    assert_eq!(view(&t), View::Cards);
    t.later(1000);
    t.pointer("pointerdown", "phone-cards", 195, 400);
    t.send("-app-window app:b");
    t.pointer("pointerup", "phone-cards", 195, 400);
    assert!(t.0.windows.contains_key("app:a"));
}

#[test]
fn questions_about_no_window_are_in_front_of_everything() {
    let mut t = phone();
    let ask = "?expand 99 controls:ask kind=app-window width=300 height=200 title=Sure heading fixed over";
    // One sees the home screen behind it.
    let out = t.send(ask);
    has(&out, "+view phone-shade");
    assert_eq!(t.0.stages[0].view, View::Home);
    has(&out, "enter=\"opacity-0 scale-95\"");
    let on = |t: &Test| t.0.windows["controls:ask"].phone.clone().unwrap();
    assert!(on(&t).place.is_middle && on(&t).place.frame.size.h == 200.0);
    assert!(t.0.stages[0].pages.is_empty());

    t.open("a", "width=600 height=400");
    assert!(t.0.shows_page("app:a"));
    t.send(".activate controls:ask");
    assert!(t.0.shows_page("app:a") && t.0.windows["controls:ask"].active);
    let out = t.send("-app-window controls:ask");
    has(&out, "-view phone-shade");
    assert!(t.0.shows_page("app:a") && t.window("a").active);
}
