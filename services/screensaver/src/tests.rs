use std::sync::{Arc, Mutex};

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<&'static str>>>);

impl Power for Said {
    fn display(&self, is_on: bool) {
        self.0
            .lock()
            .unwrap()
            .push(if is_on { "on" } else { "off" });
    }

    fn sleep(&self) {
        self.0.lock().unwrap().push("sleep");
    }
}

struct Test {
    service: Service<Said>,
    said: Said,
    take: Box<dyn Fn() -> String>,
    inputs: mpsc::Receiver<Input>,
}

const SCREENS: &str = "+screen c:a x=0 y=0 width=640 height=400 scale=1 main
    +screen c:b x=640 y=0 width=400 height=400 scale=1";

impl Test {
    fn new(settings: &str) -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let said = Said::default();
        let mut service = Service::new(out, said.clone());
        service.inputs = Some(sender);
        service.start();
        let mut t = Self {
            service,
            said,
            take: Box::new(take),
            inputs,
        };
        t.send(SCREENS);
        for (id, _, _, default) in SETTINGS {
            let mut words = settings
                .split_whitespace()
                .filter_map(|w| w.split_once('='));
            let value = words.find(|(k, _)| *k == id).map_or(default, |(_, v)| v);
            t.send(&format!("!change 0 {id} value='{value}'"));
        }
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.service.command(command);
        }
        (self.take)()
    }

    /// Wait until the player has drawn something.
    fn ready(&mut self) -> String {
        match self.inputs.recv_timeout(Duration::from_secs(60)) {
            Ok(Input::Ready(number, size)) => self.service.ready(number, size),
            _ => panic!("nothing is ready"),
        }
        (self.take)()
    }

    fn seq(&self, stage: Stage) -> u64 {
        self.service.idle.iter().find(|i| i.1 == stage).unwrap().0
    }

    fn reach(&mut self, stage: Stage) -> String {
        let seq = self.seq(stage);
        self.send(&format!(".idle {seq}"))
    }

    fn said(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.said.0.lock().unwrap())
    }

    fn back(&mut self) -> String {
        let seq = self.service.active.unwrap();
        self.send(&format!(".active {seq}"))
    }
}

#[test]
fn it_comes_and_goes() {
    let mut t = Test::new("saver=starfield");
    let all: Vec<_> = t.service.stages();
    // Plugged in, it doesn't sleep.
    assert_eq!(
        all,
        [
            (Stage::Saver, Duration::from_secs(300)),
            (Stage::Dark, Duration::from_secs(900))
        ]
    );
    let out = t.reach(Stage::Saver);
    assert!(out.contains("state=on saver=starfield"), "{out}");
    assert!(out.contains("?active"), "{out}");
    let out = t.ready();
    assert!(
        out.contains("+view cover-a") && out.contains("+view cover-b"),
        "{out}"
    );
    assert!(out.contains("+screensaver now buffer=pixels-1"), "{out}");
    assert!(out.contains("background-image=$buf(pixels-1)"), "{out}");

    let out = t.reach(Stage::Dark);
    assert!(
        out.contains("-screensaver now") && out.contains("state=dark"),
        "{out}"
    );
    assert!(!out.contains("$buf"), "{out}");
    assert_eq!(t.said(), ["off"]);

    let out = t.back();
    assert!(
        out.contains("-view cover-a") && out.contains("-view cover-b"),
        "{out}"
    );
    assert!(out.contains("state=off") && out.contains("?idle"), "{out}");
    assert_eq!(t.said(), ["on"]);
}

#[test]
fn it_sleeps_on_battery_power() {
    let mut t = Test::new("after=0 display-off=0");
    assert!(t.service.idle.is_empty());
    let out = t.send("+battery h:b state=discharging level=0.4");
    assert!(out.contains("after=1200000"), "{out}");
    t.reach(Stage::Sleep);
    assert_eq!(t.said(), ["sleep"]);
    // It wakes up again.
    let out = t.back();
    assert!(out.contains("after=1200000"), "{out}");
    assert!(!t.send("@battery h:b state=charging").contains("?idle"));
    assert!(t.service.idle.is_empty());
}

#[test]
fn the_lock_screen_shows_it_itself() {
    let mut t = Test::new("saver=starfield");
    let out = t.send("+lock lock:screen-1");
    assert!(out.contains("after=60000"), "{out}");
    // What was asked before still counts, as both could have the same time.
    let savers = t.service.idle.iter().filter(|(_, s)| *s == Stage::Saver);
    assert_eq!(savers.count(), 2);
    t.reach(Stage::Saver);
    let out = t.ready();
    assert!(
        out.contains("+screensaver now") && !out.contains("cover-a class"),
        "{out}"
    );
    // Whoever has unlocked it is there.
    let out = t.send("-lock lock:screen-1");
    assert!(out.contains("-screensaver now"), "{out}");
}

#[test]
fn someone_starts_it() {
    let mut t = Test::new("");
    let out = t.send(".start screensaver:all saver=pipes");
    assert!(
        out.contains("saver=pipes") && !out.contains("?active"),
        "{out}"
    );
    let now = Instant::now();
    assert!(t.service.tick(now) <= CALM);
    t.service.tick(now + CALM * 2);
    assert!((t.take)().contains("?active"));
    assert!(t.send(".stop screensaver:all").contains("state=off"));
}

#[test]
fn previews() {
    let mut t = Test::new("");
    let out = t.send("?expand 3 app:p kind=screensaver-view saver=tangle class='w-64 h-40'");
    assert!(
        out.contains(".expand 3") && out.contains("w-64 h-40"),
        "{out}"
    );
    let number = t.service.previews["app:p"].number;
    t.send(&format!(
        "!resize 0 preview-{number} width=256 height=160 scale=1"
    ));
    let out = t.ready();
    assert!(
        out.contains(&format!("@view preview-{number}-picture")),
        "{out}"
    );
    // The old one can be seen until the new one is there.
    let out = t.send("?expand 4 app:p kind=screensaver-view saver=life class='w-64 h-40'");
    assert!(out.contains("$buf(pixels-"), "{out}");
    t.ready();
    // With other options, it is another one of the same kind.
    let of = |t: &Test| {
        let preview = &t.service.previews["app:p"];
        let player = preview.player.as_ref().or(preview.shown.as_ref());
        (player.map(|p| p.number), preview.seed)
    };
    let before = of(&t);
    let class = "class='w-64 h-40'";
    t.send(&format!(
        "?expand 5 app:p kind=screensaver-view saver=life {class}"
    ));
    assert_eq!(of(&t), before);
    t.send(&format!(
        "?expand 6 app:p kind=screensaver-view saver=life options='speed=2' {class}"
    ));
    let after = of(&t);
    assert!(after.0 != before.0 && after.1 == before.1);
    t.ready();
    t.send("-screensaver-view app:p");
    assert!(t.service.previews.is_empty());
}

#[test]
fn which_one() {
    assert_eq!(choose("pipes", 0).id, "pipes");
    for seed in 0..500 {
        assert!(!matches!(choose("random", seed).id, "black" | "message"));
    }
    assert_eq!(minutes("0"), None);
    assert_eq!(minutes("x"), None);
    assert_eq!(minutes("0.001"), Some(Duration::from_secs(5)));
    let [left, top, width, height] = cover((160, 100), (100.0, 100.0));
    assert_eq!(get(&[left, top, width, height], "width"), Some("160.0"));
}
