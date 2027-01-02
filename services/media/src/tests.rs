use std::cell::RefCell;
use std::time::Instant;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::view::{Chapter, REST, Track, name_of, time};

#[derive(Default, Clone)]
struct Fake(Rc<RefCell<Vec<String>>>);

impl Engine for Fake {
    fn command(&self, words: &[&str]) {
        self.0.borrow_mut().push(words.join(" "));
    }
    fn resize(&self, size: (u32, u32)) {
        self.command(&["size", &size.0.to_string(), &size.1.to_string()]);
    }
    fn release(&self, frame: u64) {
        self.command(&["release", &frame.to_string()]);
    }
    fn show_light(&self, light: Option<Light>) {
        self.command(&["light", &format!("{light:?}")]);
    }
}

/// What libmpv says about the tracks of a film
fn film(name: &str) -> Option<String> {
    let value = match name {
        "track-list/count" => "3",
        "track-list/0/type" => "video",
        "track-list/1/type" => "audio",
        "track-list/1/lang" => "en",
        "track-list/1/selected" => "yes",
        "track-list/2/type" => "sub",
        "track-list/2/title" => "Director",
        "track-list/2/lang" => "de",
        "chapter-list/count" => "2",
        "chapter-list/0/time" => "0.000000",
        "chapter-list/0/title" => "Opening",
        "chapter-list/1/time" => "61.5",
        _ if name.ends_with("/id") => "1",
        _ => return None,
    };
    Some(value.to_owned())
}

struct Test {
    media: Media<Fake>,
    fake: Fake,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    fn new() -> Self {
        let fake = Fake::default();
        let its = fake.clone();
        let (out, take) = test_out();
        let media = Media::new(out, Rc::new(move |_| its.clone()), Rc::default());
        let take = Box::new(take);
        Self { media, fake, take }
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.media.command(command);
        }
        (self.take)()
    }

    fn says(&mut self, changes: &[(&str, &str)]) -> String {
        for (name, value) in changes {
            let value = Some((*value).to_owned());
            let event = Event::Changed((*name).to_owned(), value);
            self.media.player_event(1, event);
        }
        (self.take)()
    }

    fn loaded(&mut self) -> String {
        let loaded = Event::Loaded(Track::all(film), Chapter::all(film));
        self.media.player_event(1, loaded);
        (self.take)()
    }

    fn done(&self) -> String {
        let done: Vec<String> = self.fake.0.borrow_mut().drain(..).collect();
        done.join("; ")
    }
}

const FILM: &str = "path=\"/v/My film.mkv\" controls class=\"w-full rounded-lg\"";

#[test]
fn a_video() {
    let mut t = Test::new();
    let events = "events=\"state,position,tracks\" buttons=\"next share full\" show-title resume";
    let out = t.send(&format!("?expand 0 app:m {FILM} autoplay {events}"));
    assert!(out.contains(".expand 0") && out.contains("::_"), "{out}");
    assert!(
        out.contains("!state 0 app:m state=loading position=0.00") && out.contains("My film"),
        "{out}"
    );
    let done = t.done();
    assert!(
        done.contains("set resume-playback yes") && done.contains("set start none"),
        "{done}"
    );
    assert!(
        done.ends_with("set pause no; loadfile /v/My film.mkv replace"),
        "{done}"
    );

    t.send("!resize 0 media:m1-root width=800 height=600");
    t.says(&[("pause", "no"), ("dwidth", "1600"), ("dheight", "900")]);
    assert!(t.done().contains("size 1600 900"));
    let out = t.loaded();
    assert!(
        !out.contains("-view m1-still"),
        "until there is a picture: {out}"
    );
    assert!(
        out.contains("top=75 width=800 height=450") && out.contains("$buf(m1-video)"),
        "{out}"
    );
    assert!(
        out.contains("state=playing") && out.contains("width=1600 height=900"),
        "{out}"
    );
    assert!(
        out.contains(
            "!tracks 0 app:m tracks=\"audio 1 chosen English\\nsub 1 - Director (German)\""
        ),
        "{out}"
    );
    assert!(out.contains("label=Share…"), "{out}");
    let out = t.says(&[("time-pos", "0.0"), ("duration", "3700")]);
    assert!(out.contains("-view m1-still"), "{out}");
    assert!(
        out.contains("content=−1:01:40") && out.contains("duration=3700.00"),
        "{out}"
    );

    // Only now and then
    assert_eq!(t.says(&[("time-pos", "0.04"), ("time-pos", "0.08")]), "");
    let out = t.says(&[("time-pos", "1.01")]);
    assert!(
        out.contains("0:01") && out.contains("!position") && !out.contains("!state"),
        "{out}"
    );
    let out = t.says(&[("time-pos", "60")]);
    assert!(
        out.contains("!state") && out.contains("position=60.00"),
        "it has jumped: {out}"
    );

    t.done();
    t.send("!input 0 media:m1-seek value=100 !change 0 media:m1-seek value=100");
    let done = t.done();
    assert!(
        done.contains("seek 100.00 absolute+keyframes; seek 100.000 absolute+exact"),
        "{done}"
    );
    t.send(".release media:m1-video frame=7");
    assert_eq!(t.done(), "release 7");

    let out = t.send("!pointerdown 0 media:m1-do-next !dblclick 0 media:m1-root");
    assert!(
        out.contains("button=next") && out.contains("button=full"),
        "{out}"
    );
    let out = t.send("!pointerdown 1 media:m1-root");
    assert!(out.contains("!ack pointerdown 1 handled=true"), "{out}");
    t.done();
    let bar = "media:m1-root target=media:m1-bar";
    let out = t.send(&format!(
        "!pointerdown 2 {bar} !click 0 {bar} !dblclick 1 {bar}"
    ));
    assert_eq!(out.matches("handled=false").count(), 3, "{out}");
    assert_eq!(t.done(), "", "that is for the window");

    t.done();
    t.send("-media-view app:m");
    assert_eq!(t.done(), "write-watch-later-config");
    assert!(t.media.views.is_empty() && t.media.numbers.is_empty());
}

#[test]
fn what_apps_ask_for() {
    let mut t = Test::new();
    t.send(&format!("?expand 0 app:m {FILM} volume=0.5 events=state"));
    let done = t.done();
    assert!(
        done.contains("set volume 50") && done.contains("set pause yes"),
        "{done}"
    );
    t.loaded();
    t.says(&[("time-pos", "0")]);
    t.send(".play app:m .seek app:m by=-5 .seek app:m position=30 .step app:m");
    assert_eq!(
        t.done(),
        "set pause no; seek -5.000 relative+exact; seek 30.000 absolute+exact; frame-step"
    );
    t.send(".set app:m volume=2 muted=false speed=1.5 loop audio=2 subtitles=next");
    assert_eq!(
        t.done(),
        "set volume 100; set mute no; set mute no; set loop-file inf; set speed 1.50; \
         set aid 2; cycle sub"
    );
    // What someone has changed stays, as the app says nothing new.
    t.send(&format!(
        "?expand 1 app:m {FILM} volume=0.5 events=state class=x"
    ));
    assert_eq!(t.done(), "");
    t.send(&format!("?expand 2 app:m {FILM} volume=0.5 playing"));
    assert_eq!(t.done(), "set pause no");
    let out = t.send("!click 0 media:m1-root");
    assert!(out.contains("handled=true"));
    assert_eq!(t.done(), "set pause no", "it still is paused");
}

#[test]
fn chapters() {
    let mut t = Test::new();
    t.send(&format!("?expand 0 app:m {FILM} autoplay events=chapters"));
    let out = t.loaded();
    assert!(
        out.contains("!chapters 0 app:m chapters=\"0.00 Opening\\n61.50 \""),
        "{out}"
    );
    // Those of another file aren't known before that is open.
    let out = t.send("?expand 1 app:m path=/v/b.mkv autoplay events=chapters");
    assert!(out.contains("!chapters 1 app:m chapters=\"\""), "{out}");
}

#[test]
fn lazy_ones() {
    let mut t = Test::new();
    let out = t.send(&format!("?expand 0 preview:m {FILM} lazy"));
    assert!(
        out.contains("m1-still") && out.contains("m1-start"),
        "{out}"
    );
    assert_eq!(t.done(), "", "nothing is opened");
    let out = t.send("!click 0 media:m1-root");
    assert!(t.done().contains("loadfile"));
    assert!(
        out.contains("-view m1-start") && !out.contains("-view m1-still"),
        "{out}"
    );
}

#[test]
fn controls_go_away() {
    let mut t = Test::new();
    t.send(&format!("?expand 0 app:m {FILM} autoplay"));
    t.send("!resize 0 media:m1-root width=800 height=600");
    t.says(&[("pause", "no"), ("dwidth", "1600"), ("dheight", "900")]);
    t.loaded();
    let out = t.says(&[("time-pos", "0")]);
    assert!(!out.contains("-view m1-bottom"), "{out}");
    std::thread::sleep(REST + Duration::from_millis(20));
    t.media.tick();
    let out = t.send("");
    assert!(
        out.contains("-view m1-bottom") && out.contains("cursor=none"),
        "{out}"
    );
    let out = t.send("!pointermove 0 media:m1-root");
    assert!(out.contains("+view m1-bottom"), "{out}");
    let since = Instant::now();
    assert!(t.media.tick() <= REST && since.elapsed() < REST);
}

#[test]
fn music() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:m path=/m/1.mp3 controls autoplay events=state");
    assert!(
        out.contains("m1-sound") && !out.contains("m1-still"),
        "{out}"
    );
    t.loaded();
    let out = t.says(&[("media-title", "Song"), ("metadata/by-key/artist", "Ana")]);
    assert!(
        out.contains("title=Song") && out.contains("artist=Ana"),
        "{out}"
    );
    let out = t.says(&[("time-pos", "3"), ("eof-reached", "yes")]);
    assert!(out.contains("state=ended"), "{out}");
    t.done();
    t.send(".toggle app:m");
    assert_eq!(t.done(), "seek 0 absolute; set pause no");
    let error = Event::Ended(Some("unrecognized file format".into()));
    t.media.player_event(1, error);
    let out = t.send("");
    assert!(
        out.contains("state=error") && out.contains("can’t be played: unrecognized"),
        "{out}"
    );
}

#[test]
fn what_is_missing() {
    let mut t = Test::new();
    let out = t.send(&format!("?expand 0 app:m {FILM} autoplay events=state"));
    assert!(
        out.contains("m1-still") && out.contains("state=loading"),
        "{out}"
    );
    let missing = Event::Failed("Install it".to_owned());
    t.media.player_event(1, missing);
    let out = t.send("");
    assert!(
        out.contains("m1-note") && out.contains("error=\"Install it\""),
        "{out}"
    );
    assert!(!out.contains("-view m1-still"), "the picture stays: {out}");
    // It is tried again.
    t.done();
    t.send(".play app:m");
    assert!(t.done().contains("loadfile"));
    let mut t = Test::new();
    let out = t.send("?expand 0 app:m path=\"av://lavfi:x\" autoplay events=state");
    assert!(out.contains("state=error") && t.done().is_empty(), "{out}");
}

#[test]
fn names_and_times() {
    assert_eq!((time(5.9), time(3661.0)), ("0:05".into(), "1:01:01".into()));
    assert_eq!(name_of("http://a/b%20c.mp3"), "b c");
    assert_eq!(split("media:m12-do-next"), Some((12, "do-next")));
    assert_eq!(split("app:x"), None);
}

#[test]
fn an_hdr_video() {
    let mut t = Test::new();
    t.send(&format!("?expand 0 app:m {FILM} autoplay"));
    t.done();
    // Without a screen for it, libmpv converts it.
    let film = [
        ("video-params/sig-peak", "19.704433"),
        ("video-params/gamma", "pq"),
    ];
    t.says(&film);
    assert_eq!(t.done(), "");
    t.send("+screen c:a name=Display width=1000 height=800 main hdr-capable hdr headroom=4");
    let done = t.done();
    assert!(
        done.contains("vf set format=gamma=srgb:primaries=bt.709"),
        "{done}"
    );
    assert!(done.contains("sub-color #949494"), "{done}");
    assert!(
        done.contains("light Some(Light { color: \"bt2020-pq\", most: Some(4000) })"),
        "{done}"
    );
    t.says(&film);
    assert_eq!(t.done(), "");
    t.says(&[("video-params/gamma", "bt.1886")]);
    assert_eq!(t.done(), "vf set ; set sub-color #FFFFFF; light None");
    t.says(&film);
    t.done();
    t.send("@screen c:a ~hdr");
    assert!(t.done().ends_with("light None"));
}

/// With a player of the platform, which gets props instead of words
#[test]
fn the_platform_plays() {
    let folder = byo_kit::folders::temporary("media").unwrap();
    let places = folder.join("positions");
    let (sender, inputs) = mpsc::channel();
    let (out, take) = test_out();
    let make: Maker<Hosted> = Rc::new(move |n| {
        let sender = sender.clone();
        let tell = move |event| drop(sender.send(event));
        Hosted::new(format!("media:m{n}-player"), places.clone(), tell)
    });
    let mut media = Media::new(out, make, Rc::default());
    let mut send = |text: &str| {
        for command in parse(text).unwrap() {
            media.command(command);
        }
        while let Ok(event) = inputs.try_recv() {
            media.player_event(1, event);
        }
        take()
    };
    let out = send(&format!(
        "?expand 0 app:m {FILM} autoplay resume events=\"state,position\""
    ));
    assert!(
        out.contains("+native-player m1-player source=\"/v/My film.mkv\" opened=1")
            && out.contains("playing"),
        "{out}"
    );
    send("!resize 0 media:m1-root width=800 height=600");
    let out = send(
        "!playing 0 media:m1-player opened=1 state=ready duration=90 width=640 height=480 position=0",
    );
    assert!(
        out.contains("+native m1-picture") && out.contains("widget=video player=media:m1-player"),
        "{out}"
    );
    assert!(
        out.contains("state=playing") && !out.contains("$buf"),
        "{out}"
    );
    let out = send("!playing 1 media:m1-player opened=0 state=ended position=90");
    assert!(!out.contains("state=ended"), "that was another one: {out}");

    send("!playing 2 media:m1-player opened=1 state=ready position=30");
    let out = send(".seek app:m by=10");
    assert!(out.contains("seek=\"1 40.000\""), "{out}");
    let out = send(".pause app:m");
    assert!(out.contains("state=paused"), "{out}");
    let player = out.split("+native-player").nth(1).unwrap();
    assert!(
        !player.lines().next().unwrap().contains(" playing"),
        "{out}"
    );
    // A call
    send(".play app:m");
    let out = send("!playing 3 media:m1-player opened=1 state=ready position=41 playing=false");
    assert!(out.contains("state=paused"), "{out}");

    // It goes on there the next time, and only then.
    send("-media-view app:m");
    let out = send(&format!("?expand 1 app:n {FILM} autoplay resume"));
    assert!(out.contains("start=41.000"), "{out}");
}
