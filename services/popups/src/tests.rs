use byo::parser::parse;

use super::*;

struct Test<F> {
    popups: Popups,
    take: F,
    now: Instant,
}

const MENU: &str = "+popup a:p x=100 y=200 seat=c:s {
    +menu-item a:one label=One
    +menu-item a:line type=separator
    +menu-item a:off label=Off disabled
    +menu-item a:more label=More { +menu-item a:deep label=Deep }
    +menu-item a:two label=Two type=checkbox checked shortcut=Ctrl+T
}";

fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let mut test = Test {
        popups: Popups::new(out),
        take,
        now: Instant::now(),
    };
    test.send("!resize 0 screen width=1000 height=800");
    test
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.popups.update(parse(payload).unwrap(), self.now);
        self.popups.draw();
        (self.take)()
    }

    fn key(&mut self, key: &str) -> String {
        self.send(&format!("!keydown 0 p1 key={key}"))
    }

    fn at(&self) -> Vec<Option<usize>> {
        let levels = self.popups.popups[0].levels.iter();
        levels.map(|l| l.current).collect()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn themes_can_have_plain_menus() {
    let mut t = start();
    t.send("+appearance settings:look menu-look=plain");
    let out = t.send(MENU);
    has(&out, "skin-menu skin-menu-plain");
    // What has a menu of its own has a triangle, not a character.
    has(&out, "skin-menu-arrow");
    has_not(&out, "›");
    has(
        &t.send("!pointerenter 1 p1-l0-i3"),
        "skin-menu-arrow-active",
    );
    let out = t.send("!pointerenter 0 p1-l0-i0");
    has(&out, "skin-menu-item-active skin-menu-item-plain");
    has(&out, "skin-menu-item-label-active");
}

#[test]
fn a_menu_at_a_point() {
    let mut t = start();
    let out = t.send(MENU);
    has(&out, "opacity-0");
    has(&out, ".focus p1 seat=c:s");
    let out = t.send("!resize 1 p1-l0 width=200 height=150");
    has(&out, "left-[100px] top-[200px]");
    has(&t.send("!pointerenter 0 p1-l0-i0"), "skin-menu-item-active");
    let out = t.send("!click 0 p1-l0-i0 button=0");
    has(&out, "!activate 0 a:one seat=c:s");
    has(&out, "!close 0 a:p reason=done seat=c:s");
    has(&out, "-view p1");
    has_not(&out, "skin-menu-plain");
    // Its owner is slow.
    assert!(!t.send("!pointerdown 0 p1").contains("!close"));
    t.send("-popup a:p");
    has(&t.send(MENU), "+view p2 ");
    has(
        &t.send("!pointerdown 0 p2"),
        "!close 1 a:p reason=dismissed",
    );
}

#[test]
fn with_the_keyboard() {
    let mut t = start();
    t.send(MENU);
    t.key("ArrowDown");
    // Lines and disabled items are skipped.
    t.key("ArrowDown");
    assert_eq!(t.at(), [Some(3)]);
    let out = t.key("ArrowRight");
    has(&out, "!open-menu 0 a:more");
    has(&out, "?measure 0 p1-l0-i3");
    assert_eq!(t.at(), [Some(3), Some(0)]);
    t.key("ArrowLeft");
    assert_eq!(t.at(), [Some(3)]);
    t.key("t");
    assert_eq!(t.at(), [Some(4)]);
    t.key("ArrowDown");
    assert_eq!(t.at(), [Some(0)]);
    has(&t.key("Enter"), "!activate 0 a:one");
}

#[test]
fn submenus_wait_for_the_pointer() {
    let mut t = start();
    t.send(MENU);
    t.send("!pointerenter 0 p1-l0-i3");
    assert_eq!(t.at(), [Some(3), None]);
    t.send(".measure 0 x=100 y=300 width=190 height=28 !resize 0 p1-l1 width=150 height=40");
    // It is at 291, 295.
    let go = |t: &mut Test<_>, x: i32, y: i32, more: &str| {
        t.now += Duration::from_millis(50);
        t.send(&format!("{more} client-x={x} client-y={y}"));
    };
    let at = |t: &Test<_>| t.popups.popups[0].levels[0].current;
    go(&mut t, 200, 310, "!pointermove 0 p1-l0");
    // On the way to it
    t.send("!pointerleave 0 p1-l0-i3");
    go(&mut t, 230, 328, "!pointerenter 0 p1-l0-i4");
    for i in 0..10 {
        go(&mut t, 232 + i, 328, "!pointermove 0 p1-l0");
        t.popups.wait(t.now);
    }
    assert_eq!(at(&t), Some(3));
    t.send("!pointerleave 0 p1-l0-i4 !pointerenter 0 p1-l1-i0");
    assert_eq!(t.at(), [Some(3), Some(0)]);
    // They stopped on the way.
    t.send("!pointerleave 0 p1-l1-i0");
    t.now += Duration::from_secs(1);
    go(&mut t, 200, 310, "!pointermove 0 p1-l0");
    go(&mut t, 200, 310, "!pointermove 0 p1-l0");
    go(&mut t, 230, 325, "!pointerenter 0 p1-l0-i4");
    assert_eq!(at(&t), Some(3));
    t.popups.wait(t.now + PATIENCE);
    assert_eq!(t.at(), [Some(4)]);
    // Straight down, nobody has to wait.
    t.send("!pointerenter 0 p1-l0-i3");
    t.send(".measure 1 x=100 y=300 width=190 height=28");
    t.now += Duration::from_secs(1);
    go(&mut t, 200, 310, "!pointermove 0 p1-l0");
    go(&mut t, 200, 335, "!pointerenter 0 p1-l0-i4");
    assert_eq!(t.at(), [Some(4)]);
    // A click doesn't wait.
    t.send("!click 0 p1-l0-i3 !click 0 p1-l1-i0");
    assert!(t.popups.popups[0].is_closed);
}

#[test]
fn the_menu_of_someone_else() {
    let mut t = start();
    t.send("+menu b:m { +menu-item b:i label=I }");
    let out = t.send("+popup a:p menu=b:m at=button match-width");
    has(&out, "?measure 0 a:button");
    let out =
        t.send(".measure 0 x=10 y=10 width=300 height=30 !resize 0 p1-l0 width=300 height=40");
    has(&out, "left-[10px] top-[44px] min-w-[300px]");
    has(&t.send("!click 0 p1-l0-i0"), "!activate 0 b:i");
    t.send("+popup a:p menu=b:m at=gone");
    has(&t.send(".measure 1 error=not-found"), "!close 1 a:p");
}

#[test]
fn menu_bars() {
    let mut t = start();
    t.send("+menu b:m { +menu-item b:f label=File { +menu-item b:n label=New } }");
    let out = t.send("+popup a:p menu=b:f at=x bar=\"x y z\"");
    has(&out, "?measure 0 a:x");
    has(&out, "?measure 3 a:z");
    has(&out, "!open-menu 0 b:f");
    t.send(".measure 0 x=0 y=0 width=40 height=30 .measure 1 x=0 y=0 width=40 height=30");
    t.send(".measure 2 x=40 y=0 width=40 height=30 .measure 3 error=not-found");
    let out = t.send("!pointermove 0 p1 client-x=20 client-y=9");
    assert!(!out.contains("!switch"), "{out}");
    let out = t.send("!pointermove 0 p1 client-x=50 client-y=9");
    has(&out, "!switch 0 a:p to=a:y");
    let out = t.send("!pointermove 0 p1 client-x=51 client-y=9");
    assert!(!out.contains("!switch"), "{out}");
    has(&t.key("ArrowRight"), "!switch 1 a:p to=a:z");
    has(&t.key("ArrowRight"), "!switch 2 a:p to=a:x");
    has(&t.key("ArrowLeft"), "!switch 3 a:p to=a:z");
    // An owner who doesn't answer can still get rid of it.
    has(&t.key("Escape"), "!close 0 a:p");
}

#[test]
fn lines_need_something_between_them() {
    let mut t = start();
    let line = |id: &str| format!("+menu-item b:{id} type=separator");
    let [a, b, c, d] = ["al", "bl", "cl", "dl"].map(line);
    t.send(&format!(
        "+popup b:p x=1 y=1 {{ {a} +menu-item b:x label=X {b} {c} +menu-item b:y label=Y {d} }}"
    ));
    let popup = &t.popups.popups[0];
    let ids: Vec<_> = t
        .popups
        .items(&popup.levels[0])
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(ids, ["b:x", "b:bl", "b:y"]);
}

#[test]
fn keys_as_on_a_mac() {
    let mut t = start();
    t.send("+key-bindings s:k style=mac +popup b:p x=1 y=1 { +menu-item b:x label=X shortcut=Ctrl+Shift+N }");
    let out = t.send("!resize 0 p1-l0 width=100 height=30");
    has(&out, "⇧⌘N");
}

#[test]
fn others_with_alt() {
    let mut t = start();
    let out = t.send(
        "+popup a:p x=1 y=1 {
            +menu-item a:trash label=Trash
            +menu-item a:delete label=Delete alternate
            +menu-item a:extra label=Extra alternate=more
            +menu-item a:info label=Info
        }",
    );
    assert!(!out.contains("Delete") && !out.contains("Extra"), "{out}");
    t.send("!pointerenter 0 p1-l0-i1");
    let out = t.send("!keydown 0 p1 key=Alt mod-alt");
    has(&out, "Delete");
    has(&out, "Extra");
    assert_eq!(t.at(), [Some(2)], "still that with Info");
    has(&t.send("!click 0 p1-l0-i0"), "!activate 0 a:delete");
    let mut t = start();
    t.send("+popup a:p x=1 y=1 { +menu-item a:x label=X +menu-item a:y label=Y alternate }");
    has(
        &t.send("!pointermove 0 p1 client-x=1 client-y=1 mod-alt"),
        "content=Y",
    );
    has(&t.send("!keyup 0 p1 key=Alt"), "content=X");
}

#[test]
fn items_of_another_menu() {
    let mut t = start();
    let out = t.send(
        "+menu a:own {
            +menu-item a:edit label=Edit {
                +menu-item a:line type=separator
                +menu-item a:copy label=Copy standard=copy
                +menu-item a:mix label=Mix
            }
        }
        +popup m:p x=10 y=10 seat=c:s {
            +menu-item m:cut label=Cut
            +menu-item m:line type=separator
            +menu-item m:more type=items from=a:edit
        }",
    );
    has(&out, "Mix");
    assert!(!out.contains("Copy"), "it has another place: {out}");
    // There is a single line above it.
    has(&t.send("!click 0 p1-l0-i2"), "!activate 0 a:mix");
}

#[test]
fn icons() {
    let mut t = start();
    let out = t.send(
        "+popup a:p x=1 y=1 {
            +menu-item a:one label=One icon=\"$img(a:3)\"
            +menu-item a:two label=Two icon=\"app:x sf:app\"
            +menu-item a:three label=Three
        }",
    );
    has(&out, "background-image=$img(a:3)");
    has(&out, "+icon p1-l0-i1-icon name=\"app:x sf:app\" size=16");
    // Its text begins where the others do.
    has(&out, "+view p1-l0-i2-icon class=\"w-4 h-4 shrink-0\"");
}

#[test]
fn press_move_and_release() {
    let at = |x: i32, y: i32| format!("client-x={x} client-y={y}");
    // Straight to an item
    let mut t = start();
    t.send(MENU);
    t.send(&format!("!pointermove 0 p1 {}", at(100, 195)));
    t.send(&format!("!pointerenter 0 p1-l0-i0 {}", at(110, 215)));
    let out = t.send(&format!("!pointerup 0 p1-l0-i0 {}", at(110, 215)));
    has(&out, "!activate 0 a:one");

    // Released where it was pressed, or on what can't be chosen: it stays.
    let mut t = start();
    t.send(MENU);
    t.send(&format!("!pointerenter 0 p1-l0-i0 {}", at(101, 205)));
    let out = t.send(&format!("!pointerup 0 p1-l0-i0 {}", at(102, 205)));
    has_not(&out, "!activate");
    let out = t.send(&format!("!pointerup 1 p1-l0-i2 {}", at(130, 250)));
    has_not(&out, "!activate");
    // A click after that is only one.
    let click = "!pointerdown 0 p1-l0-i0 !pointerup 2 p1-l0-i0 !click 0 p1-l0-i0";
    let out = t.send(click);
    assert_eq!(out.matches("!activate").count(), 1, "{out}");

    // Pressed on one, and released on another, or after a while
    let mut t = start();
    t.send(MENU);
    let out = t.send("!pointerdown 0 p1-l0-i0 !pointerup 0 p1-l0-i4");
    has(&out, "!activate 0 a:two");
    let mut t = start();
    t.send(MENU);
    t.send(&format!("!pointerenter 0 p1-l0-i0 {}", at(101, 205)));
    t.now += HOLD;
    let out = t.send(&format!("!pointerup 0 p1-l0-i0 {}", at(101, 205)));
    has(&out, "!activate 0 a:one");

    // Next to it
    let mut t = start();
    t.send(MENU);
    t.send(&format!("!pointermove 0 p1 {}", at(100, 195)));
    let out = t.send(&format!("!pointerup 0 p1 {}", at(500, 195)));
    has(&out, "!close 0 a:p");
}

#[test]
fn menus_open_on_the_screen_of_their_button() {
    let mut t = start();
    t.send(
        "+screen c:dp-1 x=0 y=0 width=1000 height=800 scale=1 main
         +screen c:dp-2 x=1000 y=0 width=600 height=500 scale=1",
    );
    let out = t.send("+popup a:p at=button { +menu-item a:i label=One }");
    has(&out, "left=0 top=0 width=1600 height=800");
    let out =
        t.send(".measure 0 x=1500 y=450 width=80 height=30 !resize 0 p1-l0 width=200 height=100");
    has(&out, "left-[1392px] top-[346px]");
}
