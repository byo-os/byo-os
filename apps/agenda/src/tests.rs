use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(Agenda, Box<dyn Fn() -> String>);

const EVENTS: &str = "count=3 ids=\"a\\nb\\nc\" at=\"\\n20261224T180000\\n\" calendars=\"in-x\\nin-x\\nin-x\" \
                      titles=\"Trip\\nDinner\\nLate\" places=\"\\nAna\\n\" \
                      starts=\"2026-12-20\\n2026-12-24T18:00\\n2026-12-24T19:00\" \
                      ends=\"2026-12-23\\n2026-12-24T21:00\\n2026-12-24T20:00\"";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut agenda = Agenda::new(out, "2026-12-24T10:20".parse().unwrap());
        agenda.first = Weekday::Monday;
        agenda.open();
        let mut test = Self(agenda, Box::new(take));
        test.send("!resize 0 body width=948 height=700 !resize 1 stage width=700 height=626");
        let out = test.send(
            "+calendar c:in-x label=Home color=\"#112233\" order=0 +calendars c:all version=1",
        );
        assert!(
            out.contains("?events 1 c:all from=2026-11-30 to=2027-01-11"),
            "{out}"
        );
        let out = test.send(&format!(".events 1 {EVENTS}"));
        assert!(out.contains("content=Dinner"), "{out}");
        test
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()));
        (self.1)()
    }
}

#[test]
fn a_month() {
    let mut t = Test::new();
    // The fourth week has the 24th in its fourth column, with a line for each.
    let out = t.send("!pointerdown 0 days x=350 y=340 button=0 !pointerup 0 days x=350 y=340");
    assert!(
        out.contains("?event 2 c:all id=b at=20261224T180000"),
        "{out}"
    );
    let out = t.send(
        ".event 2 id=b at=20261224T180000 calendar=in-x title=Dinner place=Ana \
         start=\"2026-12-24T18:00\" end=\"2026-12-24T21:00\" notes=N url=\"\" repeat=\"FREQ=DAILY\" remind=10",
    );
    assert!(out.contains("+text-field in-notes value=N"), "{out}");
    assert!(out.contains("+segmented in-scope"), "{out}");
    // Two days later
    let out = t.send(
        "!pointerdown 1 days x=350 y=340 button=0 !pointermove 0 days x=550 y=340 \
         !pointerup 1 days x=550 y=340",
    );
    let expected = "scope=one start=2026-12-26T18:00 end=2026-12-26T21:00";
    assert!(out.contains(expected), "{out}");
    let out = t.send("!change 0 in-scope value=all !change 1 in-from-time value=5pm");
    assert!(
        out.contains("scope=all start=2026-12-26T17:00 end=2026-12-26T20:00"),
        "{out}"
    );
    let out = t.send("!change 2 in-repeat value=3");
    assert!(
        out.contains("repeat=\"FREQ=WEEKLY\"") || out.contains("repeat=FREQ=WEEKLY"),
        "{out}"
    );
    let out = t.send("!keydown 0 body key=Delete");
    assert!(
        out.contains("?remove") && out.contains("+source-list calendars"),
        "{out}"
    );
    let out = t.send("!dblclick 0 days x=20 y=20");
    assert!(
        out.contains("start=2026-11-30T09:00 end=2026-11-30T10:00 calendar=in-x"),
        "{out}"
    );
}

#[test]
fn a_week() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-week");
    assert!(out.contains("from=2026-12-21 to=2026-12-28"), "{out}");
    assert!(out.contains("scroll-to hours y=384"), "{out}");
    let seq = t.0.next;
    t.send(&format!(".events {seq} {EVENTS}"));
    // A scroll bar with its own space makes the days above the hours narrower, too.
    let bar = "pe-[16.0px]";
    let out = t.send("!resize 2 hours width=684 height=500");
    assert!(out.contains(bar), "{out}");
    let out = t.send("!resize 3 hours width=700 height=500");
    assert!(out.contains("+view names") && !out.contains(bar), "{out}");
    let column = (700.0 - draw::GUTTER) / 7.0;
    // From 9 to 10:30 on Tuesday
    let x = column * 1.5;
    let out = t.send(&format!(
        "!pointerdown 0 grid x={x} y=433 button=0 !pointermove 0 grid x={x} y=503 !pointerup 0 grid x={x} y=503"
    ));
    assert!(
        out.contains("start=2026-12-22T09:00 end=2026-12-22T10:30"),
        "{out}"
    );
    // The end of dinner, which is next to something else
    let x = column * 3.2;
    let out = t.send(&format!(
        "!pointerdown 1 grid x={x} y=1005 button=0 !pointermove 1 grid x={x} y=1055 !pointerup 1 grid x={x} y=1055"
    ));
    assert!(
        out.contains("start=2026-12-24T18:00 end=2026-12-24T22:00"),
        "{out}"
    );
    let out = t.send("!dblclick 0 above x=600 y=3");
    assert!(out.contains("start=2026-12-27 end=2026-12-28"), "{out}");
    let seq = t.0.next;
    let out = t.send(&format!(".put {seq} id=n"));
    assert!(
        out.contains("id=n") && out.contains(".focus in-title"),
        "{out}"
    );
}

#[test]
fn search_and_calendars() {
    let mut t = Test::new();
    let out = t.send("!input 0 find value=din");
    assert!(
        out.contains("text=din") && out.contains("+view results"),
        "{out}"
    );
    let seq = t.0.next;
    t.send(&format!(".events {seq} {EVENTS}"));
    let out = t.send("!click 0 result-1");
    assert!(out.contains("id=b"), "{out}");
    let out = t.send("!activate 0 menu-back !pointerdown 0 cal-0 button=0");
    assert!(out.contains(".set c:in-x hidden=true"), "{out}");
    let out =
        t.send("!pointerdown 0 cal-0 button=2 client-x=5 client-y=6 !activate 0 color-e5484d");
    assert!(out.contains("+popup cal-menu x=5 y=6"), "{out}");
    assert!(out.contains(".set c:in-x color=\"#e5484d\""), "{out}");
    let out = t.send("!open 0 main url=\"byo-calendar:2027-03-01\"");
    assert!(out.contains("content=\"March 2027\""), "{out}");
}

#[test]
fn new_events_are_in_the_calendar_used_last() {
    let mut t = Test::new();
    t.send("+calendar c:in-y label=Work color=\"#445566\" order=1");
    let out = t.send("!press 0 do-new");
    assert!(
        out.contains("?put") && out.contains("calendar=in-x"),
        "{out}"
    );
    t.send("!change 0 last value=in-y");
    let out = t.send("!press 1 do-new");
    assert!(out.contains("calendar=in-y"), "{out}");
}

#[test]
fn no_view_takes_the_place_of_the_app() {
    let (out, take) = test_out();
    let mut agenda = Agenda::new(out, "2026-12-24T10:20".parse().unwrap());
    agenda.open();
    let out = take();
    // Another type with the same ID would replace it, and it would be started again.
    assert!(out.contains("+app main "), "{out}");
    assert!(!out.contains("+view main "), "{out}");
}

#[test]
fn sharing_an_event() {
    let mut t = Test::new();
    assert!(!t.send("!activate 0 menu-share").contains("+share"));
    t.send("!pointerdown 0 days x=350 y=340 button=0 !pointerup 0 days x=350 y=340");
    let out = t.send("!activate 1 menu-share seat=c:s");
    assert!(
        out.contains("+share share parent=w title=Dinner text="),
        "{out}"
    );
    assert!(
        out.contains("Thursday, 24 December 2026, 18:00 – 21:00\\nAna"),
        "{out}"
    );
    assert!(t.send("!done 0 share").contains("-share share"));
    assert!(t.send("!press 0 do-share").contains("+share share"));
    t.send("!close 0 share");
}

#[test]
fn the_menu_of_an_event() {
    let mut t = Test::new();
    let press = "!pointerdown 0 days x=350 y=340 button=2 client-x=5 client-y=6 seat=c:s";
    let out = t.send(press);
    assert!(out.contains("+popup popup x=5 y=6 seat=c:s"), "{out}");
    let out = t.send("!activate 0 pop-share seat=c:s !close 0 popup");
    assert!(
        out.contains("+share share parent=w title=Dinner") && out.contains("-popup popup"),
        "{out}"
    );
}

#[test]
fn settings() {
    let mut t = Test::new();
    let out = t.send("!change 0 preference-view value=week");
    assert!(out.contains("?events"), "{out}");
    assert!(t.0.mode == Mode::Week);
    // Only when it begins
    t.send("!change 1 preference-view value=day");
    assert!(t.0.mode == Mode::Week);
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    let out = t.send("!change 2 preference-in-remind value=none");
    assert!(out.contains(".set preference-remind value=none"), "{out}");
    t.send("!change 3 preference-in-length value=30");
    let out = t.send("!close 0 preferences");
    assert!(out.contains("-app-window preferences"), "{out}");
    let out = t.send("!activate 1 menu-new");
    assert!(
        out.contains("start=2026-12-24T11:00 end=2026-12-24T11:30"),
        "{out}"
    );
    assert!(!out.contains("remind="), "{out}");
}

#[test]
fn a_month_in_a_narrow_window() {
    let mut t = Test::new();
    let out = t.send("!resize 2 body width=390 height=800 !resize 3 stage width=390 height=700");
    assert!(out.contains("+view week-0-0-dots"), "{out}");
    assert!(out.contains("content=December "), "{out}");
    // The 24th is chosen, with its events in a list.
    assert!(
        out.contains("+view at-day-1 ") && !out.contains("+view at-day-2 "),
        "{out}"
    );
    let height = draw::small_week(700.0);
    let tap = |x: f64, y: f64| {
        format!("!pointerdown 0 days x={x} y={y} button=0 !pointerup 0 days x={x} y={y}")
    };
    let out = t.send(&tap(20.0, height * 3.5));
    assert!(out.contains("content=Trip"), "{out}");
    assert!(t.0.day.day() == 21 && t.0.chosen.is_none());
    // To the side, there is the next month.
    let y = height;
    t.send(&format!(
        "!pointerdown 1 days x=300 y={y} button=0 !pointermove 1 days x=200 y={y} !pointerup 1 days x=200 y={y}"
    ));
    assert!(t.0.day.month() == 1);
    t.send("!press 0 do-previous");
    t.send(&tap(200.0, height * 3.5));
    let out = t.send("!click 0 at-day-1");
    assert!(
        out.contains("panes=sidebar") && out.contains("+text-field in-title"),
        "{out}"
    );
    let out = t.send("!press 1 do-back");
    assert!(out.contains("panes=content"), "{out}");
    let out = t.send("!press 2 do-calendars");
    assert!(
        out.contains("panes=sidebar") && out.contains("+source-list calendars"),
        "{out}"
    );
    assert!(t.send("!back 0 split").contains("panes=content"));
}

#[test]
fn a_week_in_a_narrow_window() {
    let mut t = Test::new();
    t.send("!resize 2 body width=390 height=800 !resize 3 stage width=390 height=700");
    let out = t.send("!press 0 do-week");
    assert!(out.contains("from=2026-12-24 to=2026-12-27"), "{out}");
    let out = t.send("!press 1 do-next");
    assert!(out.contains("from=2026-12-27 to=2026-12-30"), "{out}");
    // A finger scrolls, and doesn't draw events.
    let out = t.send(
        "!pointerdown 0 grid x=100 y=400 button=0 pointer-type=touch \
         !pointermove 0 grid x=100 y=500 pointer-type=touch !pointercancel 0 grid",
    );
    assert!(!out.contains("?put") && !out.contains("New Event"), "{out}");
}

#[test]
fn days_have_an_address() {
    let mut t = Test::new();
    let out = t.send("!navigate 0 split route=\"/day/2027-01-02\"");
    assert!(out.contains("from=2027-01-02 to=2027-01-03"), "{out}");
    assert!(out.contains("!ack navigate 0 handled=true"), "{out}");
    assert_eq!(t.0.route(), "/day/2027-01-02");
    for wrong in ["/day", "/year/2027-01-02", "/day/someday"] {
        let out = t.send(&format!("!navigate 1 split route=\"{wrong}\""));
        assert!(out.contains("!ack navigate 1 handled=false"), "{out}");
    }
    t.send("!navigate 2 split route=\"/\"");
    assert_eq!(t.0.route(), "/day/2026-12-24");
}

#[test]
fn a_place_from_the_map() {
    let mut t = Test::new();
    t.send("!pointerdown 0 days x=350 y=340 button=0 !pointerup 0 days x=350 y=340");
    let out = t.send(
        ".event 2 id=b at=20261224T180000 calendar=in-x title=Dinner place=Ana \
         start=\"2026-12-24T18:00\" end=\"2026-12-24T21:00\" notes=N url=\"\" repeat=\"\" remind=10",
    );
    assert!(out.contains("+button do-place"), "{out}");
    let out = t.send("!press 0 do-place");
    assert!(out.contains("+location-dialog where"), "{out}");
    let out = t.send("!close 0 where");
    assert!(out.contains("-location-dialog where"), "{out}");
    assert!(!out.contains("place="), "{out}");
    t.send("!press 1 do-place");
    let out = t.send(
        "!select 0 where latitude=38.7 longitude=-9.1 name=Rossio address=\"Lisboa, Portugal\"",
    );
    assert!(out.contains("place=\"Rossio, Lisboa, Portugal\""), "{out}");
    t.send("!press 2 do-place");
    let out = t.send("!select 1 where latitude=38.7 longitude=-9.1 name=\"\" address=\"\"");
    assert!(out.contains("place=\"38.7, -9.1\""), "{out}");
}
