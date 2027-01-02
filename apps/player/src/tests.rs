use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    player: Player,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

impl Test {
    /// Also returns what it says at first.
    fn new(files: &[&str]) -> (Self, String) {
        let (out, take) = test_out();
        let mut player = Player::new(out);
        player.open(files.iter().map(|f| (*f).to_owned()));
        let out = take();
        let test = Self {
            player,
            take: Box::new(take),
            goes_on: true,
        };
        (test, out)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.goes_on &= self.player.command(command);
        }
        (self.take)()
    }

    /// The media daemon says how it is.
    fn state(&mut self, state: &str, path: &str, more: &str) -> String {
        let all = "position=1 volume=1 speed=1";
        self.send(&format!(
            "!state 0 media state={state} path=\"{path}\" {all} {more}"
        ))
    }
}

#[test]
fn a_video() {
    let path = "/v/My film.mkv";
    let (mut t, out) = Test::new(&[path]);
    assert!(
        out.contains("+app-window w") && out.contains("title=\"My film\""),
        "{out}"
    );
    assert!(
        out.contains("+media-view media") && out.contains("path=\"/v/My film.mkv\""),
        "{out}"
    );
    let video = "title=\"My film\" duration=3700 width=1600 height=900";
    let out = t.state("playing", path, video);
    assert!(
        out.contains("width=1080") && out.contains("height=608"),
        "the window: {out}"
    );
    assert!(
        out.contains("+media-player player") && out.contains("duration=3700000"),
        "{out}"
    );
    assert!(!out.contains("@media-view"), "nothing new for it: {out}");
    let out = t.send("!position 0 media position=2");
    assert!(!out.contains("media-player"), "{out}");
    let out = t.state("paused", path, video);
    assert!(
        out.contains("status=paused") && !out.contains("width=1080"),
        "{out}"
    );

    let out = t.send(
        "!keydown 0 body key=' ' !keydown 1 body key=ArrowRight \
         !keydown 2 body key=ArrowLeft mod-shift !keydown 3 body key=ArrowDown \
         !keydown 4 body key=ArrowDown",
    );
    for message in [
        ".toggle media",
        ".seek media by=5",
        ".seek media by=-60",
        ".set media volume=0.95",
        ".set media volume=0.90",
    ] {
        assert!(out.contains(message), "{message}: {out}");
    }
    let out = t.send("!seek 0 player position=5000");
    assert!(out.contains(".seek media position=5.000"), "{out}");

    let out = t.send("!tracks 0 media tracks=\"audio 1 chosen en\\nsub 1 - Director (de)\"");
    assert!(
        out.contains("menu-audio-1 label=en type=radio checked"),
        "{out}"
    );
    assert!(
        out.contains("menu-sub-1 label=\"Director (de)\" type=radio\n"),
        "{out}"
    );
    let out = t.send("!activate 0 menu-sub-1");
    assert!(out.contains(".set media subtitles=1"), "{out}");
    let out = t.send("!press 0 media button=full");
    assert!(out.contains(".fullscreen w"), "{out}");

    let out = t.send("!close 0 w");
    assert!(out.contains("-media-player player") && !t.goes_on, "{out}");
}

#[test]
fn music() {
    let (mut t, out) = Test::new(&["/m/1.mp3", "/m/2.mp3"]);
    assert!(out.contains("previous next list share full"), "{out}");
    let out = t.send("!range 0 list first=0 last=9");
    assert!(out.contains("+list-item item-1"), "{out}");
    let out = t.state("playing", "/m/1.mp3", "title=Song artist=Ana");
    assert!(
        out.contains("title=Song") && out.contains("artist=Ana"),
        "{out}"
    );
    let out = t.state("ended", "/m/1.mp3", "");
    assert!(
        out.contains("@media-view media path=\"/m/2.mp3\""),
        "the next one: {out}"
    );
    let out = t.state("ended", "/m/1.mp3", "");
    assert!(!out.contains("media-view"), "it is too late: {out}");
    let out = t.state("ended", "/m/2.mp3", "");
    assert!(
        !out.contains("@media-view") && out.contains("status=paused"),
        "{out}"
    );
    let out = t.send("!play-pause 0 player");
    assert!(out.contains(".toggle media"), "{out}");
    let out = t.send("!open 0 list index=0");
    assert!(out.contains("path=\"/m/1.mp3\""), "{out}");
    let out = t.send("!open 1 list index=0");
    assert!(
        out.contains(".seek media position=0") && out.contains(".play media"),
        "it is there already: {out}"
    );
}

#[test]
fn sharing() {
    let (mut t, _) = Test::new(&["/m/1.mp3", "/m/2.mp3"]);
    let out = t.send("!press 0 media button=share seat=c:s");
    let first = "+share share parent=w paths=\"/m/1.mp3\" seat=c:s";
    assert!(out.contains(first), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    assert!(t.send("!activate 0 menu-share seat=c:s").contains(first));
    let press = "button=2 client-x=1 client-y=2";
    let out = t.send(&format!("!pointerdown 0 side target=item-1-t {press}"));
    assert!(out.contains("+menu-item pop-share"), "{out}");
    let out = t.send("!activate 1 pop-share !close 0 popup");
    assert!(
        out.contains("paths=\"/m/2.mp3\"") && out.contains("-popup popup"),
        "{out}"
    );
    let (mut t, _) = Test::new(&["https://a.org/x.mp3"]);
    let out = t.send("!press 0 media button=share");
    assert!(out.contains("url=https://a.org/x.mp3"), "{out}");
}

#[test]
fn names() {
    assert_eq!(name_of("http://a/b%20c.mp3"), "b c");
}

#[test]
fn settings() {
    let (mut t, _) = Test::new(&["/m/1.mp3", "/m/2.mp3"]);
    t.send("!change 0 preference-play-next value=false");
    let out = t.state("ended", "/m/1.mp3", "");
    assert!(!out.contains("@media-view"), "{out}");
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(out.contains("title=\"Player Settings\""), "{out}");
    // They go with the window. Without one, it goes on for as long as they are open.
    let out = t.send("!close 0 w");
    assert!(out.contains("-app-window preferences"), "{out}");
    assert!(!t.goes_on);
    t.goes_on = true;
    let out = t.send("!action 0 main name=settings");
    assert!(
        out.contains("+app-window preferences") && !out.contains("+app-window w "),
        "{out}"
    );
    assert!(t.goes_on);
    t.send("!close 0 preferences");
    assert!(!t.goes_on);
}

#[test]
fn handed_over() {
    let (mut t, _) = Test::new(&["/a.mp3"]);
    let out = t.send("!configure 0 w width=390 height=844 device=phone");
    assert!(out.contains("+toolbar phone-bar"), "{out}");
    let out = t.send("!configure 1 w width=900 height=600");
    assert!(out.contains("-toolbar phone-bar"), "{out}");
}

#[test]
fn without_a_file_on_a_phone() {
    let (mut t, _) = Test::new(&[]);
    t.player.ask();
    let out = t.send("");
    assert!(!out.contains("+app-window w "), "{out}");
    // There is a window with a button for it then.
    let out = t.send("+appearance settings:look device=phone");
    assert!(
        out.contains("-file-dialog ask") && !out.contains("+file-dialog"),
        "{out}"
    );
    assert!(
        out.contains("+app-window w ") && out.contains("none-open"),
        "{out}"
    );
    let out = t.send("!press 0 none-open");
    assert!(
        out.contains("+file-dialog ask") && out.contains("parent=w"),
        "{out}"
    );
    let out = t.send("!close 0 ask");
    assert!(t.goes_on && !out.contains("-app-window"), "{out}");
    let out = t.send("!select 0 ask paths=/a.mp3");
    assert!(out.contains("-view none"), "{out}");
    assert!(out.contains("+toolbar phone-bar"), "{out}");
}
