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

#[test]
fn a_menu_at_a_point() {
    let mut t = start();
    let out = t.send(MENU);
    has(&out, "opacity-0");
    has(&out, ".focus p1 seat=c:s");
    let out = t.send("!resize 1 p1-l0 width=200 height=150");
    has(&out, "left-[100px] top-[200px]");
    has(&t.send("!pointerenter 0 p1-l0-i0"), "bg-accent");
    let out = t.send("!click 0 p1-l0-i0 button=0");
    has(&out, "!activate 0 a:one seat=c:s");
    has(&out, "!close 0 a:p reason=done seat=c:s");
    has(&out, "-view p1");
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
    // On the way to it
    t.send("!pointerleave 0 p1-l0-i3 !pointerenter 0 p1-l0-i4 !pointerleave 0 p1-l0-i4");
    t.send("!pointerenter 0 p1-l1-i0");
    t.popups.wait(t.now + PATIENCE);
    assert_eq!(t.at(), [Some(3), Some(0)]);
    t.send("!pointerleave 0 p1-l1-i0 !pointerenter 0 p1-l0-i4");
    t.popups.wait(t.now + PATIENCE);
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
