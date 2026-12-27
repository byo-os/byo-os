use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    meter: Meter,
    take: Box<dyn Fn() -> String>,
    now: Instant,
    goes_on: bool,
}

fn start() -> (Test, String) {
    let (out, take) = test_out();
    let mut meter = Meter::new(out, "me".into());
    meter.open();
    let out = take();
    let test = Test {
        now: meter.next,
        meter,
        take: Box::new(take),
        goes_on: true,
    };
    (test, out)
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.goes_on &= self.meter.update(command, self.now);
        }
        self.meter.ask(self.now);
        (self.take)()
    }

    /// What there is to do some time later
    fn later(&mut self, millis: u64) -> String {
        self.now += Duration::from_millis(millis);
        self.send("")
    }

    /// Answer the last question: everything has this color.
    fn answer(&mut self, color: &str, x: i64, time: u32) -> String {
        let pixels = color.repeat((SIZE * SIZE) as usize);
        let seq = self.meter.requests;
        self.send(&format!(
            ".pixels {seq} x={x} y=8 size={SIZE} scale=1 time={time} pixels={pixels}"
        ))
    }
}

#[track_caller]
fn has_part(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

/// With a blue screen
fn blue() -> Test {
    let (mut t, _) = start();
    t.send("+capture-tool capture:capture colors pixels");
    t.answer("3366cc", 5, 1);
    t
}

#[test]
fn the_window() {
    let (mut t, out) = start();
    has_part(&out, "+app-window w title=\"Color Meter\"");
    has_part(&out, "+menu-item menu-copy");
    has_part(&out, "#observe clipboard");
    has_part(&t.send("!ping 0 _"), "!ack ping 0 handled=true");
    assert!(t.goes_on);
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn it_asks_only_if_someone_looks() {
    let (mut t, _) = start();
    assert!(!t.later(1000).contains("?pixels"));
    let out = t.send("+capture-tool capture:capture colors pixels");
    has_part(&out, "?pixels 1 capture:capture size=17");
    // One after the other, and not too often
    assert!(!t.later(1000).contains("?pixels"));
    let out = t.answer("3366cc", 5, 77);
    has_part(&out, "content=\"#3366cc\"");
    has_part(
        &out,
        "?pixels 2 capture:capture size=17 since=77 last=\"5 8\"",
    );
    let out = t.answer("3366cc", 5, 78);
    assert!(!out.contains("@view") && !out.contains("?pixels"), "{out}");
    has_part(&t.later(70), "?pixels 3");
    // Nothing while it is hidden
    t.send("!configure 0 w minimized");
    t.answer("ff0000", 5, 79);
    assert!(!t.later(1000).contains("?pixels"));
    assert!(!t.meter.is_watching());
    has_part(&t.send("!configure 1 w active"), "?pixels 4");
}

#[test]
fn problems() {
    let (mut t, _) = start();
    t.send("+capture-tool capture:capture colors pixels");
    let out = t.send(".pixels 1 error=locked");
    has_part(&out, "The screen is locked");
    assert!(!t.later(500).contains("?pixels"));
    has_part(&t.later(600), "?pixels 2");
    // The same as before that is no news, but that it can be seen again is.
    has_part(&t.answer("3366cc", 5, 1), "5, 8");
    has_part(&t.later(70), "?pixels 3");
    let seq = t.meter.requests;
    t.send(&format!(".pixels {seq} error=locked"));
    t.later(1100);
    has_part(&t.answer("3366cc", 5, 2), "5, 8");
    let out = t.send("-capture-tool capture:capture");
    assert!(!out.contains("?pixels"));
    assert!(!t.later(9999).contains("?pixels"));
}

#[test]
fn it_stays_where_it_is() {
    let mut t = blue();
    t.now += EACH;
    let out = t.send("!keydown 0 body key=x mod-ctrl mod-alt");
    has_part(&out, "?pixels");
    has_part(&out, " x=5 ");
    assert!(!out.contains(" y="), "{out}");
    has_part(&out, "(locked)");
    t.now += EACH;
    let out = t.send("!keydown 1 body key=ArrowRight mod-shift");
    has_part(&out, " x=15 ");
    // Only what is locked can be moved.
    has_part(
        &t.send("!keydown 2 body key=ArrowDown"),
        "!ack keydown 2 handled=false",
    );
    t.send("!activate 0 menu-lock");
    assert_eq!(t.meter.lock, (Some(15), Some(8)));
    t.send("!activate 1 menu-lock");
    assert_eq!(t.meter.lock, (None, None));
}

#[test]
fn copying() {
    let mut t = blue();
    let out = t.send("!keydown 0 body key=c mod-ctrl seat=c:s");
    has_part(&out, "+clipboard copy1");
    has_part(&out, "label=Copied");
    let out = t.send("?paste 4 me:copy1 type=text/plain");
    has_part(&out, "text=\"#3366cc\"");
    has_part(&t.send("!change 0 notation value=hsl"), ".set set-notation");
    let out = t.send("!press 0 do-copy seat=c:s");
    has_part(&out, "-clipboard copy1");
    has_part(
        &t.send("?paste 5 me:copy2 type=text/plain"),
        "hsl(220 60% 50%)",
    );
    // Our own object comes back, which changes nothing.
    t.send("+clipboard me:copy2 types=text/plain");
    has_part(&t.send("?paste 6 me:copy2 type=text/plain"), "hsl");
    // The same as a picture
    let out = t.send("!keydown 1 body key=c mod-ctrl mod-alt");
    has_part(&out, "types=image/png");
    // How each PNG begins
    has_part(&t.send("?paste 7 me:copy3 type=image/*"), "iVBORw0KGgo");
    let out = t.send("+clipboard other:x types=text/plain");
    has_part(&out, "-clipboard copy3");
}

#[test]
fn held_colors_and_their_contrast() {
    let mut t = blue();
    has_part(&t.send("!keydown 0 body key=k mod-ctrl"), "Hold two colors");
    let out = t.send("!keydown 1 body key=\" \"");
    has_part(&out, "+view held-1");
    has_part(&out, "+state kept colors=\"#3366cc\"");
    t.now += EACH;
    t.send("");
    t.answer("ffffff", 6, 2);
    let out = t.send("!press 0 do-hold");
    has_part(&out, "5.4 : 1");
    has_part(&out, "Good for text");
    assert_eq!(
        t.meter.pair().map(|(a, b)| (a.number, b.number)),
        Some((2, 1))
    );
    t.send("!press 1 do-swap");
    assert_eq!(t.meter.pair, (1, 2));
    let out = t.send("!press 2 drop-1");
    has_part(&out, "-view held-1");
    has_part(&out, "Hold two colors");
    t.send("!activate 0 menu-clear");
    assert!(t.meter.held.is_empty());
    // After a crash
    t.send("+state kept colors=\"#112233 #445566\"");
    assert_eq!(t.meter.held.len(), 2);
}

#[test]
fn colors_of_the_panel() {
    let mut t = blue();
    let out = t.send("!press 0 do-colors");
    has_part(
        &out,
        "+color-dialog colors parent=w title=Colors value=\"#3366cc\"",
    );
    t.send("!change 0 colors value=\"#ff0000\"");
    t.send("!change 1 colors value=\"#00ff00\"");
    assert_eq!(t.meter.held.len(), 1);
    assert_eq!(t.meter.held[0].color, [0, 255, 0, 255]);
    has_part(&t.send("!close 0 colors"), "-color-dialog colors");
}

#[test]
fn sizes_and_settings() {
    let mut t = blue();
    let out = t.send("!keydown 0 body key=\"+\" mod-ctrl");
    has_part(&out, ".set set-aperture value=3");
    has_part(&out, "+select aperture");
    t.send("!change 0 set-aperture value=15");
    assert_eq!(t.meter.aperture, 15);
    has_part(
        &t.send("!keydown 1 body key=\"+\" mod-ctrl"),
        "!ack keydown 1 handled=false",
    );
    t.send("!change 1 set-aperture value=4");
    assert_eq!(t.meter.aperture, 1);
}

#[test]
fn sharing() {
    let mut t = blue();
    let out = t.send("!activate 0 menu-share seat=c:s");
    has_part(&out, "+share share parent=w text=\"#3366cc\" seat=c:s");
    has_part(&t.send("!done 0 share"), "-share share");
}
