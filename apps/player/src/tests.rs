use std::cell::RefCell;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

#[derive(Default, Clone)]
struct Fake(Rc<RefCell<Vec<String>>>);

impl Engine for Fake {
    fn command(&self, words: &[&str]) {
        self.0.borrow_mut().push(words.join(" "));
    }
    fn get(&self, name: &str) -> Option<String> {
        let value = match name {
            "track-list/count" => "3",
            "track-list/0/type" => "video",
            "track-list/1/type" => "audio",
            "track-list/1/lang" => "en",
            "track-list/1/selected" => "yes",
            "track-list/2/type" => "sub",
            "track-list/2/title" => "Director",
            "track-list/2/lang" => "de",
            _ if name.ends_with("/id") => "1",
            _ => return None,
        };
        Some(value.to_owned())
    }
    fn resize(&self, size: (u32, u32)) {
        self.command(&["size", &size.0.to_string(), &size.1.to_string()]);
    }
    fn release(&self, _: u64) {}
}

struct Test(Player<Fake>, Fake, Box<dyn Fn() -> String>, bool);

impl Test {
    fn new(files: &[&str]) -> Self {
        let (out, take) = test_out();
        let fake = Fake::default();
        let mut player = Player::new(out, fake.clone());
        player.open(files.iter().map(|f| (*f).to_owned()));
        Self(player, fake, Box::new(take), true)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.3 &= self.0.command(command);
        }
        (self.2)()
    }

    fn says(&mut self, changes: &[(&str, &str)]) -> String {
        for (name, value) in changes {
            let value = Some((*value).to_owned());
            self.0
                .player_event(Event::Changed((*name).to_owned(), value));
        }
        (self.2)()
    }

    fn done(&self) -> String {
        self.1
            .0
            .borrow_mut()
            .drain(..)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

#[test]
fn a_video() {
    let mut t = Test::new(&["/v/My film.mkv"]);
    assert!(t.done().contains("loadfile /v/My film.mkv replace"));
    let out = t.send("!resize 0 stage width=800 height=600");
    assert!(
        out.contains("+app-window w") && out.contains("title=\"My film\""),
        "{out}"
    );
    let out = t.says(&[("dwidth", "1600"), ("dheight", "900"), ("duration", "3700")]);
    assert!(
        out.contains("width=1080") && out.contains("height=608"),
        "the window: {out}"
    );
    assert!(out.contains("top=75 width=800 height=450"), "{out}");
    assert!(out.contains("content=−1:01:40"), "{out}");
    assert!(
        out.contains("+media-player player") && out.contains("duration=3700000"),
        "{out}"
    );
    assert!(t.done().contains("size 1600 900"));

    // Only now and then
    assert_eq!(t.says(&[("time-pos", "0.04"), ("time-pos", "0.08")]), "");
    let out = t.says(&[("time-pos", "1.01")]);
    assert!(
        out.contains("0:01") && !out.contains("media-player"),
        "{out}"
    );
    let out = t.says(&[("time-pos", "60")]);
    assert!(out.contains("position=60000"), "{out}");

    t.send("!keydown 0 body key=' ' !keydown 1 body key=ArrowRight !keydown 2 body key=ArrowLeft mod-shift");
    assert_eq!(
        t.done(),
        "set pause yes; seek 5 relative+exact; seek -60 relative+exact"
    );
    t.send("!input 0 seek value=100 !change 0 seek value=100 !seek 0 player position=5000");
    let done = t.done();
    assert!(
        done.contains("seek 100.00 absolute+exact; seek 5.000 absolute"),
        "{done}"
    );

    t.0.player_event(Event::Loaded);
    let out = t.send("");
    assert!(
        out.contains("menu-audio-1 label=en type=radio checked"),
        "{out}"
    );
    assert!(
        out.contains("menu-sub-1 label=\"Director (de)\" type=radio\n"),
        "{out}"
    );
    let out = t.send("!activate 0 menu-sub-1");
    assert_eq!(t.done(), "set sid 1");
    assert!(
        out.contains("menu-sub-1 label=\"Director (de)\" type=radio checked"),
        "{out}"
    );

    // Nobody moves the pointer.
    t.0.moved = Instant::now().checked_sub(REST).unwrap();
    t.0.tick();
    let out = t.send("");
    assert!(
        out.contains("-view bottom") && out.contains("cursor=none"),
        "{out}"
    );
    t.send("!pointermove 0 stage");
    t.0.tick();
    assert!(t.send("").contains("+view bottom"));

    let out = t.send("!close 0 w");
    assert!(out.contains("-media-player player") && !t.3, "{out}");
}

#[test]
fn music() {
    let mut t = Test::new(&["/m/1.mp3", "/m/2.mp3"]);
    let out = t.send("!range 0 list first=0 last=9");
    assert!(
        out.contains("+view sound") && out.contains("+list-item item-1"),
        "{out}"
    );
    let out = t.says(&[("media-title", "Song"), ("metadata/by-key/artist", "Ana")]);
    assert!(
        out.contains("title=Song") && out.contains("artist=Ana"),
        "{out}"
    );
    t.done();
    t.says(&[("eof-reached", "yes")]);
    assert!(t.done().contains("loadfile /m/2.mp3"));
    let out = t.says(&[("eof-reached", "yes")]);
    assert!(
        t.done().is_empty() && out.contains("status=paused"),
        "{out}"
    );
    t.send("!play-pause 0 player");
    assert!(t.done().contains("loadfile /m/2.mp3"));
    t.send("!open 0 list index=0");
    assert!(t.done().contains("loadfile /m/1.mp3"));
    t.0.player_event(Event::Ended(Some("unrecognized file format".into())));
    let out = t.send("");
    assert!(out.contains("can’t be played: unrecognized"), "{out}");
}

#[test]
fn times() {
    assert_eq!((time(5.9), time(3661.0)), ("0:05".into(), "1:01:01".into()));
    assert_eq!(name_of("http://a/b%20c.mp3"), "b c");
}
