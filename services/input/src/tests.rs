use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::parser::parse;

use crate::pinyin::tests::Fake;
use crate::service::{Progress, Service, Work};
use crate::words::Words;

/// What the service wants others to do
#[derive(Clone, Default)]
struct Wishes(Arc<Mutex<Vec<&'static str>>>);

impl Wishes {
    fn add(&self, wish: &'static str) {
        self.0.lock().unwrap().push(wish);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Work for Wishes {
    fn load(&mut self, is_fuzzy: bool) {
        self.add(if is_fuzzy { "load fuzzy" } else { "load" });
    }

    fn fetch(&mut self) {
        self.add("fetch");
    }

    fn stop_fetching(&mut self) {
        self.add("stop");
    }

    fn forget(&mut self) {
        self.add("forget");
    }
}

struct Test<F> {
    service: Service,
    take: F,
    wishes: Wishes,
    seq: u64,
}

/// As if these were chosen in the settings
fn start(sources: &str) -> Test<impl Fn() -> String> {
    let (out, take) = byo_kit::out::test_out();
    let wishes = Wishes::default();
    let mut service = Service::new(out, Box::new(wishes.clone()));
    service.start();
    let mut test = Test {
        service,
        take,
        wishes,
        seq: 0,
    };
    test.send("+seat c:s");
    let sources = sources.replace(' ', "\\n");
    test.send(&format!(
        "!change 0 set-sources value=\"{sources}\" type=list"
    ));
    test.send("!resize 0 screen width=1000 height=800");
    test
}

fn words() -> Words {
    let fake = || Rc::new(Fake(Arc::default()));
    Words {
        simplified: Some(fake()),
        traditional: Some(fake()),
        ..Words::default()
    }
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, payload: &str) -> String {
        self.service.update(parse(payload).unwrap());
        self.service.draw();
        (self.take)()
    }

    fn focus(&mut self) -> String {
        self.send("!focus 0 method-1 target=a:f seat=c:s")
    }

    /// Press a key that is on an English keyboard.
    fn key(&mut self, key: &str, props: &str) -> String {
        self.seq += 1;
        let code = match key {
            " " => "Space".to_owned(),
            "." => "Period".to_owned(),
            _ if key.len() > 1 => key.to_owned(),
            _ if key.starts_with(|c: char| c.is_ascii_digit()) => format!("Digit{key}"),
            _ => format!("Key{}", key.to_uppercase()),
        };
        let seq = self.seq;
        self.send(&format!(
            "!keydown {seq} method-1 key=\"{key}\" code={code} target=a:f seat=c:s {props}"
        ))
    }

    fn type_in(&mut self, text: &str) -> String {
        text.chars().map(|c| self.key(&c.to_string(), "")).collect()
    }

    fn wait(&mut self, millis: u64) -> String {
        self.service
            .wait(Instant::now() + Duration::from_millis(millis));
        self.service.draw();
        (self.take)()
    }

    /// Answer where the caret is, whatever was asked.
    fn place(&mut self, seqs: [u64; 2]) -> String {
        let [context, measure] = seqs;
        let asked = self.send(&format!(
            ".text-context {context} before=x selected='' after='' caret=t:t0 caret-index=4"
        ));
        let shown = self.send(&format!(".measure {measure} x=100 y=200 width=1 height=20"));
        asked + &shown + &self.send("!resize 1 c1 width=300 height=40")
    }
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
fn nothing_is_in_the_way_without_a_choice() {
    let (out, take) = byo_kit::out::test_out();
    let mut service = Service::new(out, Box::new(Wishes::default()));
    service.start();
    service.update(parse("+seat c:s !change 0 set-sources value=abc unset").unwrap());
    service.draw();
    let out = take();
    has(
        &out,
        "+setting set-sources domain=input key=sources default=abc",
    );
    has(&out, "+input-methods methods available=");
    for part in ["+ime", "+shortcut", "+tray-item", "+view", "missing="] {
        lacks(&out, part);
    }
    assert_eq!(service.next(), None);
}

#[test]
fn changing_the_source() {
    let mut t = start("abc korean japanese");
    let out = t.send("!activate 0 last seat=c:s");
    has(&out, "+ime method-1 seat=c:s");
    has(
        &out,
        "+state person-c_s seat=c:s source=korean previous=abc",
    );
    has(&out, "@tray-item source");
    has(&out, "title=\"한 Korean (2-Set)\"");
    // It says so where one types, for a moment.
    has(&t.focus(), "?text-context 0 a:f seat=c:s");
    let out = t.place([0, 0]);
    has(&out, "?measure 0 t:t0 index=4");
    has(&out, "+text c1-mark content=한");
    has(&out, "left-[100px] top-[226px]");
    has(&t.wait(2000), "-view c1");
    // Back again, and all of them in turn
    let out = t.send("!activate 1 last seat=c:s");
    has(&out, "-ime method-1");
    has(&out, "?text-context 1 a:f");
    lacks(&t.send("!activate 0 next seat=c:s"), "japanese");
    let out = t.send("!activate 1 next seat=c:s");
    has(&out, "source=japanese previous=korean");
    has(&out, "title=\"あ Hiragana\"");
    has(&t.send("!activate 2 next seat=c:s"), "source=abc");
}

#[test]
fn each_seat_has_its_own() {
    let mut t = start("abc korean");
    t.send("+seat p:bob");
    let out = t.send("!activate 0 last seat=p:bob");
    has(&out, "+ime method-2 seat=p:bob");
    lacks(&out, "method-1");
    let out = t.send("-seat p:bob");
    has(&out, "-ime method-2");
    has(&out, "title=\"A ABC\"");
}

#[test]
fn korean() {
    let mut t = start("korean");
    t.focus();
    let out = t.key("g", "text=g");
    has(
        &out,
        ".compose a:f text=ㅎ cursor=1 seat=c:s spans=\"0-1 raw\"",
    );
    // The answer comes after that, in a sequence of its own.
    has(&out, "\x1b\\\x1b_B\n!ack keydown 1 handled=true");
    lacks(&out, "?text-context");
    t.type_in("ks");
    let out = t.type_in("k");
    let done = out.find(".text a:f text=하 seat=c:s").expect("it is done");
    let next = out.find(".compose a:f text=나").expect("it goes on");
    assert!(done < next, "{out}");
    let out = t.key(" ", "");
    has(&out, ".text a:f text=나");
    lacks(&out, ".compose");
    has(&out, "handled=false");
    let out = t.key(" ", "");
    lacks(&out, ".text");
}

#[test]
fn accents_of_the_international_layout() {
    let mut t = start("abc us-international");
    has(
        &t.send("!activate 0 last seat=c:s"),
        "title=\"Á U.S. International\"",
    );
    t.focus();
    let accent = |t: &mut Test<_>, seq: u32, props: &str| {
        t.send(&format!(
            "!keydown {seq} method-1 key=\"'\" code=Quote text=\"'\" target=a:f seat=c:s {props}"
        ))
    };
    let out = accent(&mut t, 100, "");
    has(&out, ".compose a:f");
    has(&out, "cursor=1 seat=c:s spans=\"0-1 dead\"");
    has(&out, "handled=true");
    let out = t.key("e", "text=e");
    has(&out, ".text a:f text=é");
    has(&out, "handled=true");
    // Whatever needs no change goes to the app as it is.
    let out = t.key("e", "text=e");
    lacks(&out, ".text");
    has(&out, "handled=false");
    // Shortcuts are none of its business, but come after the accent.
    accent(&mut t, 101, "");
    let out = t.key("s", "mod-meta");
    has(&out, ".text a:f");
    has(&out, "handled=false");
    // Keys on the screen mean what they show.
    t.send("+reserve keyboard:space bottom=300 keyboard");
    let out = accent(&mut t, 102, "keyboard=keyboard:screen-keys");
    has(&out, "handled=false");
    lacks(&out, ".compose");
}

#[test]
fn the_right_alt_key_has_more_characters() {
    let mut t = start("us-international");
    t.focus();
    let alt = "!keydown 0 method-1 key=Alt code=AltRight target=a:f seat=c:s mod-alt";
    has(&t.send(alt), "handled=false");
    has(&t.key("5", "mod-alt"), ".text a:f text=€");
    // Without a flag, as on keyboards with AltGr
    has(&t.key("s", ""), ".text a:f text=ß");
    // Nothing is there, so it is for the app.
    has(&t.key("f", "mod-alt"), "handled=false");
    t.send("!keyup 0 method-1 key=Alt code=AltRight target=a:f seat=c:s");
    has(&t.key("s", ""), "handled=false");
    // Other languages have nothing with it.
    let mut t = start("korean");
    t.focus();
    t.send("!keydown 0 method-1 key=Alt code=AltRight target=a:f seat=c:s mod-alt");
    has(&t.key("g", "mod-alt"), "handled=false");
}

#[test]
fn shortcuts_come_after_what_is_composed() {
    let mut t = start("korean");
    t.focus();
    t.type_in("gk");
    lacks(&t.key("Meta", ""), ".text");
    let out = t.key("c", "mod-meta");
    has(&out, ".text a:f text=하");
    has(&out, "handled=false");
    t.type_in("gk");
    has(&t.key("a", "mod-ctrl"), ".text a:f text=하");
}

#[test]
fn candidates() {
    let mut t = start("abc pinyin");
    assert_eq!(t.wishes.take(), ["load"]);
    t.service.loaded(words());
    t.send("!activate 0 last seat=c:s");
    t.focus();
    t.send(".text-context 0 error=x");
    let out = t.key("n", "");
    // It is asked for before the text changes.
    let asked = out.find("?text-context 1 a:f").expect("it was asked");
    assert!(asked < out.find(".compose").unwrap(), "{out}");
    t.type_in("ihao");
    let out = t.place([1, 1]);
    has(&out, "content=你好");
    has(&out, "lang=zh-Hans");
    has(&out, "left-[100px] top-[226px]");
    has(&t.wait(100), "?measure 2 t:t0 index=4");
    let out = t.key("3", "");
    has(
        &out,
        ".compose a:f text=尼hao cursor=4 seat=c:s spans=\"0-1 converted, 1-4 raw\"",
    );
    // The window goes along.
    has(&t.wait(100), "?measure 3 t:t0 index=5");
    let out = t.send("!pointerdown 0 c1 !click 0 c1-i1 seat=c:s");
    has(&out, "!ack pointerdown 0 handled=true");
    has(&out, ".text a:f text=尼号");
    has(&out, "-view c1");
    // What comes next is somewhere else.
    has(&t.type_in("n"), "?text-context 2");
}

#[test]
fn pages_with_the_wheel() {
    let mut t = start("pinyin");
    t.service.loaded(words());
    t.focus();
    t.type_in("ni");
    has(&t.place([0, 0]), "content=\"1 / 2\"");
    let out = t.send("!scroll 0 c1 delta-y=-20");
    has(&out, "content=\"2 / 2\"");
    lacks(&out, ".compose");
}

#[test]
fn losing_the_focus() {
    let mut t = start("korean");
    t.focus();
    t.type_in("gk");
    // The compositor has inserted it already.
    let out = t.send("!blur 0 method-1 target=a:f seat=c:s");
    lacks(&out, ".text");
    t.focus();
    has(&t.type_in("g"), "text=ㅎ");
    // Something in front of it, such as a menu with a field
    let out = t.send("!focus 1 method-1 target=b:search seat=c:s");
    has(&out, ".text a:f text=ㅎ");
}

#[test]
fn without_a_dictionary() {
    let mut t = start("abc pinyin");
    t.send("!activate 0 last seat=c:s");
    t.focus();
    t.wait(2000);
    t.type_in("ni");
    // Nobody knows yet.
    lacks(&t.place([1, 0]), "dictionary isn’t installed");
    t.service.loaded(Words::default());
    let out = t.send("");
    has(&out, "The Chinese dictionary isn’t installed");
    has(&out, "+button c1-fetch label=Download");
    has(&out, "missing=Chinese");
    t.wishes.take();
    let out = t.send("!press 0 c1-fetch seat=c:s");
    has(
        &out,
        "+task fetching title=\"Downloading dictionaries\" status=Chinese",
    );
    has(&out, "fetching");
    assert_eq!(t.wishes.take(), ["fetch"]);
    t.service.fetched(Progress {
        done: 10,
        total: 40,
    });
    let out = t.send("");
    has(&out, "done=10 total=40 unit=bytes");
    has(&out, "25%");
    // It failed, and one can try it again.
    t.service.fetch_ended(Err("No network".into()));
    has(&t.send(""), "state=failed");
    t.send("!close 0 fetching !press 1 c1-fetch");
    t.service.fetch_ended(Ok(()));
    has(&t.send(""), "-task fetching");
    assert_eq!(t.wishes.take(), ["fetch", "load"]);
    t.service.loaded(words());
    let out = t.send("");
    has(&out, "content=你");
    lacks(&out, "missing=");
}

#[test]
fn a_download_can_be_cancelled() {
    let mut t = start("zhuyin");
    t.service.loaded(Words::default());
    t.wishes.take();
    has(&t.send(".fetch input:methods"), "+task fetching");
    has(&t.send("!cancel 0 fetching"), "-task fetching");
    t.service.fetched(Progress::default());
    t.service.fetch_ended(Err("It was stopped".into()));
    lacks(&t.send(""), "task");
    assert_eq!(t.wishes.take(), ["fetch", "stop"]);
}

#[test]
fn forgetting_what_was_chosen() {
    let mut t = start("pinyin");
    t.service.loaded(words());
    t.wishes.take();
    t.send(".forget input:methods");
    assert_eq!(t.wishes.take(), ["forget", "load"]);
    t.service.loaded(words());
    t.send("!change 1 set-similar-sounds value=true type=bool");
    assert_eq!(t.wishes.take(), ["load fuzzy"]);
}

#[test]
fn shift_alone() {
    let mut t = start("abc pinyin");
    t.service.loaded(words());
    t.send("!activate 0 last seat=c:s");
    t.focus();
    let shift = |t: &mut Test<_>| {
        t.key("Shift", "mod-shift");
        t.send("!keyup 0 method-1 key=Shift code=ShiftLeft target=a:f seat=c:s")
    };
    let out = shift(&mut t);
    has(&out, "title=\"英 English\"");
    has(&out, "!ack keyup 0 handled=false");
    has(&t.key("n", ""), "handled=false");
    has(&shift(&mut t), "title=\"简 Chinese\"");
    // Whoever holds it does something else.
    t.key("Shift", "mod-shift");
    std::thread::sleep(std::time::Duration::from_millis(320));
    let out = t.send("!keyup 0 method-1 key=Shift code=ShiftLeft target=a:f seat=c:s");
    lacks(&out, "title=");
    // With a letter in between, it isn't alone.
    t.key("Shift", "mod-shift");
    t.key("n", "mod-shift");
    let out = t.send("!keyup 1 method-1 key=Shift code=ShiftLeft target=a:f seat=c:s");
    lacks(&out, "English");
}

#[test]
fn keys_for_languages() {
    let mut t = start("abc japanese korean");
    let out = t.send("!activate 0 own-letters seat=c:s");
    has(&out, "source=japanese");
    t.focus();
    t.send("!activate 0 mode-katakana seat=c:s");
    has(&t.key("Lang1", ""), "title=\"あ Hiragana\"");
    has(&t.key("Lang2", ""), "source=abc");
    // Without others, there is nothing to switch to.
    let mut t = start("japanese");
    t.focus();
    lacks(&t.send(""), "+shortcut");
    t.type_in("ka");
    let out = t.key("Lang2", "");
    has(&out, ".text a:f text=か");
    has(&t.type_in("k"), "handled=false");
}

#[test]
fn the_menu_of_the_panel() {
    let mut t = start("abc japanese");
    let out = t.send("!open-menu 0 source seat=c:s");
    has(&out, "+menu-item use-abc label=ABC type=radio checked");
    has(&out, "+menu-item use-japanese label=Japanese type=radio");
    lacks(&out, "mode-");
    has(&t.send("!close-menu 0 source"), "-menu menu");
    t.send("!activate 0 use-japanese seat=c:s");
    t.service.loaded(Words::default());
    let out = t.send("!open-menu 1 source seat=c:s");
    has(
        &out,
        "mode-hiragana label=\"あ  Hiragana\" type=radio checked",
    );
    has(&out, "+menu-item menu-fetch");
    has(
        &t.send("!activate 1 mode-latin seat=c:s"),
        "title=\"A Latin\"",
    );
}

#[test]
fn the_keyboard_on_the_screen_from_the_menu() {
    let mut t = start("abc japanese");
    let out = t.send("!open-menu 0 source seat=c:s");
    has(&out, "+menu-item menu-keyboard label=\"Show Keyboard\"");
    let out = t.send("!activate 0 menu-keyboard seat=c:s");
    has(&out, ".set screen-keys value=true");
    t.send("!close-menu 0 source !change 9 screen-keys value=true");
    let out = t.send("!open-menu 1 source seat=c:s");
    has(&out, "label=\"Hide Keyboard\"");
    let out = t.send("!activate 1 menu-keyboard seat=c:s");
    has(&out, ".set screen-keys value=false");
}

#[test]
fn removed_sources_are_not_used() {
    let mut t = start("abc korean");
    t.send("!activate 0 last seat=c:s");
    t.focus();
    t.type_in("g");
    let out = t.send("!change 1 set-sources value=abc type=list");
    has(&out, ".text a:f text=ㅎ");
    has(&out, "-ime method-1");
    has(&out, "-shortcut last");
    has(&out, "-tray-item source");
}

#[test]
fn after_a_crash() {
    let (out, take) = byo_kit::out::test_out();
    let mut service = Service::new(out, Box::new(Wishes::default()));
    let commands = "+state person-c_s seat=c:s source=korean previous=abc +seat c:s
        !change 0 set-sources value=\"abc\nkorean\" type=list";
    service.update(parse(commands).unwrap());
    has(&take(), "+ime method-1 seat=c:s");
}

#[test]
fn something_that_does_not_know_where_its_caret_is() {
    let mut t = start("pinyin");
    t.service.loaded(words());
    t.focus();
    t.type_in("ni");
    let out = t.send(".text-context 0 error=unhandled");
    has(&out, "?measure 0 a:f");
    lacks(&out, "index=");
    t.send(".measure 0 x=10 y=100 width=500 height=690");
    // Its last line
    let out = t.send("!resize 1 c1 width=300 height=40");
    has(&out, "left-[10px] top-[720px]");
}

#[test]
fn a_keyboard_on_the_screen() {
    let mut t = start("abc pinyin");
    t.service.loaded(words());
    let out = t.send(".use input:methods source=pinyin seat=c:s");
    has(&out, "+ime method-1");
    has(&out, "+input-source source-1 seat=c:s source=pinyin");
    // Only what someone has chosen in the settings
    lacks(
        &t.send(".use input:methods source=korean seat=c:s"),
        "source=korean",
    );
    has(
        &t.send("!change 0 set-sources value=\"abc\\npinyin\\nkorean\" type=list"),
        "chosen=\"abc\\npinyin\\nkorean\"",
    );
    t.focus();
    // That of a dock is no keyboard.
    t.send("+reserve launcher:dock bottom=80");
    t.send("+reserve keyboard:space bottom=300 keyboard candidates=44");
    // Nobody has to know where the caret is.
    let out = t.type_in("ni");
    has(&out, "top-[500px] w-full h-[44px]");
    has(&out, "+view c1-i0");
    lacks(&out, "c1-i0-n");
    has(&t.key("ArrowRight", ""), ".reveal c1-i1");
    has(&t.send("!click 0 c1-i0 seat=c:s"), ".text a:f text=");
    // Without it, all is at the caret again.
    t.type_in("ni");
    t.send("-reserve launcher:dock");
    has(&t.send("-reserve keyboard:space"), "-view c1");
}

#[test]
fn candidates_are_on_the_screen_of_the_field() {
    let mut t = start("pinyin");
    t.service.loaded(words());
    // A phone that is connected to a monitor, with a keyboard on it
    let out = t.send(
        "+screen c:a x=0 y=0 width=1000 height=800 main
         +screen c:b x=3000 y=0 width=390 height=844 device=phone
         +reserve keyboard:space screen=c:b bottom=300 keyboard candidates=44",
    );
    // What is on the main screen can't be seen on the other one.
    has(&out, "absolute left-[0px] top-[0px] w-[3390px] h-[844px]");
    t.focus();
    lacks(&t.type_in("ni"), "+view c1");
    // It is on the monitor, so that has nothing to do with the keyboard.
    let out = t.place([0, 0]);
    has(&out, "left-[100px] top-[226px]");
    lacks(&out, "device=");
    t.key("Escape", "");

    // Now it is on the phone.
    let mut t = start("pinyin");
    t.service.loaded(words());
    t.send(
        "+screen c:a x=0 y=0 width=1000 height=800 main
         +screen c:b x=3000 y=0 width=390 height=844 device=phone
         +reserve keyboard:space screen=c:b bottom=300 keyboard candidates=44",
    );
    t.focus();
    t.type_in("ni");
    t.send(".text-context 0 before=x selected='' after='' caret=t:t0 caret-index=4");
    let out = t.send(".measure 0 x=3100 y=200 width=1 height=20");
    has(&out, "left-[3000px] top-[544px] w-[390px] h-[44px]");
    has(&out, "device=phone");
    // Without the keyboard, it is at the caret there.
    let out = t.send("-reserve keyboard:space") + &t.send("!resize 1 c1 width=300 height=40");
    // It doesn't go over the edge.
    has(&out, "left-[3082px] top-[226px]");
    has(&out, "device=phone");
}
