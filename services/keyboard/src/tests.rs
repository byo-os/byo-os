use std::time::{Duration, Instant};

use byo::parser::parse;

use crate::service::Service;

struct Test<F> {
    service: Service,
    take: F,
    now: Instant,
    seq: u64,
}

/// On a phone, with nothing in the focus yet
fn start() -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let mut service = Service::new(out, String::new(), "en_US.UTF-8".to_owned());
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
        let asked = self.wait(100);
        let (_, rest) = asked.rsplit_once("?text-context ").expect("it asks");
        let seq = rest.split(' ').next().unwrap();
        self.send(&format!(
            ".text-context {seq} before=\"{before}\" selected='' after='' caret=text:t1 caret-index=0 multiline"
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
    has(&out, "translate-y=269 transition=none");
    // A finger can still bring it there.
    let out = t.focus("touch");
    let out = t.send(&is_at(&out, 300));
    has(&out, "+reserve space bottom=269 keyboard screen=c:big");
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
    let step = ".move text:f1-root by=character to=backward seat=c:s";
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
    has(&out, "category=emoji-smileys");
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
