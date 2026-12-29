use super::*;
use crate::cards::View;
use crate::phone::Kind;

/// A phone that is connected to a monitor, which is the main screen
const MONITOR: &str = "+screen c:dp-1 name=Monitor x=0 y=0 width=1000 height=800 scale=1 main \
                       +screen c:dsi-1 name=Phone x=3000 y=0 width=390 height=844 scale=1 device=phone";
/// The same with the phone as the main one
const PHONE: &str = "+screen c:dsi-1 name=Phone x=0 y=0 width=390 height=844 scale=1 device=phone main \
                     +screen c:dp-1 name=Monitor x=2000 y=0 width=1000 height=800 scale=1";

/// One that knows about what covers its content
const OVERLAY: &str = "width=600 height=400 decorations=overlay";

fn both(screens: &str) -> Test {
    let mut t = Test::new();
    t.send(screens);
    t
}

/// Someone opens it on this screen.
fn open_on(t: &mut Test, screen: &str, name: &str, props: &str) -> String {
    t.send(&format!(
        ".opens windows:manager app=apps:x client=app screen=c:{screen}"
    ));
    t.open(name, props)
}

fn is_on_phone(t: &Test, name: &str) -> bool {
    t.window(name).phone.is_some()
}

fn front(t: &Test, screen: &str) -> Option<String> {
    let mut displays = t.0.displays.iter();
    t.0.front_on(displays.find(|d| d.key == screen).unwrap())
}

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn a_window_is_what_its_screen_is() {
    let mut t = Test::new();
    let out = t.send(MONITOR);
    has(&out, "+view phone-home ");
    has(&out, "screen=c:dsi-1");
    let out = open_on(&mut t, "dp-1", "a", "width=400 height=300 x=100 y=136");
    has(&out, "+view app_-a-bar");
    has_no(&out, "device=");
    has(&out, "screen=c:dp-1 front");
    let out = open_on(&mut t, "dsi-1", "b", OVERLAY);
    has(
        &out,
        "max-width=390 max-height=844 x=3000 y=0 radius=0 mode=maximized",
    );
    has(&out, "device=phone width=390 height=844");
    has(&out, "screen=c:dsi-1 device=phone front");
    assert!(!is_on_phone(&t, "a") && is_on_phone(&t, "b"));
    // Its dialogs are there, too.
    t.open("c", "width=300 height=200 parent=b");
    let on = t.window("c").phone.as_ref().unwrap();
    assert_eq!(on.place.kind, Kind::Sheet);
    // One sees both windows.
    t.later(1000);
    assert!(!t.window("a").is_gone && !t.window("b").is_gone);
    // What is on the desktop goes on as before.
    t.send(".maximize app:a");
    assert_eq!(t.window("a").mode, Mode::Maximized);
    assert!(t.window("b").active || t.window("c").active);
}

#[test]
fn the_main_screen_can_be_the_phone() {
    let mut t = both(PHONE);
    let out = open_on(&mut t, "dp-1", "a", "width=400 height=300 x=2100 y=136");
    has(&out, "+view app_-a-bar");
    // What is at the top level would belong to the main screen otherwise.
    has(&out, "device=desktop");
    assert_eq!(t.at("a"), (2100.0, 100.0));
    let out = open_on(&mut t, "dsi-1", "b", OVERLAY);
    has(&out, "x=0 y=0 radius=0 mode=maximized");
    // The status bar and the keyboard are only on their screen.
    t.send("+reserve panel:space screen=c:dsi-1 top=44 safe");
    let out = t.send("+reserve keys:space screen=c:dsi-1 bottom=273 keyboard");
    has(&out, "safe-area=\"44 0 273 0\"");
    let out = t.send(".maximize app:a");
    has(&out, "width=1000 height=764 x=2000 y=36 ");
}

#[test]
fn handing_over_and_back() {
    for (screens, x) in [(MONITOR, 0), (PHONE, 2000)] {
        let mut t = both(screens);
        let props = format!("width=400 height=300 x={} y=136", x + 100);
        open_on(&mut t, "dp-1", "a", &props);
        t.open("b", "width=300 height=200 parent=a sheet");
        let at = (f64::from(x) + 100.0, 100.0);
        assert_eq!(t.at("a"), at);
        // It fades before it is there.
        t.send(".to-screen app:a to=c:dsi-1 seat=c:s");
        assert_eq!(t.window("a").shift.opacity, 0.0);
        assert!(!is_on_phone(&t, "a"));
        let out = t.later(300);
        has(&out, "-view app_-a-bar");
        has(&out, "device=phone width=390 height=780");
        // Its sheet had the focus.
        has(&out, "app:b seat=c:s");
        assert!(is_on_phone(&t, "a") && is_on_phone(&t, "b"));
        assert_eq!(t.0.stages[0].current.as_deref(), Some("app:a"));
        t.open("a", "width=390 height=780 x=0 y=44");

        t.send(".to-screen app:b to=c:dp-1");
        assert_eq!(t.0.stages[0].view, View::Home);
        let out = t.later(300);
        has(&out, "+view app_-a-bar");
        has(&out, &format!("width=400 height=300 x={} y=136", x + 100));
        assert_eq!(t.at("a"), at);
        assert_eq!(t.window("a").size, Size { w: 400.0, h: 300.0 });
        assert!(!is_on_phone(&t, "a") && t.window("b").is_sheet());
        t.later(1000);
        assert_eq!(t.window("a").shift.opacity, 1.0);
    }
}

#[test]
fn modes_come_back() {
    let mut t = both(MONITOR);
    t.open("a", "width=400 height=300 x=100 y=136");
    t.open("b", "width=300 height=200 x=200 y=236");
    for mode in ["maximize", "fullscreen"] {
        t.send(&format!(".{mode} app:a"));
        let before = t.window("a").mode;
        t.send(".to-screen app:a to=c:dsi-1");
        t.later(300);
        assert!(is_on_phone(&t, "a") && !is_on_phone(&t, "b"));
        // One sees the desktop that it was in front of.
        assert_eq!(front(&t, "dp-1").as_deref(), Some("app:b"));
        t.send(".to-screen app:a to=c:dp-1");
        t.later(300);
        assert_eq!(t.window("a").mode, before);
        assert_eq!(front(&t, "dp-1").as_deref(), Some("app:a"));
        let is_full = t.0.spaces.is_full(t.window("a").space);
        assert_eq!(is_full, mode == "fullscreen");
        t.later(1000);
    }
    t.send(".unfullscreen app:a");
    t.send(".unmaximize app:a");
    assert_eq!(t.at("a"), (100.0, 100.0));
}

#[test]
fn unplugging_and_plugging_in() {
    let mut t = both(PHONE);
    open_on(&mut t, "dp-1", "a", "width=400 height=300 x=2100 y=136");
    open_on(&mut t, "dsi-1", "b", OVERLAY);
    let (_, monitor) = PHONE.split_once(" main ").unwrap();
    t.send("-screen c:dp-1");
    assert!(is_on_phone(&t, "a") && is_on_phone(&t, "b"));
    let out = t.send(monitor);
    has(&out, "+view app_-a-bar");
    assert!(!is_on_phone(&t, "a") && is_on_phone(&t, "b"));
    assert_eq!(t.at("a"), (2100.0, 100.0));
    assert_eq!(t.window("a").size, Size { w: 400.0, h: 300.0 });

    // The phone goes away.
    let mut t = both(MONITOR);
    open_on(&mut t, "dsi-1", "b", OVERLAY);
    let out = t.send("-screen c:dsi-1");
    has(&out, "-view phone-home");
    assert!(!is_on_phone(&t, "b") && t.0.stages.is_empty());
    assert_eq!(t.0.display(t.window("b").space).key, "dp-1");
    t.send(MONITOR);
    assert!(is_on_phone(&t, "b"));
    // One that someone has handed over meanwhile stays.
    let mut t = both(PHONE);
    open_on(&mut t, "dp-1", "a", "width=400 height=300 x=2100 y=136");
    t.send(".to-screen app:a to=c:dsi-1");
    t.later(300);
    t.send("-screen c:dp-1");
    t.send(monitor);
    assert!(is_on_phone(&t, "a"));
}

#[test]
fn a_screen_becomes_something_else() {
    let mut t = both(MONITOR);
    open_on(&mut t, "dsi-1", "b", "width=300 height=200");
    let out = t.send("@screen c:dsi-1 ~device");
    has(&out, "-view phone-home");
    has(&out, "+view app_-b-bar");
    assert!(!is_on_phone(&t, "b"));
    // Nobody has made something of its own for watches yet.
    let out = t.send("@screen c:dsi-1 device=watch");
    has(&out, "device=watch");
    assert!(is_on_phone(&t, "b"));
    t.send("@screen c:dsi-1 device=tablet");
    assert!(!is_on_phone(&t, "b"));
}

#[test]
fn nothing_is_dragged_onto_a_phone() {
    let mut t = both(MONITOR);
    t.open("a", "width=300 height=200 x=500 y=236");
    t.pointer("pointerdown", "app_-a-bar", 550, 210);
    t.pointer("pointermove", "app_-a-root", 560, 210);
    t.pointer("pointermove", "app_-a-root", 3100, 210);
    t.pointer("pointerup", "app_-a-root", 3100, 210);
    assert_eq!(t.0.display(t.window("a").space).key, "dp-1");
    assert!(!is_on_phone(&t, "a"));
    // There is nothing next to it either.
    t.send(".to-screen app:a to=next");
    t.later(300);
    assert!(!is_on_phone(&t, "a"));
    // Nor is it in a space that one can get to.
    let phone = t.0.spaces.shown_on("dsi-1");
    t.send(&format!(".to-space app:a to={phone}"));
    assert!(!is_on_phone(&t, "a"));
}

#[test]
fn the_switcher_has_the_window_of_the_phone_last() {
    let mut t = both(PHONE);
    open_on(&mut t, "dsi-1", "b", OVERLAY);
    open_on(&mut t, "dp-1", "a", "width=400 height=300 title=A");
    let (next, release) = (
        "!activate 0 windows:switch-next seat=c:s",
        "!release 0 windows:switch-next seat=c:s",
    );
    t.send(next);
    let out = t.later(200);
    has(&out, "+view switcher ");
    has(&out, "screen=c:dp-1");
    assert_eq!(out.matches("sf:iphone").count(), 1, "{out}");
    t.send(release);
    t.later(300);
    assert!(!is_on_phone(&t, "b") && t.window("b").active);
    // Now there is none.
    t.send(next);
    has_no(&t.later(200), "sf:iphone");
}

#[test]
fn the_cards_have_the_window_of_the_desktop() {
    let mut t = both(MONITOR);
    let show = ".show-windows windows:manager screen=c:dsi-1 seat=c:s";
    // Nothing is there.
    t.send(show);
    assert_eq!(t.0.stages[0].view, View::Home);
    t.open("a", "width=400 height=300 title=Letter");
    let out = t.send(show);
    assert_eq!(t.0.stages[0].view, View::Cards);
    has(&out, "+view phone-other ");
    has(&out, "$view(app_-a-root)");
    has(&out, "sf:display");
    has(&out, "content=Letter");
    // It still has the focus.
    assert!(t.window("a").active);
    // One that can't be moved has no card.
    let out = t.open("c", "width=400 height=300 decorations=none");
    has(&out, "-view phone-cards");
    assert_eq!(t.0.stages[0].view, View::Home);
    t.send("-app-window app:c");
    has(&t.send(show), "+view phone-other");
    t.send("!click 0 phone-other seat=c:s");
    t.later(300);
    assert!(is_on_phone(&t, "a") && t.window("a").active);
    assert_eq!(t.0.stages[0].view, View::Page);
}

#[test]
fn who_is_in_front() {
    let mut t = both(MONITOR);
    assert_eq!(front(&t, "dp-1"), None);
    open_on(&mut t, "dp-1", "a", "width=400 height=300");
    open_on(&mut t, "dp-1", "d", "width=200 height=100 parent=a");
    open_on(&mut t, "dsi-1", "b", OVERLAY);
    assert_eq!(front(&t, "dp-1").as_deref(), Some("app:a"));
    assert_eq!(front(&t, "dsi-1").as_deref(), Some("app:b"));
    t.send(".go-home windows:manager");
    assert_eq!(front(&t, "dsi-1"), None);
    // The home screen of one doesn't take the focus from the other.
    t.send(".activate app:d");
    t.send(".go-home windows:manager screen=c:dsi-1 seat=c:s");
    assert!(t.window("d").active);
    t.send(".minimize app:a");
    assert_eq!(front(&t, "dp-1"), None);
}

#[test]
fn new_windows_are_where_someone_asks_for_them() {
    let mut t = both(MONITOR);
    // By where the icon is, if nobody says the screen
    t.send(".opens windows:manager app=apps:x client=app from=\"3100 100 60 60\"");
    t.open("a", OVERLAY);
    assert!(is_on_phone(&t, "a"));
    // The next one of an app is with the one that people use.
    t.open("b", OVERLAY);
    assert!(is_on_phone(&t, "b"));
    // Someone uses the desktop, and another app.
    t.send("!pointerdown 5 panel:bar tap client-x=200 client-y=10 seat=c:s");
    t.send("?expand 90 other:c kind=app-window width=300 height=200");
    assert!(t.0.windows["other:c"].phone.is_none());
}

#[test]
fn slow_apps_open_where_they_were_launched() {
    let slow = |t: &mut Test, name: &str| {
        // Someone goes on using the desktop.
        t.later(60_000);
        t.0.opened.clear();
        t.send("!pointerdown 5 panel:bar tap client-x=200 client-y=10 seat=c:s");
        t.send(&format!(
            "?expand 90 app-slow:{name} kind=app-window width=300 height=200"
        ));
        t.0.windows[&format!("app-slow:{name}")].phone.is_some()
    };
    let launch = ".opens windows:manager app=apps:slow screen=c:dsi-1";
    let mut t = both(MONITOR);
    t.send("+application apps:slow name=Slow");
    t.send(launch);
    t.send("@application apps:slow starting");
    t.send("@application apps:slow ~starting running");
    t.open("other", "width=300 height=200");
    assert!(!is_on_phone(&t, "other"));
    assert!(slow(&mut t, "a"));
    // That counts once, and the last one counts.
    t.send("-app-window app-slow:a");
    assert!(!slow(&mut t, "b"));
    t.send("-app-window app-slow:b");
    t.send(launch);
    t.send(&launch.replace("dsi-1", "dp-1"));
    assert!(!slow(&mut t, "c"));
    t.send("-app-window app-slow:c");
    // It has ended without showing anything.
    t.send(launch);
    t.send("@application apps:slow ~running");
    assert!(t.0.asked.is_empty());
    // With a token, others can open meanwhile, and what has started it can end.
    t.send(&format!("{launch} token=a1"));
    t.send("@application apps:slow starting");
    t.send("@application apps:slow ~starting");
    assert!(!slow(&mut t, "d"));
    t.send("?expand 91 app-slow:e kind=app-window width=300 height=200 token=a1");
    assert!(t.0.windows["app-slow:e"].phone.is_some() && t.0.asked.is_empty());
    // Its screen is gone.
    t.send(launch);
    t.send("-screen c:dsi-1");
    assert!(t.0.asked.is_empty());
}

#[test]
fn web_fills_its_own_screen_and_centers_dialogs() {
    let mut t = Test::new();
    let out = t.send(&MONITOR.replace("device=phone", "device=web"));
    has_no(&out, "+view phone-home ");
    let out = open_on(&mut t, "dp-1", "a", "width=400 height=300");
    has(&out, "+view app_-a-bar");
    let out = open_on(&mut t, "dsi-1", "b", "width=280 height=200");
    has(&out, "device=web width=390 height=844");
    has_no(&out, "app_-b-row");
    t.open("c", "width=300 height=200 parent=b sheet modal fixed");
    let place = &t.window("c").phone.as_ref().unwrap().place;
    assert_eq!(place.kind, Kind::Sheet);
    assert_eq!(place.frame.at.x, 3045.0);
    assert_eq!(place.frame.at.y, 322.0);
}
