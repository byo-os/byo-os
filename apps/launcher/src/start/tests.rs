use byo::parser::parse;

use super::*;

struct Test<F> {
    launcher: Launcher,
    take: F,
}

const APPS: &str = "
    +application apps:a name=Alpha icon=$img(apps:1) categories=\"Network WebBrowser\"
    +application apps:b name=Beta
    +application apps:f name=Files categories=FileManager";

fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let mut test = Test {
        launcher: Launcher::new(out, None),
        take,
    };
    test.send(APPS);
    test
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.launcher.update(parse(payload).unwrap());
        self.launcher.draw();
        (self.take)()
    }

    fn open(&mut self) -> String {
        self.send("!activate 0 key seat=c:s")
    }

    /// Something that the pointer does in the pinned apps, which are 300 to the right and 200 below the corner
    fn at(&mut self, kind: &str, x: f64, y: f64, more: &str) -> String {
        let (left, top) = (x + 300.0, y + 200.0);
        self.send(&format!(
            "!{kind} 0 pins x={x} y={y} client-x={left} client-y={top} seat=c:s {more}"
        ))
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn it_begins_with_pinned_apps() {
    let mut t = start();
    let out = t.open();
    let b = t.launcher.number("b");
    has(&out, &format!("+view pins-tile-{b} "));
    has(&out, "+view kind-pinned ");
    has(&out, "@view start-all class=hidden");
    let out = t.send("!click 0 kind-0 seat=c:s");
    has(&out, "@view start-all class=\"w-full flex-1");
    has(&out, ".focus query seat=c:s");
    // The window comes out of the icon.
    t.send("!click 0 kind-pinned seat=c:s");
    let out = t.at("click", 150.0, 40.0, "button=0");
    has(&out, "?launch 0 apps:b from=\"432.0 210.0 48.0 48.0\"");
    assert!(!t.launcher.is_open);
    // Those that someone has chosen, without what isn't there
    t.send("!change 0 launcher-pinned value=\"f gone\"");
    let out = t.open();
    assert!(!out.contains(&format!("+view pins-tile-{b} ")), "{out}");
    assert_eq!(t.launcher.tiles_shown(At::Menu), [Tile::App("f".into())]);
}

#[test]
fn they_get_another_place() {
    let mut t = start();
    t.open();
    let out = t.at("pointerdown", 52.0, 34.0, "button=0");
    has(&out, "capture=true");
    has(&t.at("pointermove", 100.0, 34.0, ""), "+drag pins-carried ");
    t.at("pointermove", 190.0, 34.0, "");
    let out = t.at("pointerup", 190.0, 34.0, "");
    has(&out, "-drag pins-carried");
    has(&out, ".set launcher-pinned value=\"b a f\" type=list");
    // That was no click.
    assert!(!t.at("click", 190.0, 34.0, "button=0").contains("?launch"));
    // Too far away, nothing happens.
    t.at("pointerdown", 52.0, 34.0, "button=0");
    t.at("pointermove", 52.0, 600.0, "");
    let out = t.at("pointerup", 52.0, 600.0, "");
    assert!(!out.contains(".set "), "{out}");
}

#[test]
fn folders_of_pinned_apps() {
    let mut t = start();
    t.open();
    t.at("pointerdown", 52.0, 34.0, "button=0");
    t.at("pointermove", 156.0, 34.0, "");
    let out = t.at("pointerup", 156.0, 34.0, "");
    has(&out, "value=\"Folder:b,a f\"");
    t.at("click", 156.0, 34.0, "button=0");
    let out = t.at("click", 52.0, 34.0, "button=0");
    has(&out, "+text-field pins-name value=Folder ");
    has(
        &t.send("!change 0 pins-name value=\"My Apps\""),
        "value=\"My%20Apps:b,a f\"",
    );
    let out = t.send("!keydown 0 screen key=Escape seat=c:s");
    has(&out, "-view pins-title");
    assert!(t.launcher.is_open);
    let out = t.at("pointerdown", 52.0, 34.0, "button=2");
    has(&out, "+menu-item menu-2 label=Ungroup");
    has(&t.send("!activate 0 menu-2"), "value=\"b a f\"");
}

#[test]
fn pinning_and_unpinning() {
    let mut t = start();
    t.open();
    let out = t.at("pointerdown", 150.0, 40.0, "button=2");
    has(&out, "+popup menu x=450 y=240 seat=c:s");
    has(&out, "+menu-item menu-2 label=Unpin");
    has(&t.send("!activate 0 menu-2"), "value=\"a f\"");
    t.send("!close 0 menu");
    let out = t.send("!pointerdown 0 pick-b button=2 client-x=5 client-y=6");
    has(&out, "+menu-item menu-2 label=Pin");
    has(&t.send("!activate 1 menu-2"), "value=\"a f b\"");
}

#[test]
fn a_theme_chooses_the_style() {
    let mut t = start();
    t.send("+appearance s:look launcher-look=list");
    has(&t.open(), "+view row-all ");
    let out =
        t.send("!click 0 row-all seat=c:s x=5 y=5 client-x=25 client-y=505 width=250 height=32");
    has(&out, "+popup menu x=270 y=500 seat=c:s");
    has(&out, "+menu-item menu-in-0 label=Internet");
    has(&out, "+menu-item menu-1 label=Beta");
    // It comes out of the row, although the menu doesn't say where it was.
    has(
        &t.send("!activate 0 menu-0 seat=c:s"),
        "?launch 0 apps:a from=\"20.0 500.0 250.0 32.0\"",
    );
    // What someone has chosen counts more.
    t.send("!close 0 menu !change 0 launcher-style value=full-screen");
    has(&t.open(), "+layer start-glass ");
    has(
        &t.send("!change 0 show value=all"),
        "@segmented show value=all",
    );
    let out = t.send("!change 0 launcher-style value=two-columns");
    has(&out, "-view screen");
    let out = t.open();
    has(&out, "+view start-head ");
    has(&t.send("!click 0 row-all seat=c:s"), "content=Back");
}

#[test]
fn a_list_of_all_apps() {
    let mut t = start();
    t.open();
    let out = t.send("!press 0 view-list");
    has(&out, ".set launcher-view value=list");
    has(&out, "@list-view list count=6");
    has(
        &t.send("!range 0 list first=0 last=3"),
        "+list-item line-b index=3",
    );
    // Nobody can open a letter.
    has(
        &t.send("!select 0 list current=2"),
        ".select list selected=3",
    );
    has(&t.send("!open 0 list index=3 seat=c:s"), "?launch 0 apps:b");
}

#[test]
fn with_the_keyboard() {
    let mut t = start();
    t.open();
    let key = |key: &str| format!("!keydown 0 screen key={key} seat=c:s");
    has(&t.send(&key("ArrowDown")), ".focus pins seat=c:s");
    t.send(&key("ArrowRight"));
    has(&t.send(&key("Enter")), "?launch 0 apps:b");
    t.open();
    t.send(&key("ArrowDown"));
    let out = t.send("!keydown 0 pins key=b text=b seat=c:s");
    has(&out, ".focus query seat=c:s");
    has(&out, "+text result-0-name content=Beta");
    has(&t.send(&key("Enter")), "?launch 1 apps:b");
}

#[test]
fn with_the_keyboard_if_lines_go_down() {
    let mut t = start();
    t.send("+appearance s:look direction=vertical");
    t.open();
    let key = |key: &str| format!("!keydown 0 screen key={key} seat=c:s");
    has(&t.send(&key("ArrowDown")), ".focus pins seat=c:s");
    // The next one is below it.
    t.send(&key("ArrowDown"));
    has(&t.send(&key("Enter")), "?launch 0 apps:b");
    t.open();
    t.send(&key("ArrowDown"));
    let out = t.send(&key("ArrowLeft"));
    has(&out, ".reveal kind-pinned");
    has(&t.send(&key("ArrowUp")), ".focus query seat=c:s");
}

#[test]
fn where_arrow_keys_lead() {
    let stops = Stops {
        tiles: 7,
        columns: 5,
        rows: vec!["row".into(), "other".into()],
        side: vec!["side".into()],
        is_side_left: true,
        ..Stops::default()
    };
    let main = |at| Some(Cursor::Main(at));
    let side = Some(Cursor::Side(0));
    assert_eq!(stops.step(None, "ArrowDown"), main(0));
    assert_eq!(stops.step(None, "ArrowUp"), main(8));
    // The second row has only two.
    assert_eq!(stops.step(main(4), "ArrowDown"), main(6));
    assert_eq!(stops.step(main(6), "ArrowDown"), main(7));
    assert_eq!(stops.step(main(8), "ArrowDown"), main(8));
    assert_eq!(stops.step(main(7), "ArrowUp"), main(6));
    assert_eq!(stops.step(main(3), "ArrowUp"), None);
    assert_eq!(stops.step(main(5), "ArrowLeft"), side);
    assert_eq!(stops.step(main(4), "ArrowRight"), main(4));
    assert_eq!(stops.step(side, "ArrowRight"), main(0));
    assert_eq!(stops.step(side, "ArrowLeft"), side);
}

#[test]
fn where_arrow_keys_lead_in_bands() {
    let mut stops = Stops {
        tiles: 7,
        columns: 5,
        side: (0..8).map(|i| format!("side-{i}")).collect(),
        is_side_left: true,
        ..Stops::default()
    };
    // Two, then five in two bands, and one
    stops.in_bands(&[2, 5, 1], 4);
    assert_eq!(stops.bands, [0, 2, 6, 7]);
    let main = |at| Some(Cursor::Main(at));
    let side = |at| Some(Cursor::Side(at));
    // All is as if lines weren't turned, so → is down on the screen.
    assert_eq!(stops.step_turned(side(0), "ArrowDown"), side(1));
    assert_eq!(stops.step_turned(side(1), "ArrowDown"), main(0));
    assert_eq!(stops.step_turned(side(1), "ArrowRight"), side(3));
    assert_eq!(stops.step_turned(side(5), "ArrowRight"), side(6));
    assert_eq!(stops.step_turned(side(7), "ArrowRight"), side(7));
    assert_eq!(stops.step_turned(side(6), "ArrowLeft"), side(2));
    assert_eq!(stops.step_turned(side(1), "ArrowLeft"), None);
    assert_eq!(stops.step_turned(side(2), "ArrowUp"), side(2));
    assert_eq!(stops.step_turned(main(3), "ArrowUp"), side(0));
    assert_eq!(stops.step_turned(main(5), "ArrowUp"), main(0));
    assert_eq!(stops.step_turned(main(5), "ArrowLeft"), None);
    assert_eq!(stops.step_turned(main(5), "ArrowDown"), main(5));
    assert_eq!(stops.step_turned(main(0), "ArrowRight"), main(1));
}

#[test]
fn pinned_apps_on_the_desktop() {
    let mut t = start();
    let out = t.send("!change 0 launcher-on-desktop value=true");
    has(&out, "+reserve space bottom=84 dock covers-desktop");
    has(&out, "+view desk-around order=-810 ");
    has(&out, "+view desk-tile-");
    let out = t.send("!click 0 desk x=50 y=40 button=0 seat=c:s");
    has(&out, "?launch 0 apps:a");
    let out = t.send("!pointerdown 0 desk x=900 y=400 client-x=900 client-y=400 button=2");
    has(&out, "label=\"Show Files on Desktop\"");
    has(
        &t.send("!activate 0 menu-0"),
        ".set launcher-on-desktop value=false",
    );
    let out = t.send("!change 1 launcher-on-desktop value=false");
    has(&out, "-view desk-around");
    assert!(!out.contains("covers-desktop"), "{out}");
}
