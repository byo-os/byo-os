use super::*;
use crate::controls::Covered;

fn alone() -> Test {
    let output = Output::default();
    let mut test = Test(Daemon::new(output.clone()), output, 0);
    test.0.begin_alone().unwrap();
    test.1.0.take();
    test
}

/// The compositor has made a real window of this size, whose content begins at `x` on the plane.
fn shown(t: &mut Test, name: &str, (x, w, h): (i32, i32, i32), rest: &str) -> String {
    let of = format!("of=windows:app_-{name}-native window");
    t.send(&format!(
        "+screen c:window-{name} {of} name=x x={x} y=0 width={w} height={h} scale=1 {rest}"
    ))
}

fn resize(t: &mut Test, name: &str, w: i32, h: i32, state: &str) -> String {
    t.send(&format!(
        "!resize 4 windows:app_-{name}-native width={w} height={h} state={state}"
    ))
}

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

/// The platform has a menu bar
const MENU_BAR: &str = "+native-widgets c:widgets types=menu-bar";

/// One without that row, so sizes are those of the content
fn plain() -> Test {
    let mut t = alone();
    t.send(MENU_BAR);
    t
}

#[test]
fn a_window_of_the_system_instead_of_a_frame() {
    let mut t = plain();
    let out = t.open(
        "a",
        "title=Notes app-id=org.byo.Notes width=400 height=300 min-width=200 min-height=150",
    );
    has(&out, "+native-window app_-a-native title=Notes");
    has(&out, "app-id=org.byo.Notes width=400 height=300");
    has(&out, "min-width=200 min-height=150");
    has(&out, "+view app_-a-content");
    has(&out, "!activate 0 app:a");
    for part in ["app_-a-bar", "-buttons", "-state", "resizable", "parent="] {
        has_no(&out, part);
    }
    // Only what is different
    let out = t.open("a", "title=Other width=400 height=300 fixed");
    has(&out, "title=Other");
    has(&out, "resizable=false");
    assert!(t.window("a").active);
}

#[test]
fn people_change_the_size() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    shown(&mut t, "a", (0, 400, 300), "main");
    has_no(&resize(&mut t, "a", 400, 300, "normal"), "!configure");
    let out = resize(&mut t, "a", 500, 350, "normal");
    has(&out, "!ack resize 4 handled=true");
    has(&out, "width=500 height=350");
    has(&out, "mode=floating");
    // The answer of the app isn't a wish of its own.
    has_no(&t.open("a", "width=500 height=350"), "width=500");
    // Later, it is the size that everything else is compared with.
    has(
        &t.later(1000),
        "@native-window app_-a-native width=500 height=350",
    );
    let out = t.open("a", "width=400 height=300");
    has(&out, "+native-window app_-a-native");
    has(&out, "width=400 height=300");
}

#[test]
fn what_a_window_fills() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    has(&t.send(".fullscreen app:a"), ".fullscreen app_-a-native");
    assert_eq!(t.window("a").mode, Mode::Floating);
    let out = resize(&mut t, "a", 1000, 800, "fullscreen");
    has(&out, "mode=fullscreen");
    has(&out, "width=1000 height=800");
    has(&t.send(".unfullscreen app:a"), ".restore app_-a-native");
    // It isn't the size that it wants from now on.
    has_no(&t.later(1000), "@native-window");
    has(
        &resize(&mut t, "a", 400, 300, "normal"),
        "width=400 height=300",
    );

    has(&t.send(".toggle-maximize app:a"), ".maximize app_-a-native");
    // Only the compositor says that it is so.
    assert_eq!(t.window("a").mode, Mode::Floating);
    let out = resize(&mut t, "a", 1000, 760, "maximized");
    has(&out, "width=1000 height=760");
    has(&out, "mode=maximized");
    has(&t.send(".toggle-maximize app:a"), ".restore app_-a-native");
    has(&t.send(".minimize app:a"), ".minimize app_-a-native");
    has(&t.send(".move app:a"), ".move app_-a-native");
    has(
        &t.send(".resize app:a edges=top-left"),
        ".resize app_-a-native edge=top-left",
    );
    for message in [".tile app:a to=left", ".to-space app:a to=next"] {
        has_no(&t.send(message), "app_-a");
    }
}

#[test]
fn minimized_windows_stay_what_they_are() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    resize(&mut t, "a", 1000, 760, "maximized");
    t.open("a", "width=1000 height=760");
    let out = resize(&mut t, "a", 160, 30, "minimized");
    has(&out, "mode=maximized");
    has(&out, " minimized");
    has_no(&out, "width=160");
    has_no(&resize(&mut t, "a", 160, 30, "minimized"), "!configure");
    let out = resize(&mut t, "a", 1000, 760, "maximized");
    has(&out, "mode=maximized");
    has_no(&out, "minimized");
}

#[test]
fn what_the_platform_covers() {
    let mut t = plain();
    let out = t.open("a", "width=400 height=300 decorations=overlay");
    // Nobody has said anything yet.
    has(&out, "safe-area=\"0 0 0 0\"");
    let safe = "normal safe-area=\"28 0 0 0\" safe-corners=\"70 0 0 0\"";
    let out = resize(&mut t, "a", 400, 300, safe);
    let both = "safe-area=\"28 0 0 0\" safe-corners=\"70 0 0 0\"";
    has(&out, &format!("@view app_-a-content {both}"));
    has(&out, &format!("mode=floating {both}"));
    has_no(&resize(&mut t, "a", 400, 300, safe), "safe-area");
    // It is still there if the app changes something.
    has(
        &t.open("a", "title=b width=400 height=300 decorations=overlay"),
        both,
    );
    has(
        &resize(&mut t, "a", 1000, 800, "fullscreen"),
        "safe-area=\"0 0 0 0\" safe-corners=\"0 0 0 0\"",
    );

    // Others only hear of it if there is something.
    let mut t = plain();
    has_no(&t.open("a", "width=400 height=300"), "safe-");
    has_no(&resize(&mut t, "a", 500, 300, "normal"), "safe-");
    let out = resize(&mut t, "a", 500, 300, "normal safe-area=\"0 0 20 0\"");
    has(&out, "@view app_-a-content safe-area=\"0 0 20 0\"");
    let out = resize(&mut t, "a", 500, 300, "normal");
    has(&out, "@view app_-a-content ~safe-area ~safe-corners");
}

#[test]
fn what_covers_a_phone() {
    let mut t = plain();
    t.send("+appearance s:look device=phone");
    t.open("a", "width=400 height=300 decorations=overlay");
    t.send(
        "+screen c:window-native of=windows:native window name=x x=0 y=0 width=390 height=844 scale=1 main device=phone",
    );
    let out = t
        .send("!resize 0 windows:native width=390 height=844 state=normal safe-area=\"47 0 34 0\"");
    has(&out, "safe-area=\"47 0 34 0\"");
}

#[test]
fn the_system_closes_and_uses_windows() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    t.open("b", "width=400 height=300");
    assert!(t.window("b").active);
    has(&t.send("!close 0 windows:app_-a-native"), "!close 0 app:a");
    t.send("!blur 0 windows:app_-b-native");
    assert!(!t.window("b").active);
    has(
        &t.send("!focus 0 windows:app_-a-native"),
        "!activate 2 app:a",
    );
    assert!(t.window("a").active);
    // That of the one before may only come now.
    t.send("!blur 1 windows:app_-b-native");
    assert!(t.window("a").active);
    // It is behind others.
    has(&t.send(".activate app:b"), ".raise app_-b-native");
    // The system says who is next.
    has_no(&t.send("-app-window app:b"), "!activate");
}

#[test]
fn sheets_are_in_their_window() {
    let mut t = plain();
    t.open("a", "width=600 height=400");
    shown(&mut t, "a", (2000, 600, 400), "main");
    assert_eq!(t.at("a"), (2000.0, 0.0));
    let out = t.open("s", "width=300 height=200 parent=a sheet modal");
    has_no(&out, "+native-window");
    has(&out, "+view app_-s-wrap");
    assert_eq!(t.at("s").0, 2150.0);
    // With its window, its sheets are gone, too.
    has(&t.send("-app-window app:a"), " app:s");
}

#[test]
fn dialogs_are_windows_if_the_theme_wants_that() {
    let mut t = alone();
    t.send("+appearance s:look sheet-look=window");
    t.open("a", "width=600 height=400");
    let out = t.open("s", "width=300 height=200 parent=a sheet modal");
    has(&out, "+native-window app_-s-native");
    has(&out, "parent=windows:app_-a-native modal");
}

#[test]
fn windows_wait_for_the_boxes_in_them() {
    let mut t = alone();
    t.send("+appearance s:look sheet-look=box");
    t.open("a", "width=600 height=400");
    let out = t.open("s", "width=300 height=200 parent=a sheet modal");
    has(&out, "@native-window app_-a-native waiting");
    let scrim = out.lines().find(|l| l.contains("app_-a-scrim")).unwrap();
    assert!(!scrim.contains("rounded"), "{scrim}");
    assert!(!out.contains("app_-s-native"));
    let out = t.send("-app-window app:s");
    has(&out, "@native-window app_-a-native for=app:a ~waiting");
}

#[test]
fn dialogs_that_are_windows_are_as_high_as_their_content() {
    let mut t = alone();
    t.send("+appearance s:look sheet-look=window");
    t.open("a", "width=600 height=400");
    let out = t.open("s", "width=300 fit-height parent=a sheet modal");
    has(&out, "events=fit");
    has(&out, "resizable=false");
    let out = t.send("!fit 0 app_-s-content width=300 height=220");
    has(&out, "@native-window app_-s-native");
    has(&out, "height=220");
}

#[test]
fn sheets_that_the_platform_has() {
    let mut t = alone();
    t.send("+native-widgets c:widgets types=\"menu-bar sheet\"");
    t.open("a", "width=600 height=400");
    let out = t.open("s", "width=300 height=200 parent=a sheet modal");
    has(&out, "+native-window app_-s-native");
    has(
        &out,
        "parent=windows:app_-a-native modal sheet minimizable=false",
    );
}

#[test]
fn each_window_has_a_screen() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    shown(&mut t, "a", (0, 400, 300), "main");
    t.open("b", "width=500 height=300");
    let out = shown(&mut t, "b", (3000, 500, 300), "");
    has(&out, "x=3000 y=0");
    assert_eq!((t.at("a"), t.at("b")), ((0.0, 0.0), (3000.0, 0.0)));
    assert_ne!(t.window("a").space, t.window("b").space);
    t.send("-screen c:window-b -app-window app:b");
    assert_eq!(t.at("a"), (0.0, 0.0));
    assert_eq!(t.0.displays.len(), 1);
}

#[test]
fn menus_are_below_the_title_bar() {
    let mut t = alone();
    let out = t.open("a", "width=400 height=300 decorations=overlay");
    let row = t.window("a").bar();
    assert!(row > 0.0);
    has(&out, &format!("width=400 height={}", 300.0 + row));
    has(&out, "+view app_-a-menus ");
    has_no(&out, "decorations=");
    // The app only knows about its content.
    let height = 350 + row as i32;
    let out = resize(&mut t, "a", 400, height, "normal");
    has(&out, &format!("height={}", f64::from(height) - row));
    // They aren't there in the full screen.
    let out = resize(&mut t, "a", 1000, 800, "fullscreen");
    has(&out, "-view app_-a-menus");
    has(&out, "width=1000 height=800");

    let mut t = plain();
    let out = t.open("a", "width=400 height=300 decorations=overlay");
    has(&out, "decorations=overlay");
    has_no(&out, "app_-a-menus");
    assert_eq!(t.window("a").covered(), Covered::default());
}

#[test]
fn a_button_of_the_platform_for_all_menus() {
    let mut t = alone();
    t.send("+native-widgets c:w types=\"window menu-button\"");
    t.send("+appearance settings:look menu-bar=window menu-bar-style=button");
    let out = t.open("a", "width=400 height=300 decorations=overlay");
    has(&out, "menu-button");
    has(&out, "decorations=overlay");
    has_no(&out, "app_-a-menus ");
    let press = "!menu 0 windows:app_-a-native x=350 y=6 width=34 height=34";
    let out = t.send(press);
    has(&out, "@view app_-a-menusbutton class=");
    has(&out, "+popup app-menu-more at=app_-a-menusbutton");
    // Once more closes it.
    has(&t.send(press), "-popup app-menu-more");
}

#[test]
fn toolbars_move_the_window() {
    let mut t = plain();
    t.open(
        "a",
        "width=400 height=300 decorations=overlay bar-height=44",
    );
    let out = t.pointer("pointerdown", "app_-a-content", 100, 10);
    has_no(&out, ".move");
    let out = t.pointer("pointermove", "app_-a-root", 130, 30);
    has(&out, ".move app_-a-native");
    assert!(!t.window("a").is_grabbed && t.0.drags.is_empty());
}

#[test]
fn a_phone_has_one_window() {
    let mut t = plain();
    t.send("+appearance s:look device=phone");
    let out = t.open("a", "title=One width=400 height=300");
    has(&out, "+native-window native");
    has_no(&out, "app_-a-native");
    has(&out, "title=One");
    let out = t.send(
        "+screen c:window-native of=windows:native window name=x x=0 y=0 width=390 height=844 scale=1 main device=phone",
    );
    has(&out, "device=phone");
    assert!(t.window("a").phone.is_some());
    // There is no home screen, and so no bar for it.
    has_no(&out, "phone-home");
    let out = t.open("b", "title=Two width=400 height=300");
    has_no(&out, "+native-window");
    has(&out, "title=Two");
    has(&t.send("!close 0 windows:native"), "app:b");
    has(&t.send(".minimize app:b"), ".minimize native");
    // The other one is behind it.
    has(&t.send("-app-window app:b"), "app:a");
    assert!(t.window("a").active);
    has(&t.send("-app-window app:a"), "-native-window native");
    has(
        &t.open("c", "width=400 height=300"),
        "+native-window native",
    );
}

#[test]
fn it_turns_out_to_be_a_phone() {
    let mut t = plain();
    has(&t.open("a", "width=400 height=300"), "app_-a-native");
    let out = shown(&mut t, "a", (0, 390, 844), "main device=phone");
    has(&out, "+native-window native");
    assert!(t.window("a").phone.is_some() && t.window("a").native.is_none());
}

#[test]
fn control_q_ends_the_app() {
    let mut t = plain();
    t.open("a", "app-id=org.byo.Notes width=400 height=300");
    t.open("b", "app-id=org.byo.Notes width=400 height=300");
    let keys = "!keydown 0 app_-a-root key=q code=KeyQ mod-ctrl seat=c:s";
    t.send("+key-bindings s:keys style=pc");
    let out = t.send(keys);
    has(&out, "!close 0 app:a");
    has(&out, "!close 1 app:b");
    // With its keys, it is ⌘Q.
    t.send("+key-bindings s:keys style=mac");
    has_no(&t.send(keys), "!close");
}

#[test]
fn f11_fills_the_screen_and_goes_back() {
    let mut t = plain();
    t.open("a", "width=400 height=300");
    let keys = "!keydown 0 app_-a-root key=F11 code=F11 seat=c:s";
    t.send("+key-bindings s:keys style=mac");
    has_no(&t.send(keys), ".fullscreen");
    t.send("+key-bindings s:keys style=pc");
    has(&t.send(keys), ".fullscreen app_-a-native");
    resize(&mut t, "a", 1000, 800, "fullscreen");
    has(&t.send(keys), ".restore app_-a-native");
}
