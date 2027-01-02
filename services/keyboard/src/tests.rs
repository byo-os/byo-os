use std::time::{Duration, Instant};

use byo::parser::parse;

use crate::service::Service;
use crate::words::Library;

struct Test<F> {
    service: Service,
    take: F,
    now: Instant,
    seq: u64,
}

/// On a phone, with nothing in the focus yet
fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let library = Library::new(Box::new(|_| ()), None);
    let mut service = Service::new(out, String::new(), "en_US.UTF-8".to_owned(), library);
    service.start();
    let mut test = Test {
        service,
        take,
        now: Instant::now(),
        seq: 0,
    };
    test.send("+appearance settings:look color-scheme=dark device=phone");
    test.send("!resize 0 screen width=390 height=844");
    test
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.service.update(parse(payload).unwrap(), self.now);
        self.service.draw();
        (self.take)()
    }

    fn set(&mut self, key: &str, value: &str) -> String {
        self.send(&format!("!change 0 set-{key} value=\"{value}\""))
    }

    /// Time passes, and what is due happens.
    fn wait(&mut self, millis: u64) -> String {
        let end = self.now + Duration::from_millis(millis);
        let mut out = String::new();
        while let Some(at) = self.service.next().filter(|at| *at <= end) {
            self.now = at.max(self.now);
            self.service.wait(self.now);
            self.service.draw();
            out += &(self.take)();
        }
        self.now = end;
        out
    }

    fn focus(&mut self, props: &str) -> String {
        self.send(&format!(
            "!focus 0 screen-ime target=text:f1-root seat=c:s {props}"
        ))
    }

    /// The field says what is before the caret.
    fn say(&mut self, before: &str) -> String {
        self.say_more(before, "")
    }

    fn say_more(&mut self, before: &str, more: &str) -> String {
        let asked = self.wait(100);
        let (_, rest) = asked.rsplit_once("?text-context ").expect("it asks");
        let seq = rest.split(' ').next().unwrap();
        self.send(&format!(
            ".text-context {seq} before=\"{before}\" selected='' after='' caret=text:t1 caret-index=0 multiline for=app:f1 {more}"
        ))
    }

    fn pointer(&mut self, kind: &str, finger: u32, at: (f64, f64)) -> String {
        self.seq += 1;
        let (seq, (x, y)) = (self.seq, at);
        self.send(&format!(
            "!pointer{kind} {seq} pad x={x:.1} y={y:.1} button=0 pointer-id={finger} pointer-type=touch seat=c:s"
        ))
    }

    fn at(&self, id: &str) -> (f64, f64) {
        self.service.place_of(id)
    }

    fn tap(&mut self, id: &str) -> String {
        let at = self.at(id);
        self.pointer("down", 1, at) + &self.pointer("up", 1, at)
    }

    fn type_in(&mut self, text: &str) -> String {
        text.chars()
            .map(|c| match c {
                ' ' => self.tap("space"),
                c => self.tap(&c.to_string()),
            })
            .collect()
    }
}

/// What was typed: the texts of all keys that were pressed, and the names of those without one
fn typed(out: &str) -> String {
    let keys = out.split(".keydown screen-keys ").skip(1);
    keys.map(|rest| {
        let line = rest.split(['\n', '\x1b']).next().unwrap();
        let part = |name: &str| {
            let (_, rest) = line.split_once(&format!("{name}="))?;
            let quoted = rest.strip_prefix('"').and_then(|r| r.split('"').next());
            quoted.or(rest.split(' ').next()).map(str::to_owned)
        };
        match part(" text") {
            Some(text) => text,
            None => format!("<{}>", part("key").unwrap()),
        }
    })
    .collect()
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn it_comes_with_the_focus_and_leaves_with_it() {
    let mut t = start();
    let out = t.focus("");
    has(&out, "+reserve space bottom=273 keyboard");
    has(
        &out,
        "translate-y=0 transition=\"translate-y physics-spring",
    );
    has(&out, "@keyboard screen-keys seat=c:s");
    let out = t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    // The next field may get it at once.
    lacks(&out, "-reserve");
    let out = t.focus("");
    lacks(&out, "reserve");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    let out = t.wait(200);
    has(&out, "-reserve space");
    has(&out, "translate-y=273");
}

#[test]
fn not_everyone_needs_it() {
    let mut t = start();
    t.send("@appearance settings:look ~device");
    lacks(&t.focus(""), "reserve");
    has(&t.focus("touch"), "+reserve");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.wait(200);
    t.set("show", "always");
    has(&t.focus(""), "+reserve");
    let out = t.set("show", "never");
    has(&out, "-reserve space");
    has(&out, "-ime screen-ime");
    // Then nothing is between the keys and the apps.
    lacks(&t.focus("touch"), "reserve");
    has(&t.set("show", "auto"), "+ime screen-ime on-screen");
}

/// A phone that is connected to a monitor
const DOCKED: &str = "+screen c:phone x=5000 y=0 width=390 height=844 device=phone \
                      +screen c:big x=0 y=0 width=1920 height=1080 main \
                      +appearance settings:look color-scheme=dark";

/// The answer to the last question where something is
fn is_at(out: &str, x: u32) -> String {
    let (_, rest) = out.rsplit_once("?measure ").expect("it asks where that is");
    let seq = rest.split(' ').next().unwrap();
    format!(".measure {seq} x={x} y=100 width=200 height=30")
}

#[test]
fn it_is_only_on_the_phone_next_to_a_monitor() {
    let mut t = start();
    t.send(DOCKED);
    t.send("!resize 1 screen width=1920 height=1080");
    // Nobody needs it on the monitor.
    let out = t.focus("");
    lacks(&out, "reserve");
    let out = t.send(&is_at(&out, 300));
    lacks(&out, "reserve");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.wait(200);
    // Nor what is on a page that isn't shown.
    let out = t.focus("");
    lacks(&t.send(&format!("{} hidden", is_at(&out, 5050))), "reserve");
    t.send("!blur 1 screen-ime target=text:f1-root seat=c:s");
    t.wait(200);
    // On the phone, it is as large as on any other.
    let out = t.focus("");
    lacks(&out, "reserve");
    let out = t.send(&is_at(&out, 5050));
    has(&out, "+reserve space bottom=273 keyboard screen=c:phone");
    has(&out, "@view all screen=c:phone");
    has(&out, "@view screen screen=c:phone");
    // The window goes to the monitor.
    let out = t.send("@window-info w:i screen=c:big ~device") + &t.wait(700);
    let out = t.send(&is_at(&out, 300));
    has(&out, "-reserve space");
    has(&out, "translate-y=357 transition=none");
    // A finger can still bring it there.
    let out = t.focus("touch");
    let out = t.send(&is_at(&out, 300));
    has(&out, "+reserve space bottom=357 keyboard screen=c:big");
    // The monitor is unplugged.
    let out = t.send("-screen c:big @appearance settings:look device=phone");
    has(&out, "+reserve space bottom=273 keyboard");
    lacks(&out, "screen=c:");
    has(&out, "@view all ~screen");
}

#[test]
fn monitors_next_to_each_other_change_nothing() {
    let mut t = start();
    t.send("+screen c:a width=800 height=600 main +screen c:b x=800 width=800 height=600");
    let out = t.focus("");
    lacks(&out, "?measure");
    has(&out, "+reserve space bottom=273 keyboard");
    lacks(&out, "screen=c:");
}

#[test]
fn a_real_keyboard_hides_it() {
    let mut t = start();
    t.focus("");
    let key = |key: &str, more: &str| {
        format!("!keydown 0 screen-ime key={key} code=X target=text:f1-root keyboard={more}")
    };
    // Its own keys, and those for the volume
    lacks(
        &t.send(&key("a", "keyboard:screen-keys text=a")),
        "-reserve",
    );
    lacks(
        &t.send(&key("AudioVolumeUp", "compositor:keyboard")),
        "-reserve",
    );
    let out = t.send(&key("a", "compositor:keyboard text=a"));
    has(&out, "-reserve space");
    has(&out, "!ack keydown 0 handled=false");
    // The next field is for the real one, too, until someone touches one.
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    lacks(&t.focus(""), "+reserve");
    has(&t.focus("touch"), "+reserve");
}

#[test]
fn hiding_it_by_hand() {
    let mut t = start();
    t.focus("");
    has(&t.tap("hide"), "-reserve space");
    // The field still has the focus, and someone touches it again.
    has(&t.focus("touch"), "+reserve space");
}

#[test]
fn typing() {
    let mut t = start();
    t.focus("");
    let down = t.pointer("down", 1, t.at("q"));
    // Nobody else gets the finger from now on, and nothing is typed yet.
    has(&down, "handled=true capture");
    lacks(&down, ".keydown");
    has(&down, "skin-keyboard-key-pressed");
    has(&down, "skin-keyboard-preview");
    let up = t.pointer("up", 1, t.at("q"));
    has(
        &up,
        ".keydown screen-keys key=q code=KeyQ text=q\n.keyup screen-keys key=q code=KeyQ",
    );
    // One still sees it for a moment.
    lacks(&up, "-view over-");
    has(&t.wait(100), "-view over-");
    // Nothing of that is about the focus.
    lacks(&(down + &up), ".focus");
    assert_eq!(typed(&t.type_in("a b")), "a b");
    assert_eq!(typed(&t.tap("return")), "<Enter>");
}

#[test]
fn two_thumbs() {
    let mut t = start();
    t.focus("");
    let (h, i) = (t.at("h"), t.at("i"));
    t.pointer("down", 1, h);
    // The first one counts as soon as the second one is there.
    assert_eq!(typed(&t.pointer("down", 2, i)), "h");
    assert_eq!(typed(&t.pointer("up", 1, h)), "");
    assert_eq!(typed(&t.pointer("up", 2, i)), "i");
    // Whoever slides to the next key means that one.
    t.pointer("down", 1, h);
    t.pointer("move", 1, t.at("j"));
    assert_eq!(typed(&t.pointer("up", 1, t.at("j"))), "j");
    // Something else has taken it.
    t.pointer("down", 1, h);
    t.send("!pointercancel 0 pad pointer-id=1");
    assert_eq!(typed(&t.pointer("up", 1, h)), "");
}

#[test]
fn shift() {
    let mut t = start();
    t.focus("purpose=email");
    t.tap("shift");
    assert_eq!(typed(&t.type_in("A")), "A");
    assert_eq!(typed(&t.type_in("b")), "b");
    // Twice for more of them
    t.wait(1000);
    t.tap("shift");
    has(&t.tap("shift"), "content=⇪");
    assert_eq!(typed(&t.type_in("AB")), "AB");
    t.tap("shift");
    assert_eq!(typed(&t.type_in("c")), "c");
    // Held by one finger, while another one types
    t.wait(1000);
    let shift = t.at("shift");
    t.pointer("down", 2, shift);
    assert_eq!(typed(&t.type_in("DE")), "DE");
    t.pointer("up", 2, shift);
    assert_eq!(typed(&t.type_in("f")), "f");
    // From Shift to a letter with the same finger
    t.wait(1000);
    t.pointer("down", 1, shift);
    let g = t.at("G");
    t.pointer("move", 1, g);
    assert_eq!(typed(&t.pointer("up", 1, g)), "G");
    assert_eq!(typed(&t.type_in("h")), "h");
}

#[test]
fn sentences() {
    let mut t = start();
    t.focus("");
    t.say("");
    assert_eq!(typed(&t.type_in("Hi")), "Hi");
    // Two spaces end it, and the next one begins.
    assert_eq!(typed(&t.type_in(" ")), " ");
    assert_eq!(typed(&t.type_in(" ")), "<Backspace>. ");
    assert_eq!(typed(&t.type_in("Ok")), "Ok");
    // The caret is somewhere else now.
    t.say("In the middle ");
    assert_eq!(typed(&t.type_in("o")), "o");
    // Someone doesn't want it.
    t.say("");
    t.tap("shift");
    assert_eq!(typed(&t.type_in("i")), "i");
    // These two take a while, so it is no full stop.
    t.type_in(" ");
    t.wait(500);
    assert_eq!(typed(&t.type_in(" ")), " ");

    t.set("capitals", "false");
    t.set("full-stops", "false");
    t.say("");
    assert_eq!(typed(&t.type_in("so  ")), "so  ");
}

#[test]
fn names_and_codes_have_other_capitals() {
    let mut t = start();
    let asks = |t: &mut Test<_>, capitals: &str| {
        t.focus("");
        let asked = t.wait(1100);
        let (_, rest) = asked.rsplit_once("?text-context ").expect("it asks");
        let seq = rest.split(' ').next().unwrap();
        t.send(&format!(
            ".text-context {seq} before='' selected='' after='' capitals={capitals}"
        ));
    };
    asks(&mut t, "words");
    assert_eq!(typed(&t.type_in("Ana Le")), "Ana Le");
    asks(&mut t, "characters");
    assert_eq!(typed(&t.type_in("AB")), "AB");
}

#[test]
fn nothing_is_corrected_in_other_fields() {
    let mut t = start();
    // One that doesn't say what is in it, such as a terminal
    t.focus("");
    let asked = t.wait(100);
    let (_, rest) = asked.rsplit_once("?text-context ").unwrap();
    let seq = rest.split(' ').next().unwrap().to_owned();
    let out = t.send(&format!(".text-context {seq} error=unhandled"));
    has(&out, ".reveal text:f1-root");
    assert_eq!(typed(&t.type_in("ls  ")), "ls  ");
}

#[test]
fn backspace_gets_faster() {
    let mut t = start();
    t.focus("");
    let at = t.at("backspace");
    // At once
    let out = t.pointer("down", 1, at);
    has(&out, ".keydown screen-keys key=Backspace code=Backspace\n");
    let first = typed(&t.wait(1000)).matches("<Backspace>").count();
    let second = typed(&t.wait(1000)).matches("<Backspace>").count();
    assert!(first >= 4 && second > first * 2, "{first} {second}");
    let out = t.pointer("up", 1, at);
    has(&out, ".keyup screen-keys key=Backspace");
    assert_eq!(typed(&t.wait(1000)), "");
}

#[test]
fn other_letters_when_held() {
    let mut t = start();
    t.set("layouts", "fr");
    t.focus("purpose=email");
    let e = t.at("e");
    t.pointer("down", 1, e);
    has(&t.wait(500), "+view popup");
    // The letter itself comes first.
    t.pointer("move", 1, (e.0 + 25.0, e.1 - 50.0));
    let out = t.pointer("up", 1, (e.0 + 25.0, e.1 - 50.0));
    assert_eq!(typed(&out), "é");
    has(&out, "-view popup");
    t.pointer("down", 1, e);
    t.wait(500);
    assert_eq!(typed(&t.pointer("up", 1, e)), "e");
    // At the side of the screen, the letter is still the one below the finger.
    let o = t.at("o");
    t.pointer("down", 1, o);
    t.wait(500);
    assert_eq!(typed(&t.pointer("up", 1, o)), "o");
    // Not for a letter without any
    t.pointer("down", 1, t.at("x"));
    lacks(&t.wait(500), "popup");
    assert_eq!(typed(&t.pointer("up", 1, t.at("x"))), "x");
}

#[test]
fn moving_the_caret() {
    let mut t = start();
    t.focus("");
    t.say("some text");
    let at = t.at("space");
    t.pointer("down", 1, at);
    // The letters are gone meanwhile.
    has(&t.wait(500), "-text key-");
    let out = t.pointer("move", 1, (at.0 - 20.0, at.1));
    let step = ".move text:f1-root by=character to=left seat=c:s";
    assert_eq!(out.matches(step).count(), 2, "{out}");
    let out = t.pointer("move", 1, (at.0 - 20.0, at.1 + 25.0));
    has(&out, ".move text:f1-root by=row to=forward");
    // It isn't a space any more.
    assert_eq!(typed(&t.pointer("up", 1, at)), "");
    // Something that has no such messages gets arrows.
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.focus("");
    t.pointer("down", 1, at);
    t.wait(390);
    let out = t.pointer("move", 1, (at.0 + 10.0, at.1 + 50.0));
    assert_eq!(typed(&out), "<ArrowRight>");
}

#[test]
fn numbers_and_signs() {
    let mut t = start();
    t.focus("");
    t.tap("other");
    assert_eq!(typed(&t.type_in("12?")), "12?");
    t.tap("page");
    assert_eq!(typed(&t.type_in("€")), "€");
    // Words go on after a space.
    t.tap("space");
    assert_eq!(typed(&t.type_in("a")), "a");
    // Only one, without going there
    let other = t.at("other");
    t.pointer("down", 1, other);
    let five = t.at("5");
    t.pointer("move", 1, five);
    assert_eq!(typed(&t.pointer("up", 1, five)), "5");
    assert_eq!(typed(&t.type_in("b")), "b");
}

#[test]
fn passwords() {
    let mut t = start();
    t.focus("purpose=password");
    let q = t.at("q");
    let out = t.pointer("down", 1, q) + &t.wait(100);
    lacks(&out, "preview");
    lacks(&out, "pressed");
    // Nobody asks what is in it.
    lacks(&out, "?text-context");
    has(&out, ".reveal text:f1-root");
    let out = t.pointer("up", 1, q);
    assert_eq!(typed(&out), "q");
    lacks(&out, "over-");
}

#[test]
fn return_says_what_it_does() {
    let mut t = start();
    has(&t.focus("purpose=search"), "content=Search");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    has(&t.focus("purpose=url"), "content=Go");
    assert_eq!(typed(&t.type_in("a")), "a");
    let com = t.at(".com");
    t.pointer("down", 1, com);
    let out = t.pointer("up", 1, com);
    has(&out, "key=Unidentified text=\".com\"");
}

#[test]
fn languages() {
    let mut t = start();
    t.focus("");
    // There is only one, so nothing to change.
    assert!(!t.service.has_key("globe"));
    t.set("layouts", "en\\nde");
    has(&t.tap("globe"), "content=Deutsch");
    assert_eq!(typed(&t.type_in("zü")), "zü");
    // All of them, when it is held
    let at = t.at("globe");
    t.pointer("down", 1, at);
    let out = t.wait(500);
    has(&out, "content=English");
    t.pointer("move", 1, (at.0, at.1 - 90.0));
    t.pointer("up", 1, (at.0, at.1 - 90.0));
    assert!(!t.service.has_key("ü"));
}

#[test]
fn the_language_of_the_desktop() {
    let mut t = start();
    t.send("+system-language hardware:language language=fr_FR.UTF-8");
    let out = t.focus("");
    has(&out, "content=q");
    assert!(t.at("a").0 < t.at("z").0 && t.at("q").1 > t.at("a").1);
    // What someone has chosen counts more.
    t.set("layouts", "en");
    assert!(t.at("q").1 < t.at("a").1);
}

#[test]
fn input_methods() {
    let mut t = start();
    // In any order
    t.send("+input-source input:source-1 seat=c:s source=japanese");
    t.send("+input-methods input:methods available=x chosen=\"abc\\njapanese\\nkorean\"");
    let out = t.focus("");
    // What it offers goes above the keys.
    has(&out, "candidates=44");
    has(&out, "content=日本語");
    t.say("");
    // It doesn't begin with a capital letter, and a second space means the next candidate.
    assert_eq!(typed(&t.type_in("ka  ")), "ka  ");
    let out = t.tap("globe");
    has(&out, ".use input:methods source=korean seat=c:s");
    t.send("@input-source input:source-1 source=korean");
    let out = t.tap("ㅂ");
    has(&out, "key=q code=KeyQ text=q");
    t.tap("shift");
    let out = t.tap("ㅃ");
    has(&out, "key=Q code=KeyQ mod-shift text=Q");
    let out = t.tap("globe");
    has(&out, ".use input:methods source=abc");
    lacks(&out, "candidates");
    // Someone has changed it in the menu bar.
    t.send("@input-source input:source-1 source=japanese");
    has(&t.tap("globe"), "source=korean");
    // They never get passwords, so the keys are what they say.
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.focus("purpose=password");
    assert!(t.service.has_key("q"));
    // Nobody else can say that.
    t.send("+input-methods app:methods chosen=zhuyin");
    assert!(!t.service.has_key("ㄅ"));
}

#[test]
fn accents_for_real_keyboards() {
    let mut t = start();
    t.send("+input-methods input:methods available=x chosen=\"abc\\nus-international\\nkorean\"");
    t.send("+input-source input:source-1 seat=c:s source=korean");
    t.focus("");
    t.say("");
    assert!(t.service.has_key("ㅂ"));
    // The letters are the same, so the globe has them only once.
    t.send("@input-source input:source-1 source=us-international");
    assert!(!t.service.has_key("ㅂ"));
    has(&t.tap("globe"), "source=korean");
    has(&t.tap("globe"), "source=abc");
    // Without the other one, it is what one goes back to.
    t.send("@input-methods input:methods chosen=\"us-international\\nkorean\"");
    t.send("@input-source input:source-1 source=korean");
    has(&t.tap("globe"), "source=us-international");
    // Sentences still begin with a capital letter.
    let mut t = start();
    t.send("+input-methods input:methods available=x chosen=us-international");
    t.focus("");
    t.say("");
    assert!(t.service.has_key("Q"));
}

#[test]
fn emoji() {
    let mut t = start();
    t.focus("");
    t.say("");
    let out = t.tap("emoji");
    has(&out, "+view emoji");
    has(&out, "focus-over");
    has(&out, "category=recent sideways=");
    has(&t.tap("🍔"), "category=emoji-food");
    let out = t.send("!open 0 characters text=🍕 name=Pizza");
    has(&out, ".text text:f1-root text=🍕 seat=c:s");
    // The view of the emoji may have got the focus, which the next key needs elsewhere.
    has(&out, ".focus text:f1-root seat=c:s");
    has(&t.tap("backspace"), ".focus text:f1-root");
    let out = t.tap("letters");
    has(&out, "-view emoji");
}

#[test]
fn all_categories_are_there() {
    // As in `services/characters`
    let known = include_str!("../../characters/CHARACTERS.md");
    for (id, _) in crate::board::CATEGORIES {
        assert!(known.contains(&format!("`{id}`")), "{id}");
    }
}

/// On a desktop, with the panel
fn start_desk() -> (Test<impl Fn() -> String>, String) {
    let mut t = start();
    t.send("@appearance settings:look ~device");
    t.send("!resize 1 screen width=1440 height=900");
    let out = t.set("panel", "true");
    (t, out)
}

impl<F: Fn() -> String> Test<F> {
    fn desk(&mut self, kind: &str, code: &str) -> String {
        let (x, y) = self.service.desk.place_of(code, &self.service.around());
        self.seq += 1;
        let seq = self.seq;
        self.send(&format!(
            "!pointer{kind} {seq} desk-pad x={x:.1} y={y:.1} button=0 pointer-id=1 seat=c:s"
        ))
    }

    fn hit(&mut self, code: &str) -> String {
        self.desk("down", code) + &self.desk("up", code)
    }
}

#[test]
fn shift_that_stays_selects_with_arrows() {
    // On a phone, where nothing else is Shift, and on the large keys, where Caps Lock isn't
    let mut t = start();
    t.focus("");
    t.set("arrows", "true");
    t.tap("shift");
    t.tap("shift");
    for _ in 0..2 {
        has(&t.tap("left"), "key=ArrowLeft code=ArrowLeft mod-shift");
    }
    t.tap("shift");
    lacks(&t.tap("left"), "mod-shift");
    let (mut t, _) = start_desk();
    t.focus("");
    t.hit("ShiftLeft");
    t.hit("ShiftLeft");
    for _ in 0..2 {
        has(
            &t.hit("ArrowLeft"),
            "key=ArrowLeft code=ArrowLeft mod-shift",
        );
    }
    t.hit("ShiftLeft");
    t.hit("CapsLock");
    lacks(&t.hit("ArrowLeft"), "mod-shift");
}

#[test]
fn a_panel_with_all_keys() {
    let (mut t, out) = start_desk();
    has(&out, "+floating-panel keys-panel title=Keyboard width=660");
    has(&out, "+view desk-key-KeyQ ");
    has(&out, "status=active");
    lacks(&out, "desk-key-F1 ");
    has(&t.set("function-keys", "true"), "+view desk-key-F1 ");
    // The other one isn't needed then, not even for a finger.
    let out = t.focus("");
    lacks(&out, "reserve");
    let out = t.desk("down", "KeyA");
    has(&out, "!ack pointerdown 1 handled=true capture");
    assert_eq!(typed(&out), "a");
    // It is held.
    assert!(typed(&t.wait(1000)).starts_with("aaa"));
    has(&t.desk("up", "KeyA"), ".keyup screen-keys key=a code=KeyA");
    assert_eq!(typed(&t.wait(1000)), "");
    assert_eq!(typed(&t.hit("ArrowLeft")), "<ArrowLeft>");
    // Next to the keys, one moves the panel.
    let out = t.send("!pointerdown 90 desk-pad x=-6 y=-6 button=0 pointer-id=1 seat=c:s");
    has(&out, "!ack pointerdown 90 handled=false");
    let out = t.send("!close 0 keys-panel");
    has(&out, "-floating-panel keys-panel");
    has(&out, ".set set-panel value=false");
    has(&out, "status=passive");
}

#[test]
fn keys_that_stay_for_the_next_one() {
    let (mut t, _) = start_desk();
    t.focus("");
    let out = t.hit("ShiftLeft");
    has(
        &out,
        ".keydown screen-keys key=Shift code=ShiftLeft mod-shift",
    );
    has(&out, "content=Q");
    let out = t.hit("KeyQ");
    has(&out, "key=Q code=KeyQ mod-shift text=Q");
    has(&out, ".keyup screen-keys key=Shift code=ShiftLeft");
    assert_eq!(typed(&t.hit("KeyQ")), "q");
    // Twice for all, until the third time
    t.hit("ControlLeft");
    t.hit("ControlLeft");
    for _ in 0..2 {
        let out = t.hit("KeyC");
        has(&out, "key=c code=KeyC mod-ctrl");
        lacks(&out, "text=c");
    }
    has(&t.hit("ControlLeft"), ".keyup screen-keys key=Control");
    assert_eq!(typed(&t.hit("KeyC")), "c");
    t.hit("CapsLock");
    assert_eq!(typed(&(t.hit("KeyA") + &t.hit("Digit1"))), "A1");
    // Nothing stays pressed without it.
    t.hit("MetaLeft");
    has(&t.set("panel", "false"), ".keyup screen-keys key=Meta");
}

#[test]
fn accents_wait_for_a_letter() {
    let (mut t, _) = start_desk();
    t.set("layouts", "de");
    t.focus("");
    let out = t.hit("Equal");
    assert_eq!(typed(&out), "");
    has(&out, "content=é");
    assert_eq!(typed(&t.hit("KeyE")), "é");
    t.hit("Equal");
    assert_eq!(typed(&t.hit("Space")), "´");
    t.hit("Equal");
    assert_eq!(typed(&(t.hit("Backspace") + &t.hit("KeyE"))), "e");
    t.hit("AltRight");
    assert_eq!(typed(&(t.hit("KeyQ") + &t.hit("KeyQ"))), "@q");
}

#[test]
fn real_keys_look_pressed_but_not_for_passwords() {
    let (mut t, _) = start_desk();
    t.focus("");
    let out = t.send("!keydown 1 screen-ime key=a code=KeyA text=a keyboard=c:usb seat=c:s");
    has(&out, "+view desk-key-KeyA ");
    has(&out, "skin-keyboard-key-pressed");
    let out = t.send("!keyup 1 screen-ime key=a code=KeyA keyboard=c:usb seat=c:s");
    has(&out, "+view desk-key-KeyA ");
    lacks(&out, "skin-keyboard-key-pressed");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.focus("purpose=password");
    let out = t.send("!keydown 2 screen-ime key=a code=KeyA text=a keyboard=c:usb seat=c:s");
    lacks(&out, "desk-key-");
    let out = t.desk("down", "KeyB");
    assert_eq!(typed(&out), "b");
    lacks(&out, "desk-key-");
}

#[test]
fn the_panel_can_be_larger() {
    let (mut t, _) = start_desk();
    t.send("!pointerdown 50 desk-grip client-x=1000 button=0 pointer-id=1");
    // It is in the middle, so the other side moves, too.
    let out = t.send("!pointermove 51 desk-grip client-x=1050 pointer-id=1");
    has(&out, "width=760");
    let out = t.send("!pointerup 52 desk-grip client-x=1050 pointer-id=1");
    has(&out, ".set set-panel-width value=760");
}

#[test]
fn a_phone_has_no_panel() {
    let mut t = start();
    let out = t.set("panel", "true");
    lacks(&out, "floating-panel");
    lacks(&out, "tray-item");
    has(&t.focus(""), "+reserve space");
}

#[test]
fn addresses_have_latin_letters() {
    let mut t = start();
    t.set("layouts", "ru");
    t.focus("");
    assert!(t.service.has_key("ж"));
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.focus("purpose=email");
    assert!(t.service.has_key("q") && !t.service.has_key("ж"));
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.focus("");
    assert!(t.service.has_key("ж"));
}

// -- Words ------------------------------------------------------------------------------------

/// A few English words, the most common ones first
fn with_words() -> Test<impl Fn() -> String> {
    let mut t = start();
    let words = [
        "the", "hello", "help", "held", "good", "home", "gone", "morning", "world", "pizza",
        "word", "in",
    ];
    let counts: String = (words.iter().enumerate())
        .map(|(i, w)| format!("{w} {}\n", 1_000_000 / (i + 1)))
        .collect();
    t.service.set_emoji("🍕\tpizza cheese\n".to_owned());
    t.focus("");
    t.service
        .loaded("en", Some(byo_words::Words::new(&counts, &[])));
    t.say("x ");
    t
}

#[test]
fn words_are_offered_and_corrected() {
    let mut t = with_words();
    // P is next to O, and nobody writes hellp.
    let out = t.type_in("hellp");
    has(&out, "content=hello");
    assert_eq!(typed(&out), "hellp");
    // A space makes the word of it, and Backspace what was typed.
    assert_eq!(typed(&t.tap("space")), "<Backspace>o ");
    let out = t.tap("backspace");
    assert_eq!(typed(&out), "<Backspace><Backspace>p");
    // So it stays like that.
    assert_eq!(typed(&t.tap("space")), " ");
    // Names with their own capitals, and words that are right, aren't touched.
    assert_eq!(typed(&t.type_in("held ")), "held ");
}

#[test]
fn a_word_is_chosen() {
    let mut t = with_words();
    t.type_in("morn");
    let out = t.tap("word-0");
    assert_eq!(typed(&out), "ing ");
    // The space was ours, so a comma goes before it.
    t.tap("other");
    assert_eq!(typed(&t.tap(",")), "<Backspace>,");
}

#[test]
fn emoji_are_offered() {
    let mut t = with_words();
    has(&t.type_in("pizza"), "🍕");
}

#[test]
fn nothing_is_offered_in_other_fields() {
    let mut t = with_words();
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.wait(200);
    t.focus("purpose=password");
    lacks(&t.type_in("hellp"), "content=hello");
    assert_eq!(typed(&t.tap("space")), " ");
    t.send("!blur 0 screen-ime target=text:f1-root seat=c:s");
    t.wait(200);
    t.focus("");
    t.say_more("x ", "spelling=off");
    t.type_in("hellp");
    assert_eq!(typed(&t.tap("space")), " ");
}

#[test]
fn a_word_that_nobody_wants() {
    let mut t = with_words();
    t.type_in("morn");
    let at = t.at("word-0");
    t.pointer("down", 1, at);
    has(&t.wait(500), "Don’t Suggest Again");
    // The list is right above the finger.
    let out = t.pointer("move", 1, (at.0, at.1 - 50.0)) + &t.pointer("up", 1, (at.0, at.1 - 50.0));
    has(&out, ".set set-never value=morning");
    t.set("never", "morning");
    lacks(&t.type_in("i"), "content=morning");
}

#[test]
fn words_that_are_drawn() {
    let mut t = with_words();
    let draw = |t: &mut Test<_>, word: &str| {
        let points: Vec<(f64, f64)> = word.chars().map(|c| t.at(&c.to_string())).collect();
        let mut out = t.pointer("down", 1, points[0]);
        for pair in points.windows(2) {
            for i in 1..=8 {
                let part = f64::from(i) / 8.0;
                let between = |a: f64, b: f64| a + (b - a) * part;
                let at = (between(pair[0].0, pair[1].0), between(pair[0].1, pair[1].1));
                out += &t.pointer("move", 1, at);
            }
        }
        out + &t.pointer("up", 1, *points.last().unwrap())
    };
    let out = draw(&mut t, "world");
    has(&out, "trail");
    assert_eq!(typed(&out), "world");
    // The next one has a space before it by itself.
    assert_eq!(typed(&draw(&mut t, "morning")), " morning");
    // So does one that is typed, and a full stop doesn't.
    assert_eq!(typed(&t.type_in("i")), " i");
}

// -- Pads, modifiers and so on ------------------------------------------------------------------

#[test]
fn a_few_keys() {
    let mut t = with_words();
    t.set("pads", "en");
    // 4663 is good, home, gone or hone.
    for id in ["ghi", "mno", "mno"] {
        has(&t.tap(id), ".compose text:f1-root");
    }
    has(&t.tap("def"), ".compose text:f1-root text=good");
    has(&t.tap("next"), "text=home");
    has(&t.tap("space"), ".text text:f1-root text=\"home \"");
    // Without guessing, each letter is pressed until it is the right one.
    t.set("pad-typing", "multitap");
    assert_eq!(typed(&t.tap("abc")), "a");
    assert_eq!(typed(&t.tap("abc")), "<Backspace>b");
    t.wait(1000);
    assert_eq!(typed(&t.tap("abc")), "a");
}

#[test]
fn shortcuts() {
    let mut t = start();
    t.set("modifiers", "always");
    t.focus("");
    t.say("x");
    let out = t.tap("ctrl") + &t.tap("c");
    has(&out, "keydown screen-keys key=c code=KeyC mod-ctrl");
    lacks(&out, "text=c");
    // It was only for that one.
    assert_eq!(typed(&t.tap("c")), "c");
}

#[test]
fn deleting_forwards() {
    let mut t = start();
    t.focus("");
    t.say("some text");
    t.tap("shift");
    let out = t.tap("backspace");
    assert_eq!(typed(&out), "<Delete>");
    lacks(&out, "mod-shift");
}

#[test]
fn selecting_with_another_finger() {
    let mut t = start();
    t.focus("");
    t.say("some text");
    let at = t.at("space");
    t.pointer("down", 1, at);
    t.wait(500);
    // While it is there, the first one selects.
    let other = (at.0 + 60.0, at.1 - 80.0);
    t.pointer("down", 2, other);
    has(
        &t.pointer("move", 1, (at.0 - 20.0, at.1)),
        "by=character to=left seat=c:s extend",
    );
    t.wait(400);
    t.pointer("up", 2, other);
    // Taps select more each time.
    for by in ["word", "line", "paragraph", "all"] {
        t.pointer("down", 2, other);
        t.wait(50);
        has(
            &t.pointer("up", 2, other),
            &format!(".select text:f1-root by={by}"),
        );
        t.wait(50);
    }
}

#[test]
fn where_it_is() {
    let mut t = start();
    t.set("place", "left");
    let out = t.focus("");
    has(&out, "+reserve space bottom=");
    let hide = t.at("hide");
    t.pointer("down", 1, hide);
    let out = t.wait(500);
    for name in ["Full Width", "Left-Handed", "Right-Handed"] {
        has(&out, name);
    }
    lacks(&out, "Floating");
    t.pointer("up", 1, hide);
    // It stays until one is chosen.
    has(&t.send("!click 0 popup-2"), ".set set-place value=right");
}

#[test]
fn what_an_app_offers() {
    let mut t = with_words();
    // Others can't say what someone writes there.
    t.send("+typing-hints bad:h for=app:f1 words='Morbid'");
    t.send("+typing-hints app:h for=f1 words='Mordor'");
    has(&t.type_in("mor"), "Mordor");
    t.send("-typing-hints app:h");
    lacks(&t.type_in("n"), "Mordor");
}

#[test]
fn the_screen_ends_above_one_that_is_always_there() {
    let mut t = start();
    let out = t.set("show", "pinned");
    has(&out, "+screen-inset inset bottom=273");
    has(&out, "+reserve space bottom=0 keyboard");
    // It can't be pulled down.
    let top = t.service.board_top();
    let out = t.send(&format!(
        "!pull 0 screen-ime client-y={} type=move",
        top + 60.0
    ));
    lacks(&out, "translate-y=60");
    lacks(&out, "screen-inset");
    let out = t.set("show", "always");
    has(&out, "-screen-inset inset");
    // Nothing has the focus, so it doesn't stay for a moment.
    has(&out, "-reserve space");
    lacks(&t.focus(""), "screen-inset");
}

#[test]
fn what_the_screen_has_taken_away_is_not_reserved_twice() {
    let mut t = start();
    t.set("show", "pinned");
    t.focus("touch");
    let screen = "+screen c:phone x=0 y=0 width=390 height=571 main device=phone";
    t.send(&format!("{screen} inset-bottom=273"));
    let out = t.set("show", "auto");
    has(&out, "-screen-inset inset");
    lacks(&out, "bottom=273");
    let out = t.send("+screen c:phone x=0 y=0 width=390 height=844 main device=phone");
    has(&out, "+reserve space bottom=273 keyboard");
}

#[test]
fn a_trackpad_with_a_pointer_of_its_own() {
    let mut t = start();
    t.set("trackpad", "true");
    t.focus("");
    let out = t.tap("track");
    has(&out, "+pointer track-pointer seat=compositor:seat");
    has(&out, ".point track-pointer x=195 ");
    // The mouse is a finger in a window with a phone.
    let at = |kind: &str, x: f64, more: &str| {
        format!("!{kind} 0 track x={x} y=50 pointer-type=mouse pointer-id=1 {more}")
    };
    has(&t.send(&at("pointerdown", 50.0, "")), "capture");
    let out = t.send(&at("pointermove", 80.0, ""));
    has(&out, ".point track-pointer dx=");
    lacks(&out, "compositor:pointer");
    t.send(&at("pointerup", 80.0, ""));
    t.send(&at("pointerdown", 50.0, ""));
    has(
        &t.send(&at("pointerup", 50.0, "")),
        ".press track-pointer button=left",
    );
    // It can't move itself.
    let own = "x=50 y=50 pointer-type=mouse pointer-id=7";
    t.send(&format!("!pointerdown 0 track {own}"));
    let own = "x=90 y=50 pointer-type=mouse pointer-id=7";
    lacks(&t.send(&format!("!pointermove 0 track {own}")), ".point");
    has(&t.tap("letters"), "-pointer track-pointer");
}

#[test]
fn pulling_it_down() {
    let mut t = start();
    t.focus("");
    t.say("");
    let top = t.service.board_top();
    let pull = |down: f64, more: &str| format!("!pull 0 screen-ime client-y={} {more}", top + down);
    has(&t.send(&pull(10.0, "type=start")), "translate-y=10");
    let out = t.send(&pull(60.0, "type=move"));
    has(&out, "translate-y=60");
    // What is above it comes along.
    has(&out, "+reserve space bottom=213 keyboard pulled");
    // Not far enough, and then quickly
    let out = t.send(&pull(60.0, "type=end speed=0"));
    has(&out, "translate-y=0");
    has(&out, "+reserve space bottom=273 keyboard");
    lacks(&out, "pulled");
    t.send(&pull(20.0, "type=start"));
    let out = t.send(&pull(40.0, "type=end speed=900"));
    lacks(&out, "translate-y=0");
    has(&out, "translate-y=");
    has(&out, "-reserve space");
}

/// Someone has downloaded a language model.
fn with_model() -> Test<impl Fn() -> String> {
    let mut t = with_words();
    t.send("+language-model inference:typing name=Small languages='en de'");
    t
}

impl<F: Fn() -> String> Test<F> {
    /// The last question about what fits is answered.
    fn fits(&mut self, asked: &str, props: &str) -> String {
        let (_, rest) = asked.rsplit_once("?predict ").expect("it asks");
        let seq = rest.split(' ').next().unwrap().to_owned();
        self.send(&format!(".predict {seq} {props}"))
    }
}

#[test]
fn drawn_words_become_what_fits() {
    let mut t = with_model();
    let draw = |t: &mut Test<_>| {
        let points = ["h", "e", "l", "p"].map(|c| t.at(c));
        let mut out = t.pointer("down", 1, points[0]);
        for pair in points.windows(2) {
            for i in 1..=8 {
                let part = f64::from(i) / 8.0;
                let between = |a: f64, b: f64| a + (b - a) * part;
                let at = (between(pair[0].0, pair[1].0), between(pair[0].1, pair[1].1));
                out += &t.pointer("move", 1, at);
            }
        }
        out + &t.pointer("up", 1, points[3])
    };
    let out = draw(&mut t);
    // L is on the way to O, which is next to P.
    assert_eq!(typed(&out), "hello");
    let same = t.fits(&out, "words='hello\nhelp' scores='-4 -9'");
    assert_eq!(typed(&same), "");
    assert!(t.service.offered_texts().contains(&"help".to_owned()));
    let help = "words='hello\nhelp' scores='-30 -0.1'";
    let out = draw(&mut t);
    assert_eq!(typed(&t.fits(&out, help)), "<Backspace><Backspace>p");
    assert_eq!(t.service.offered_texts()[0], "hello");
    // Someone has already read it.
    let out = draw(&mut t);
    t.now += Duration::from_secs(1);
    assert_eq!(typed(&t.fits(&out, help)), "");
}

#[test]
fn what_fits_the_sentence_comes_first() {
    let mut t = with_model();
    let out = t.type_in("he");
    has(&out, "inference:typing before=\"x \" typed=he");
    lacks(&out, "phrase");
    // It is the most common one.
    assert_eq!(t.service.offered_texts()[0], "hello");
    let words = "words='hello\nhelp\nheld' scores='-9 -2 -8'";
    has(&t.fits(&out, words), "content=help");
    assert_eq!(t.service.offered_texts()[0], "help");
    // What was said about another text doesn't count.
    let late = t.type_in("l");
    t.type_in("d");
    t.fits(&late, "words='hello\nhelp' scores='-1 -20'");
    assert_ne!(t.service.offered_texts()[0], "hello");
}

#[test]
fn words_do_not_change_twice_for_a_letter() {
    let mut t = with_model();
    let out = t.type_in("h");
    t.fits(&out, "words='hello\nhelp\nheld' scores='-9 -2 -8'");
    let out = t.type_in("e");
    assert_eq!(t.service.offered_texts()[0], "help");
    t.fits(&out, "words='hello\nhelp\nheld' scores='-9 -2 -8'");
    assert_eq!(t.service.offered_texts()[0], "help");
    // Nobody waits longer than a moment for an answer.
    t.type_in("l");
    assert_eq!(t.service.offered_texts()[0], "help");
    t.wait(100);
    assert_ne!(t.service.offered_texts()[0], "help");
}

#[test]
fn what_comes_next() {
    let mut t = with_model();
    let out = t.type_in("good ");
    let next = "next='morning\nzzyx\nhome\nworld' next-scores='-0.5 -0.9 -2 -9'";
    t.fits(&out, next);
    // One isn't a word of ours, and another one isn't likely.
    assert_eq!(t.service.offered_texts(), ["morning", "home"]);
    assert_eq!(typed(&t.tap("word-0")), "morning ");
}

#[test]
fn several_words_at_once() {
    let mut t = with_model();
    let answer = "words='good\ngone' scores='-1 -5' phrase='good morning world'";
    let out = t.type_in("go");
    t.fits(&out, answer);
    assert!(!t.service.offered_texts().iter().any(|w| w.contains(' ')));
    t.set("phrases", "true");
    let out = t.type_in("o");
    has(&out, "phrase");
    t.fits(&out, answer);
    // It has the space of two words.
    let offered = t.service.offered_texts();
    assert_eq!(offered.last().unwrap(), "good morning world");
    assert!(offered.len() <= 3);
    let last = format!("word-{}", offered.len() - 1);
    assert_eq!(typed(&t.tap(&last)), "d morning world ");
}

#[test]
fn only_mistakes_are_corrected_to_what_fits() {
    let mut t = with_model();
    let out = t.type_in("hekp");
    t.fits(&out, "words='help\nheld\nhello' scores='-3 -2 -9'");
    assert_eq!(typed(&t.tap("space")), "<Backspace><Backspace>lp ");
    let out = t.type_in("held");
    t.fits(&out, "words='held\nhello' scores='-20 -0.1'");
    assert_eq!(typed(&t.tap("space")), " ");
}

#[test]
fn nobody_else_is_asked_about_secrets() {
    let mut t = with_model();
    t.send("!focus 0 screen-ime target=text:f2-root seat=c:s purpose=password");
    lacks(&t.type_in("hel"), "?predict");
    t.send("!blur 0 screen-ime target=text:f2-root seat=c:s");
    t.say("x ");
    t.send("-language-model inference:typing");
    lacks(&t.type_in("he"), "?predict");
    assert_eq!(t.service.offered_texts()[0], "hello");
}

#[test]
fn a_busy_field_does_not_undo_letters() {
    let mut t = with_words();
    t.type_in("hell");
    // It hasn't got the last one yet.
    t.say("x hel");
    assert_eq!(typed(&t.type_in("o ")), "o ");
    // Someone else has deleted something, and so it stays like that.
    for _ in 0..5 {
        t.say("x hell");
    }
    assert!(t.service.offered_texts().iter().any(|w| w == "hell"));
}

#[test]
fn typing_with_a_controller() {
    let mut t = start();
    t.send("+appearance settings:look color-scheme=dark");
    t.send("!resize 0 screen width=1280 height=800");
    t.focus("directional");
    lacks(&t.wait(300), "view key-");
    let out = t.focus("directional entered");
    has(&out, "@keyboard screen-keys steered");
    has(&out, "skin-controller-focus");
    t.say("x");
    let mut press = |key: &str| {
        let mut out = String::new();
        for kind in ["keydown", "keyup"] {
            out += &t.send(&format!(
                "!{kind} 0 screen-ime key={key} code={key} keyboard=pads:keys directional seat=c:s"
            ));
        }
        has(&out, "handled=true");
        typed(&out)
    };
    assert_eq!(press("Enter"), "g");
    press("ArrowRight");
    assert_eq!(press("Enter"), "h");
    press("ArrowUp");
    assert_eq!(press("Enter"), "y");
    press("ArrowDown");
    assert_eq!(press("Enter"), "h");
    assert_eq!(press("GamepadWest"), "<Backspace>");
    assert_eq!(press("GamepadNorth"), " ");
    press("GamepadLeftTrigger2");
    assert_eq!(press("Enter"), "H");
    assert_eq!(press("GamepadLeftTrigger"), "<ArrowLeft>");
    // From one end of a row to the other
    for _ in 0..6 {
        press("ArrowLeft");
    }
    press("ArrowRight");
    assert_eq!(press("Enter"), "a");
    let out = t.focus("directional");
    has(&out, "@keyboard screen-keys ~steered");
}
