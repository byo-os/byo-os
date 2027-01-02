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
fn themes_can_have_space_for_marks() {
    let menu = "+popup a:p x=100 y=200 seat=c:s { +menu-item a:one label=One }";
    let mut t = start();
    has_not(&t.send(menu), "p1-l0-i0-mark");
    let mut t = start();
    t.send("+appearance settings:look menu-signs=always");
    has(&t.send(menu), "p1-l0-i0-mark");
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
        &t.send("!pointerdown 0 p2 client-x=5 client-y=6.5"),
        "!close 1 a:p reason=dismissed x=5 y=6.5",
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
fn items_that_come_and_go() {
    let mut t = start();
    t.send("+popup a:p x=1 y=1 { +menu-item a:1 label=A +menu-item a:2 label=B }");
    t.key("ArrowDown");
    t.key("ArrowDown");
    assert_eq!(t.at(), [Some(1)]);
    t.send("@popup a:p { +menu-item a:0 label=Z @menu-item a:1 }");
    assert_eq!(t.at(), [Some(2)], "still B");
    t.send("-menu-item a:2");
    assert_eq!(t.at(), [None]);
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

/// A phone and a monitor, either of them the main one
fn next_to_a_phone(is_phone_main: bool) -> Test<impl Fn() -> String> {
    let mut t = start();
    let (phone, desktop, device) = match is_phone_main {
        true => ("main", "", "device=phone"),
        false => ("", "main", ""),
    };
    t.send(&format!(
        "+screen c:p x=2000 y=100 width=390 height=844 device=phone {phone}
         +screen c:d x=0 y=0 width=1000 height=800 {desktop} +appearance s:look {device}
         +reserve p:phone screen=c:p top=44 +reserve p:desktop screen=c:d top=32"
    ));
    t
}

#[test]
fn menus_are_those_of_their_screen() {
    for is_phone_main in [true, false] {
        let mut t = next_to_a_phone(is_phone_main);
        let out = t.send(&MENU.replace("x=100 y=200", "x=2100 y=300"));
        has(&out, "device=phone");
        has(&out, "max-w-[374px]");
        let out = t.send("!resize 1 p1-l0 width=200 height=150");
        has(&out, "left-[2100px] top-[316px]");
        // The submenu takes its place.
        let out = t.send("!click 0 p1-l0-i3 button=0");
        has(&out, "+view p1-l1-back ");
        has(&out, "max-w-[374px]");

        t.send("-popup a:p");
        let out = t.send(MENU);
        has(&out, "device=desktop");
        has_not(&out, "max-w-[");
        t.send("!resize 1 p2-l0 width=200 height=150");
        let out = t.send("!click 0 p2-l0-i3 button=0");
        has_not(&out, "p2-l1-back");
        has(&out, "?measure");
    }
}

#[test]
fn titles_are_as_wide_as_their_phone() {
    let mut t = next_to_a_phone(false);
    let out = t.send(
        "+popup p:menus titles x=2000 y=144 from-y=120 screen=c:p {
            +menu-item p:a label=App type=menu { +menu-item p:b label=About } }",
    );
    has(&out, "left-[2008px] top-[144px] w-[374px]");
    has(&out, "device=phone");
}

const FLOATING: &str = "+menu a:bar { +menu-item a:file label=File { +menu-item a:new label=New } }
    +menu m:edit label=Edit { +menu-item m:copy label=Copy }
    +popup w:p x=20 y=40 title=Notes window=a:w stays {
        +menu-item w:one label=File type=menu from=a:file
        +menu-item w:two label=Edit type=menu from=m:edit
    }";

#[test]
fn a_menu_that_stays() {
    let mut t = start();
    let out = t.send(FLOATING);
    // It is where it was told to be, and takes nothing away from others.
    has(&out, "left-[20px] top-[40px]");
    has(&out, "opacity-100");
    has(&out, "content=Notes");
    has(&out, "pointer-events-none");
    has_not(&out, ".focus");
    has_not(&out, "-shut");
    // Pointing at something does nothing yet.
    has_not(&t.send("!pointerenter 0 p1-l0-i0 seat=c:s"), "open-menu");
    let out = t.send("!click 0 p1-l0-i0 seat=c:s");
    has(&out, "!open-menu 0 a:file seat=c:s");
    has(&out, "content=New");
    t.send(".measure 0 x=20 y=70 width=140 height=24");
    // As high as the one that it is from
    has(
        &t.send("!resize 0 p1-l1 width=140 height=60"),
        "left-[161px] top-[40px]",
    );
    // Others open by themselves now, and those that aren't items know what is in them.
    let out = t.send("!pointerenter 1 p1-l0-i1 seat=c:s");
    has(&out, "content=Copy");
    has_not(&out, "open-menu");
    let out = t.send("!click 1 p1-l1-i0 seat=c:s");
    has(&out, "!activate 0 m:copy window=a:w seat=c:s");
    has_not(&out, "!close");
    assert_eq!(t.at(), [None]);
    // The same item closes it again, and so does what is behind it.
    t.send("!click 2 p1-l0-i0 seat=c:s");
    assert_eq!(t.at().len(), 2);
    t.send("!click 3 p1-l0-i0 seat=c:s");
    assert_eq!(t.at().len(), 1);
    t.send("!click 4 p1-l0-i0 seat=c:s");
    has_not(&t.send("!pointerdown 0 p1 seat=c:s"), "!close");
    assert_eq!(t.at(), [None]);
    has_not(&t.send("!resize 2 screen width=900 height=700"), "!close");
}

#[test]
fn menus_are_torn_off() {
    let mut t = start();
    t.send(FLOATING);
    let title = |kind: &str, level: u32, x: i32, y: i32| {
        format!("!{kind} 0 p1-l{level}-title client-x={x} client-y={y} button=0 seat=c:s")
    };
    has(
        &t.send(&title("pointerdown", 0, 30, 50)),
        ".capture p1-l0-title",
    );
    has(
        &t.send(&title("pointermove", 0, 130, 60)),
        "left-[120px] top-[50px]",
    );
    has(
        &t.send(&title("pointerup", 0, 130, 60)),
        "!tear 0 w:p menu=w:p x=120 y=50 seat=c:s",
    );
    // One that is only pressed stays where it is.
    t.send(&title("pointerdown", 0, 130, 60));
    has_not(&t.send(&title("pointerup", 0, 131, 60)), "!tear");

    t.send("!click 0 p1-l0-i0 seat=c:s");
    t.send(".measure 0 x=120 y=80 width=140 height=24");
    t.send("!resize 0 p1-l1 width=140 height=60");
    t.send(&title("pointerdown", 1, 270, 60));
    t.send(&title("pointermove", 1, 400, 200));
    has(
        &t.send(&title("pointerup", 1, 400, 200)),
        "!tear 1 w:p menu=a:file x=391 y=190 seat=c:s",
    );
    assert_eq!(t.at(), [None]);
    // The owner makes one of it, which can be closed.
    let out = t.send("+popup w:q menu=a:file x=391 y=190 stays closes");
    has(&out, "content=File");
    has(
        &t.send("!click 5 p2-l0-shut seat=c:s"),
        "!close 0 w:q reason=dismissed",
    );
}

#[test]
fn items_of_others_come_after_those_of_a_menu() {
    let mut t = start();
    let out = t.send(
        "+menu m:app { +menu-item m:quit label=Quit }
        +menu a:file { +menu-item a:new label=New }
        +popup w:p menu=a:file x=20 y=40 seat=c:s {
            +menu-item w:line type=separator
            +menu-item w:quit type=item from=m:quit
            +menu-item w:line2 type=separator
            +menu-item w:gone type=item from=m:gone
        }",
    );
    has(&out, "content=New");
    has(&out, "content=Quit");
    assert_eq!(t.popups.items(&t.popups.popups[0].levels[0]).len(), 3);
    // Whoever has made it hears about it.
    has(&t.send("!click 0 p1-l0-i2 seat=c:s"), "!activate 0 m:quit");

    // The same in a submenu
    let mut t = start();
    t.send(
        "+menu m:app { +menu-item m:quit label=Quit }
        +menu a:file { +menu-item a:new label=New }
        +popup w:p x=20 y=40 seat=c:s {
            +menu-item w:more label=File type=menu from=a:file {
                +menu-item w:quit type=item from=m:quit
            }
        }",
    );
    let out = t.send("!pointerenter 0 p1-l0-i0 seat=c:s");
    has(&out, "content=New");
    has(&out, "content=Quit");
}

fn on_a_phone() -> Test<impl Fn() -> String> {
    let mut t = start();
    t.send("+appearance settings:look device=phone");
    t.send("!resize 1 screen width=390 height=844");
    t
}

#[test]
fn submenus_take_the_place_of_their_menu() {
    let mut t = on_a_phone();
    t.send(MENU);
    let out = t.send("!resize 1 p1-l0 width=200 height=150");
    // Below what the finger covers
    has(&out, "left-[100px] top-[216px]");
    has_not(&out, "p1-l0-back");
    // There is no keyboard.
    has_not(&out, "Ctrl");
    // A finger is on it before it presses it.
    t.send("!pointerenter 0 p1-l0-i3 client-x=110 client-y=300");
    assert_eq!(t.at(), [Some(3)]);
    let out = t.send("!click 0 p1-l0-i3 button=0");
    has(&out, "-view p1-l0");
    has(&out, "+view p1-l1-back ");
    has(&out, "content=More");
    has(&out, "content=Deep");
    has_not(&out, "?measure");
    let out = t.send("!resize 2 p1-l1 width=180 height=100");
    has(&out, "left-[100px] top-[216px]");
    let out = t.send("!click 1 p1-l1-back button=0");
    has(&out, "+view p1-l0 ");
    has(&out, "-view p1-l1");
    assert_eq!(t.at(), [None]);
}

#[test]
fn long_menus_stay_next_to_the_finger() {
    let mut t = on_a_phone();
    t.send("+reserve p:space top=44 safe");
    let out = t.send(MENU);
    // As high as there is space for, down to the bar at the bottom. The rest can be scrolled.
    has(&out, "max-h-[600px]");
    let out = t.send("!resize 9 p1-l0 width=200 height=600 content-height=900");
    has(&out, "left-[100px] top-[216px]");
    has_not(&out, "bg-black");
    has_not(&out, "w-[390px]");
    // Above the keyboard, and on the side with more space
    let mut t = on_a_phone();
    t.send("+reserve k:space bottom=300 keyboard");
    let out = t.send("+popup a:p x=100 y=500 { +menu-item a:one label=One }");
    has(&out, "max-h-[476px]");
    let out = t.send("!resize 0 p1-l0 width=200 height=150");
    has(&out, "top-[334px]");
}

/// A finger that is still pressed, somewhere in our views
fn at(kind: &str, view: &str, x: i32, y: i32) -> String {
    let buttons = if kind == "pointermove" {
        "buttons=1"
    } else {
        ""
    };
    format!("!{kind} 0 {view} client-x={x} client-y={y} {buttons}")
}

#[test]
fn a_finger_goes_on_from_the_button_to_an_item() {
    let mut t = on_a_phone();
    let menu = MENU.replace("x=100 y=200", "at=b");
    t.send(&menu);
    t.send(".measure 0 x=340 y=50 width=44 height=44 !resize 0 p1-l0 width=200 height=200");
    t.send(&at("pointermove", "p1", 360, 70));
    t.send(&at("pointerenter", "p1-l0-i3", 300, 220));
    t.send(&at("pointermove", "p1-l0-i3", 300, 222));
    assert_eq!(t.at(), [Some(3)]);
    // It moves on that item, and then rests there.
    t.now += PATIENCE;
    t.send(&at("pointermove", "p1-l0-i3", 300, 240));
    t.popups.wait(t.now);
    assert_eq!(t.at().len(), 1);
    t.now += PATIENCE;
    t.popups.wait(t.now);
    assert_eq!(t.at(), [Some(3), None]);
    // What is there now isn't what someone meant.
    t.send(&at("pointerenter", "p1-l1-i0", 300, 240));
    assert_eq!(t.at(), [Some(3), None]);
    let out = t.send(&at("pointerup", "p1-l1-i0", 302, 241));
    has_not(&out, "!activate");
    has_not(&out, "!close");
    // Now it is an ordinary menu.
    let out = t.send("!pointerdown 0 p1-l1-i0 !pointerup 0 p1-l1-i0 !click 0 p1-l1-i0");
    assert_eq!(out.matches("!activate").count(), 1, "{out}");

    // Straight to an item, and to the way back
    let mut t = on_a_phone();
    t.send(&menu);
    t.send(".measure 0 x=340 y=50 width=44 height=44 !resize 0 p1-l0 width=200 height=200");
    t.send(&at("pointerenter", "p1-l0-i0", 300, 110));
    has(
        &t.send(&at("pointerup", "p1-l0-i0", 300, 110)),
        "!activate 0 a:one",
    );
    let mut t = on_a_phone();
    t.send(&menu);
    t.send("!click 0 p1-l0-i3");
    t.send(&at("pointerdown", "p1-l1-i0", 300, 160));
    t.send(&at("pointerup", "p1-l1-back", 300, 110));
    assert_eq!(t.at(), [None]);
}

#[test]
fn a_finger_on_nothing_leaves_the_menu_open() {
    let mut t = on_a_phone();
    t.send(MENU);
    t.send(&at("pointermove", "p1", 100, 200));
    t.send(&at("pointermove", "p1", 20, 500));
    has_not(&t.send(&at("pointerup", "p1", 20, 500)), "!close");
    has(&t.send(&at("pointerdown", "p1", 20, 500)), "!close");
}

#[test]
fn a_finger_scrolls_a_long_menu() {
    let mut t = on_a_phone();
    t.send(MENU);
    t.send("!resize 0 p1-l0 width=200 height=600 content-height=900");
    // It is from 216 to 816.
    t.send(&at("pointermove", "p1-l0-i0", 150, 500));
    assert!(t.popups.popups[0].scrolls.is_none());
    t.send(&at("pointermove", "p1-l0-i4", 150, 800));
    t.now += Duration::from_millis(20);
    t.popups.wait(t.now);
    has(&(t.take)(), ".scroll-by p1-l0 dy=5");
    t.send(&at("pointermove", "p1-l0-i4", 150, 600));
    assert!(t.popups.popups[0].scrolls.is_none());
}

const TITLES: &str = "+menu m:app label=Notes { +menu-item m:about label=About }
    +menu a:bar {
        +menu-item a:file label=File { +menu-item a:new label=New +menu-item a:open label=Open }
        +menu-item a:help label=Help { +menu-item a:tips label=Tips }
    }
    +popup p:menus titles y=44 from-y=20 seat=c:s window=a:w {
        +menu-item p:t0 label=Notes type=menu from=m:app strong
        +menu-item p:t1 label=File type=menu from=a:file
        +menu-item p:t2 label=Help type=menu from=a:help
    }";

#[test]
fn titles_come_down_with_the_finger() {
    let mut t = on_a_phone();
    let out = t.send(TITLES);
    has(&out, "opacity=0.00");
    has(&out, "font-bold");
    has(&out, "overflow-x-scroll");
    has_not(&out, "content=About");
    t.send("!resize 0 p1-l0 width=374 height=56");
    t.send(&at("pointermove", "p1", 200, 21));
    let out = t.send(&at("pointermove", "p1", 200, 36));
    has(&out, "translate-y=-30.0 opacity=0.50 transition=none");
    // On a title, which opens at once
    let out = t.send(&at("pointermove", "p1-l0-i1", 100, 70));
    has(&out, "opacity=1.00");
    has(&out, "!open-menu 0 a:file");
    has(&out, "?measure 0 p1-l0-i1");
    has(&out, "content=New");
    t.send(".measure 0 x=90 y=50 width=50 height=44");
    let out = t.send("!resize 0 p1-l1 width=200 height=100");
    // Below the row
    has(&out, "left-[90px] top-[104px]");
    has_not(&out, "p1-l1-back");
    // Down into the menu
    t.send(&at("pointerleave", "p1-l0-i1", 101, 110));
    t.send(&at("pointerenter", "p1-l1-i1", 101, 150));
    t.send(&at("pointermove", "p1-l1-i1", 101, 150));
    assert_eq!(t.at(), [Some(1), Some(1)]);
    let out = t.send(&at("pointerup", "p1-l1-i1", 101, 150));
    has(&out, "!activate 0 a:open window=a:w seat=c:s");
    has(&out, "!close 0 p:menus reason=done");
}

#[test]
fn other_titles_open_to_the_side() {
    let mut t = on_a_phone();
    t.send(TITLES);
    t.send("!resize 0 p1-l0 width=374 height=56");
    t.send(&at("pointermove", "p1", 100, 40));
    t.send(&at("pointermove", "p1-l0-i1", 100, 70));
    t.send("!resize 0 p1-l1 width=200 height=100");
    t.now += Duration::from_millis(200);
    t.send(&at("pointermove", "p1-l0-i1", 120, 70));
    t.now += Duration::from_millis(50);
    has(
        &t.send(&at("pointermove", "p1-l0-i2", 160, 72)),
        "content=Tips",
    );
    // It may be as large as the one before, and then nobody says so again.
    has(
        &t.send(".measure 1 x=150 y=50 width=50 height=44"),
        "left-[150px]",
    );
    assert_eq!(t.at()[0], Some(2));
    // Released there, it stays, and others open if one presses them.
    has_not(&t.send(&at("pointerup", "p1-l0-i2", 160, 72)), "!close");
    has(
        &t.send(&at("pointerdown", "p1-l0-i1", 100, 70)),
        "content=Open",
    );
}

/// As many titles as there is no space for: they are at 6, 206 and 406, and end at 606.
fn with_a_wide_row() -> Test<impl Fn() -> String> {
    let mut t = on_a_phone();
    t.send(TITLES);
    t.send("!resize 0 p1-l0 width=374 height=56 content-width=612");
    for i in 0..3 {
        t.send(&format!("!resize 0 p1-l0-i{i} width=200 height=44"));
    }
    t
}

impl<F: Fn() -> String> Test<F> {
    /// Wait until the row of titles is where it belongs. Returns all that has happened on the way.
    fn settle(&mut self) -> String {
        for _ in 0..25 {
            self.now += Duration::from_millis(16);
            self.popups.wait(self.now);
            self.popups.draw();
        }
        assert!(self.popups.popups[0].due().is_none());
        (self.take)()
    }
}

#[test]
fn a_wide_row_slides_with_the_finger() {
    let mut t = with_a_wide_row();
    // It begins above the row, at the left.
    t.send(&at("pointermove", "p1", 24, 30));
    t.send(&at("pointermove", "p1", 24, 70));
    assert_eq!(t.at()[0], Some(0));
    // In the middle of the screen, one is in the middle of the row, whatever is still below the finger.
    t.send(&at("pointermove", "p1-l0-i0", 195, 72));
    assert_eq!(t.at()[0], Some(1));
    let out = t.send(&at("pointermove", "p1-l0-i1", 366, 72));
    has(&out, "content=Tips");
    assert_eq!(t.at()[0], Some(2));
    // It doesn't jump, and gets to its end.
    t.send("!resize 0 p1-l1 width=200 height=100");
    let out = t.settle();
    assert!(out.matches(".scroll-to p1-l0 x=").count() > 4, "{out}");
    has(&out, ".scroll-to p1-l0 x=238.0");
    // The menu is below its title.
    has(&out, "left-[176px] top-[104px]");
    // Below the row, it stands still.
    t.send(&at("pointermove", "p1-l1-i0", 200, 130));
    has_not(&t.settle(), ".scroll-to");
    has(
        &t.send(&at("pointerup", "p1-l1-i0", 200, 130)),
        "!activate 0 a:tips",
    );
}

#[test]
fn a_wide_row_scrolls_like_any_other() {
    let mut t = with_a_wide_row();
    t.send(&at("pointerup", "p1", 60, 20));
    t.send("!resize 0 p1-l1 width=200 height=100");
    // What we have done ourselves says nothing new.
    t.send("!scroll 0 p1-l0 scroll-x=50");
    has_not(&t.settle(), ".scroll-to");
    let out = t.send("!scroll 1 p1-l0 delta-x=-100 scroll-x=100 phase=move");
    has(&out, "!ack scroll 1 handled=true");
    // Pressing a title that is only seen in part shows all of it. The finger that does it moves nothing else.
    t.send(&at("pointerdown", "p1-l0-i2", 350, 70));
    t.send(&at("pointermove", "p1-l0-i2", 352, 71));
    assert_eq!(t.at()[0], Some(2));
    has(&t.settle(), ".scroll-to p1-l0 x=238.0");
    t.send(&at("pointerup", "p1-l0-i2", 352, 71));
    // With keys, too
    t.send("!keydown 0 p1 key=ArrowRight");
    assert_eq!(t.at()[0], Some(0));
    has(&t.settle(), ".scroll-to p1-l0 x=0.0");
}

#[test]
fn a_press_only_brings_the_titles() {
    let mut t = on_a_phone();
    t.send(TITLES);
    t.send("!resize 0 p1-l0 width=374 height=56");
    let out = t.send(&at("pointerup", "p1", 200, 20));
    has(&out, "opacity=1.00");
    has_not(&out, "content=About");
    assert_eq!(t.at(), [None]);
    has(
        &t.send(&at("pointerdown", "p1-l0-i1", 100, 70)),
        "content=New",
    );
    // With a keyboard, one begins at the first one.
    let mut t = on_a_phone();
    t.send(TITLES);
    t.send(&at("pointerup", "p1", 200, 20));
    has(&t.send("!keydown 0 p1 key=ArrowRight"), "content=About");
    has(&t.send("!keydown 1 p1 key=ArrowRight"), "content=New");
    has(&t.send("!keydown 2 p1 key=Escape"), "!close 0 p:menus");
    // One that is held brings them, too.
    let mut t = on_a_phone();
    t.send(TITLES);
    t.now += Duration::from_millis(200);
    t.popups.wait(t.now);
    assert_eq!(t.at(), [None]);
    // Moving a bit on the clock doesn't take them away again.
    t.send("!resize 0 p1-l0 width=374 height=56");
    let out = t.send(&at("pointermove", "p1", 200, 32));
    has_not(&out, "opacity=0");
    assert_eq!(t.at(), [None]);
}

#[test]
fn titles_go_back_up() {
    let mut t = on_a_phone();
    t.send(TITLES);
    t.send("!resize 0 p1-l0 width=374 height=56");
    t.send(&at("pointermove", "p1", 200, 60));
    t.send(&at("pointermove", "p1", 200, 24));
    let out = t.send(&at("pointerup", "p1", 200, 24));
    has(&out, "!close 0 p:menus reason=dismissed");
}

#[test]
fn a_button_that_is_not_seen_opens_its_menu_where_someone_was() {
    let mut t = start();
    t.send(MENU);
    t.send("!pointermove 0 p1 client-x=300 client-y=150");
    t.send("-popup a:p");
    t.send("+popup a:q at=gone { +menu-item a:x label=X }");
    let out = t.send(".measure 0 x=0 y=0 width=0 height=0 !resize 0 p2-l0 width=200 height=100");
    has(&out, "left-[300px] top-[150px]");
}

#[test]
fn holding_something_does_not_choose() {
    let mut t = on_a_phone();
    t.send(MENU);
    t.send("!resize 1 p1-l0 width=200 height=150");
    t.send("!pointerenter 0 p1-l0-i0 client-x=110 client-y=220");
    t.now += Duration::from_secs(1);
    let out = t.send("!pointerup 0 p1-l0-i0 client-x=112 client-y=222");
    has_not(&out, "!activate");
    let out = t.send("!pointerup 1 p1-l0-i0 client-x=112 client-y=240");
    has(&out, "!activate 0 a:one");
}

#[test]
fn settings_are_only_in_the_menu_of_the_app() {
    let menus = "+menu a:bar window=w {
            +menu-item a:file label=File {
                +menu-item a:new label=New
                +menu-item a:line type=separator
                +menu-item a:settings label=Settings… standard=settings
                +menu-item a:line2 type=separator
                +menu-item a:close label=Close
            }
        }
        +menu m:app window=a:w standard=app label=A {
            +menu-item m:app-start-0 label=Settings… standard=settings
        }";
    let popup = "menu=a:file x=100 y=200 window=a:w seat=c:s";
    let mut t = start();
    let out = t.send(&format!("{menus} +popup b:file {popup}"));
    has(&out, "New");
    has(&out, "Close");
    has_not(&out, "Settings");
    // The two lines are one now.
    assert_eq!(t.popups.items(&t.popups.popups[0].levels[0]).len(), 3);
    // Windows with menus don't show that of the app.
    let mut t = start();
    let out = t.send(&format!("{menus} +popup b:file {popup} app-items"));
    has(&out, "Settings");
}

const PLATFORM: &str = "+native-widgets c:w types='window menu menu-bar'";

#[test]
fn the_platform_can_show_menus() {
    let mut t = start();
    t.send(PLATFORM);
    let out = t.send(MENU);
    has_not(&out, "+view");
    has_not(&out, ".focus");
    has(
        &out,
        "+native-menu m1 x=100.0 y=200.0 width=0.0 height=0.0 seat=c:s {",
    );
    has(&out, "+native-item m1-a_-line type=separator");
    has(&out, "+native-item m1-a_-off label=Off disabled");
    let two = "label=Two type=checkbox checked shortcut=Ctrl+T keys=Control+T";
    has(&out, &format!("+native-item m1-a_-two {two}"));
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    has(
        &out,
        "+native-item m1-a_-more label=More submenu { +native-item m1-a_-deep label=Deep { } }",
    );

    has(
        &t.send("!open-menu 0 m1-a_-more seat=c:s"),
        "!open-menu 0 a:more seat=c:s",
    );
    // Nobody can choose what isn't there any more, or can't be chosen.
    for id in ["m1-a_-off", "m1-a_-gone", "m1-a_-more"] {
        has_not(&t.send(&format!("!press 0 {id} seat=c:s")), "!activate");
    }
    let out = t.send("!press 1 m1-a_-deep seat=c:s");
    has(&out, "!activate 0 a:deep seat=c:s");
    has(&out, "!close 0 a:p reason=done seat=c:s");
    has(&out, "-native-menu m1");
    // The platform closes it, too, which nobody has to hear twice.
    has_not(&t.send("!close 0 m1 seat=c:s"), "!close 1");
}

/// Ours put a submenu in the place of its menu. The platform does that as it likes.
#[test]
fn the_platform_can_show_menus_on_a_phone() {
    let mut t = on_a_phone();
    t.send(PLATFORM);
    let out = t.send(MENU);
    has(&out, "+native-menu m1 ");
    has_not(&out, "+view");
    let out = t.send("!press 0 m1-a_-deep seat=c:s");
    has(&out, "!activate 0 a:deep seat=c:s");
    has(&out, "-native-menu m1");
}

#[test]
fn closing_a_menu_of_the_platform() {
    let mut t = start();
    t.send(PLATFORM);
    t.send("+popup a:p at=button seat=c:s { +menu-item a:one label=One }");
    // It is measured first.
    has_not(&t.send(""), "native-menu");
    let out = t.send(".measure 0 x=10 y=20 width=30 height=40");
    has(&out, "+native-menu m1 x=10.0 y=20.0 width=30.0 height=40.0");
    let out = t.send("!close 0 m1 seat=c:s client-x=5 client-y=6");
    has(&out, "!close 0 a:p reason=dismissed x=5 y=6");
    // Our look has menus of ours.
    t.send("-popup a:p +appearance settings:look look=byo");
    has(&t.send(MENU), "+view p2");
}

#[test]
fn a_menu_bar_of_the_platform() {
    let app = "+window-info w:1 window=a:w app-id=x active
        +menu a:bar window=w {
            +menu-item a:file label=File {
                +menu-item a:new label=New shortcut=Ctrl+N
                +menu-item a:set label=Settings… standard=settings
            }
        }
        +menu m:app window=a:w standard=app label=Notes {
            +menu-item m:app-about label='About Notes' standard=about
            +menu-item m:app-start-0 label=Settings… standard=settings
            +menu-item m:app-hide label='Hide Notes'
            +menu-item m:app-quit label='Quit Notes'
        }
        +menu m:window window=a:w standard=window label=Window { +menu-item m:window-min label=Minimize }";
    let mut t = start();
    t.send(PLATFORM);
    let out = t.send(app);
    has(&out, "+native-menu b-a_-w bar for=a:w {");
    has(&out, "+native-item b-a_-w-a_-file label=File submenu {");
    has_not(&out, "standard=app");
    // What is in the menu of the app is in others.
    has(&out, "label=\"Hide Notes\" role=hide");
    has(&out, "+native-item b-a_-w-Help label=Help submenu {");
    let out = t.send("!press 0 b-a_-w-a_-new seat=c:s");
    has(&out, "!activate 0 a:new window=a:w seat=c:s");
    // Only what has changed is sent.
    assert!(!t.send("@window-info w:1 title=Other").contains("native"));
    // Another window is active, so the standard menus are for that. This one looks as before.
    let other = "@window-info w:1 ~active -menu m:app -menu m:window";
    assert!(!t.send(other).contains("native"), "it stays");
    has(&t.send("-window-info w:1"), "-native-menu b-a_-w");

    let mut t = start();
    t.send("+native-widgets c:w types='window menu menu-bar app-menu'");
    let out = t.send(app);
    has(&out, "label=Notes standard=app submenu {");
    has(&out, "label=Window standard=window submenu {");
    has(&out, "label=Settings… role=settings");
    // It is only in one of both.
    has_not(&out, "a_-set");
}

#[test]
fn a_list_while_someone_types() {
    let mut t = start();
    let out = t.send(
        "+popup a:p at=a:field match-width passive current=two { +menu-item a:one label=One +menu-item a:two label=Two }",
    );
    // The keys stay in the field.
    has_not(&out, ".focus");
    has_not(&out, "-title");
    has(&out, "pointer-events-none");
    has(&out, "role=listbox");
    has(&out, ".reveal p1-l0-i1");
    assert_eq!(t.at(), [Some(1)]);
    t.send(".measure 0 x=100 y=100 width=300 height=24");
    let out = t.send("!resize 0 p1-l0 width=300 height=80");
    has(&out, "left-[100px] top-[128px]");
    t.send("@popup a:p current=one");
    assert_eq!(t.at(), [Some(0)]);
    t.send("@popup a:p ~current");
    assert_eq!(t.at(), [None]);
    let out = t.send("!click 0 p1-l0-i1 seat=c:s");
    has(&out, "!activate 0 a:two seat=c:s");
    has_not(&out, "!close");
    // It can't stay where it is if the screen is another one.
    has(
        &t.send("!resize 1 screen width=500 height=800"),
        "!close 0 a:p",
    );
}
