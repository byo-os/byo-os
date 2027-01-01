//! Two devices, each with its own service, and what is between them.

use std::io;
use std::sync::{Arc, Mutex};

use byo::Prop;
use byo::parser::parse;
use byo_kit::out::test_out;
use byo_kit::props::get;
use serde_json::Value;

use crate::outside::Outside;
use crate::peers::{self, Error, Info, Link, News, Who};
use crate::service::Service;
use crate::sound::conf::{Config, Part};
use crate::sound::run::{Event, Program};
use crate::testing::Way;

/// What the service has wanted from outside
#[derive(Default)]
struct Wanted {
    opened: Vec<(u64, peers::Service, Value)>,
    programs: Vec<Config>,
    given: usize,
    has_no_sound: bool,
}

type Shared = Arc<Mutex<Wanted>>;

struct Fake(Shared);

struct Silent(Shared);

impl Program for Silent {
    fn give(&self, _packet: &[u8]) {
        self.0.lock().unwrap().given += 1;
    }
}

impl Outside for Fake {
    fn open(&mut self, number: u64, service: peers::Service, _: Vec<Prop>, args: Value) {
        self.0.lock().unwrap().opened.push((number, service, args));
    }

    fn serve(&mut self, _: peers::Service, _: Vec<Prop>) {}

    fn start(&mut self, config: &Config) -> io::Result<Box<dyn Program>> {
        self.0.lock().unwrap().programs.push(config.clone());
        Ok(Box::new(Silent(self.0.clone())))
    }

    fn sound_problem(&self) -> Option<&'static str> {
        self.0
            .lock()
            .unwrap()
            .has_no_sound
            .then_some("There is no sound.")
    }
}

type Take<T> = Box<dyn Fn() -> T>;

struct Device {
    service: Service,
    take: Take<String>,
    wanted: Shared,
}

/// A stream, with the numbers that both sides have for it
struct Cable {
    numbers: [u64; 2],
    takes: [Take<Vec<(bool, Vec<u8>)>>; 2],
    ways: [Way; 2],
}

struct Test {
    now: u64,
    here: Device,
    there: Device,
    cables: Vec<Cable>,
    /// What each has said since the last time that someone looked
    said: [String; 2],
}

fn device(name: &str, commands: &str) -> Device {
    let (out, take) = test_out();
    let wanted = Shared::default();
    let outside = Box::new(Fake(wanted.clone()));
    let mut service = Service::new(out, name, outside, 0);
    service.commands(&parse(commands).unwrap(), 0);
    Device {
        service,
        take: Box::new(take),
        wanted,
    }
}

const HERE: &str = "+screen c:dp-1 name=One x=0 y=0 width=1000 height=800 scale=1 main
    +linked-device devices:d2 name=Office kind=desktop own state=online way=local rtt=3 services=\"input sound\"
    +key-bindings settings:keys style=mac";
const THERE: &str = "+screen g:hdmi-1 name=Two x=0 y=0 width=1200 height=900 scale=1 main
    +linked-device devices:d1 name=Laptop kind=laptop own state=online way=local services=\"input sound\"
    +key-bindings settings:keys style=mac";

impl Test {
    fn new() -> Self {
        let mut test = Self {
            now: 0,
            here: device("reach", HERE),
            there: device("reach", THERE),
            cables: Vec::new(),
            said: Default::default(),
        };
        test.look();
        test
    }

    fn look(&mut self) {
        self.said[0] += &(self.here.take)();
        self.said[1] += &(self.there.take)();
    }

    fn send(&mut self, commands: &str) {
        let commands = parse(commands).unwrap();
        self.here.service.commands(&commands, self.now);
    }

    fn send_there(&mut self, commands: &str) {
        let commands = parse(commands).unwrap();
        self.there.service.commands(&commands, self.now);
    }

    /// What was said here (0) or there (1) meanwhile
    fn said(&mut self, side: usize) -> String {
        self.look();
        std::mem::take(&mut self.said[side])
    }

    /// Answer all that ask for a pass here, and connect what is opened then.
    fn connect(&mut self) {
        let said = self.said(0);
        let asked = parse_all(&said)
            .into_iter()
            .filter_map(|command| match command {
                byo::Command::Request { kind, seq, .. } if kind.as_str() == "pass" => Some(seq),
                _ => None,
            });
        for seq in asked.collect::<Vec<_>>() {
            self.send(&format!(".pass {seq} socket=/a token=b"));
        }
        self.said[0] = said;
        let opened = std::mem::take(&mut self.here.wanted.lock().unwrap().opened);
        for (number, service, args) in opened {
            let ((ours, from_us), (theirs, from_them)) = (Link::fake(), Link::fake());
            let who = |device: &str, name: &str| Who {
                device: device.into(),
                name: name.into(),
                person: String::new(),
                is_own: true,
            };
            let far = peers::number();
            let laptop = who("d1", "Laptop");
            let news = News::Incoming(far, service, laptop, args, theirs);
            self.there.service.news(news, self.now);
            let news = News::Open(number, who("d2", "Office"), ours);
            self.here.service.news(news, self.now);
            self.cables.push(Cable {
                numbers: [number, far],
                takes: [Box::new(from_us), Box::new(from_them)],
                ways: [Way::new(number, 0.0, 2, 1), Way::new(far, 0.0, 2, 1)],
            });
        }
        self.run(50);
    }

    fn run(&mut self, time: u64) {
        for _ in 0..time {
            self.now += 1;
            let now = self.now;
            for cable in &mut self.cables {
                for side in 0..2 {
                    let mut news = Vec::new();
                    let to = cable.numbers[1 - side];
                    for (is_datagram, data) in (cable.takes[side])() {
                        match is_datagram {
                            true => cable.ways[side].send(data, now),
                            false if cable.ways[side].is_cut => {}
                            false => news.push(News::Data(to, data)),
                        }
                    }
                    let arrived = cable.ways[side].arrived(now).into_iter();
                    news.extend(arrived.map(|data| News::Datagram(to, data)));
                    let device = if side == 0 {
                        &mut self.there
                    } else {
                        &mut self.here
                    };
                    for new in news {
                        device.service.news(new, now);
                    }
                }
            }
            for device in [&mut self.here, &mut self.there] {
                if device.service.next().is_some_and(|next| next <= now) {
                    device.service.tick(now);
                }
            }
        }
    }

    fn cut(&mut self, is_cut: bool) {
        for way in self.cables.iter_mut().flat_map(|c| &mut c.ways) {
            way.is_cut = is_cut;
        }
    }

    /// The device `Office` is at the right.
    fn near() -> Self {
        let mut test = Self::new();
        test.send("!change 0 arrangement value=\"d2 side=right of=dp-1 offset=0 size=1200x900\"");
        test.connect();
        test
    }

    fn cross(&mut self) {
        let push = "!push 0 edge-d2 x=999 y=300 by=60 seat=c:seat";
        self.send(push);
        self.run(20);
    }

    /// An app that controls it
    fn pad() -> Self {
        let mut test = Self::new();
        test.send("+remote-control pad:rc device=d2");
        test.connect();
        test
    }
}

/// All sequences without what is around them
fn parse_all(said: &str) -> Vec<byo::Command> {
    let parts = said
        .split("\x1b_B")
        .filter_map(|p| p.split("\x1b\\").next());
    parts.flat_map(|p| parse(p).unwrap()).collect()
}

fn has(text: &str, wanted: &str) {
    assert!(text.contains(wanted), "{wanted} isn't in {text}");
}

fn has_not(text: &str, wanted: &str) {
    assert!(!text.contains(wanted), "{wanted} is in {text}");
}

#[test]
fn a_trackpad() {
    let mut t = Test::pad();
    has(&t.said(0), "!state 1 pad:rc state=on");
    let there = t.said(1);
    has(&there, "+keyboard keys remote");
    has(&there, "+tray-item sign");
    has(&there, "“Laptop” is controlling this device");

    t.send(".move pad:rc dx=5 dy=2 .press pad:rc .release pad:rc");
    t.send(".down pad:rc key=c code=KeyC text=c mod-meta .up pad:rc code=KeyC .type pad:rc text=\"né 🙂\"");
    t.send(".do pad:rc what=next-space");
    t.run(50);
    let there = t.said(1);
    has(&there, ".point g:pointer dx=5.000 dy=2.000");
    has(&there, ".press g:pointer button=left");
    has(&there, ".release g:pointer button=left");
    has(&there, ".keydown keys key=c code=KeyC text=c mod-meta");
    has(&there, "né 🙂");
    has(&there, ".next-space windows:manager");

    // Long text goes another way, but arrives in the same order.
    t.send(&format!(
        ".type pad:rc text={} .type pad:rc text=end",
        "x".repeat(3000)
    ));
    t.run(100);
    let there = t.said(1);
    assert!(there.find("xxxx").unwrap() < there.find("text=end").unwrap());

    // Someone there has enough.
    t.send(".press pad:rc");
    t.run(20);
    t.send_there("!activate 0 stop");
    t.run(20);
    let there = t.said(1);
    has(&there, ".release g:pointer button=left");
    has(&there, "-tray-item sign");
    has(&t.said(0), "state=ended why=stopped");
    t.send(".type pad:rc text=more");
    t.run(200);
    has_not(&t.said(1), "more");
    t.send(".retry pad:rc");
    t.run(50);
    has(&t.said(0), "state=on");
}

#[test]
fn a_controller_of_a_game() {
    let mut test = Test::new();
    test.send("+remote-control t:pad device=d2 kind=controller");
    test.connect();
    has(&test.said(0), "!state 1 t:pad state=on");
    test.send_there("+controller-system controllers:all wants=\"gamepad jump\"");
    test.send(".hold t:pad state=\"south=1 left-stick=0,1\"");
    test.run(50);
    let said = test.said(1);
    has(&said, ".hold controllers:all from=device-");
    has(&said, "name=Laptop state=\"south=1 left-stick=0,1\"");
    has(&said, "“Laptop” is a game controller");
    has(&test.said(0), "!game 3 t:pad wants=\"gamepad jump\"");
    // It doesn't take the pointer from anyone, and goes on for as long as it is held.
    has_not(&said, "+keyboard keys");
    test.run(3000);
    let said = test.said(1);
    has(&said, "state=\"south=1 left-stick=0,1\"");
    has_not(&said, ".leave");
    test.cut(true);
    test.run(2000);
    has(&test.said(0), "t:pad state=lost");
    has(&test.said(1), ".leave controllers:all");
    test.cut(false);
    test.run(300);
    has(&test.said(0), "t:pad state=on");
    has(&test.said(1), ".hold controllers:all");
    test.send_there("!activate 9 stop");
    test.run(300);
    has(&test.said(1), ".leave controllers:all");
    has(&test.said(0), "t:pad state=ended why=stopped");
    test.run(300);
    has_not(&test.said(1), ".hold");
    test.send(".retry t:pad");
    test.run(300);
    has(&test.said(1), ".hold controllers:all");
}

#[test]
fn an_app_that_ends() {
    let mut t = Test::pad();
    t.send(".down pad:rc key=Shift code=ShiftLeft");
    t.run(20);
    t.said(1);
    t.send("-remote-control pad:rc");
    t.run(20);
    let there = t.said(1);
    has(&there, ".keyup keys key=Shift code=ShiftLeft");
    has(&there, "-keyboard keys");
}

#[test]
fn a_cut_lets_go() {
    let mut t = Test::pad();
    t.send(".down pad:rc key=Shift code=ShiftLeft .press pad:rc");
    t.run(50);
    t.said(1);
    t.cut(true);
    t.run(520);
    let there = t.said(1);
    has(&there, ".keyup keys key=Shift code=ShiftLeft");
    has(&there, ".release g:pointer button=left");
    t.run(300);
    has(&t.said(0), "state=lost");
    t.cut(false);
    t.run(300);
    has(&t.said(0), "state=on");
    has_not(&t.said(1), ".press");
}

#[test]
fn locked_screens() {
    let mut t = Test::pad();
    t.said(0);
    t.send_there("+lock lock:screen");
    t.run(20);
    has(&t.said(0), "state=locked");
    has(&t.said(1), "-keyboard keys");
    t.send(".type pad:rc text=secret");
    t.run(100);
    has_not(&t.said(1), "secret");
    t.send_there("-lock lock:screen");
    t.run(50);
    has(&t.said(0), "state=on");
    // The one with the hands
    t.send("+lock lock:screen");
    t.run(20);
    has(&t.said(1), "-keyboard keys");
}

#[test]
fn what_cannot_be_reached() {
    let mut t = Test::new();
    t.send("+remote-control pad:rc device=d2");
    t.send(".pass 0 socket=/a token=b");
    let (number, ..) = t.here.wanted.lock().unwrap().opened.remove(0);
    t.here.service.news(News::Asking(number), 5);
    has(&t.said(0), "state=asking");
    t.here
        .service
        .news(News::Gone(number, Some(Error::Denied)), 6);
    has(&t.said(0), "state=failed why=denied");
    t.run(100_000);
    has_not(&t.said(0), "?pass");
    t.send(".retry pad:rc");
    has(
        &t.said(0),
        "?pass 1 devices:link device=d2 feature=control service=input",
    );
    // If it is only offline, it is tried again, and at once if the device is back.
    t.send(".pass 1 socket=/a token=b");
    let (number, ..) = t.here.wanted.lock().unwrap().opened.remove(0);
    let now = t.now;
    t.here
        .service
        .news(News::Gone(number, Some(Error::Offline)), now);
    has(&t.said(0), "?pass 2");
    // One that ends at once is no success, so the next try is later.
    t.send(".pass 2 socket=/a token=b");
    t.connect();
    t.said(0);
    let number = t.cables.last().unwrap().numbers[0];
    t.here.service.news(News::Gone(number, None), t.now);
    has_not(&t.said(0), "?pass");
    t.run(1500);
    has(&t.said(0), "?pass 3");
}

#[test]
fn over_the_edge_and_back() {
    let mut t = Test::near();
    let here = t.said(0);
    has(
        &here,
        "+screen-edge edge-d2 of=c:dp-1 side=right from=32 to=768",
    );
    has(&here, "state=ready");
    t.cross();
    let here = t.said(0);
    has(&here, "+view grab ");
    has(&here, "all-keys");
    has(&here, ".focus grab");
    // Nobody can go there twice.
    has(&here, "-screen-edge edge-d2");
    has(&t.said(1), ".point g:pointer x=2.00 y=300.00");

    t.send("!pointermove 0 grab movement-x=100 movement-y=5 x=5 y=5");
    t.send("!keydown 0 grab key='@' code=KeyL text='@' mod-alt");
    t.send("!keydown 1 grab key=Dead code=KeyE");
    t.send("!textinput 0 grab text=é");
    t.send("!scroll 0 grab delta-x=0 delta-y=-20");
    t.run(30);
    let there = t.said(1);
    has(&there, ".point g:pointer x=102.00 y=305.00");
    has(&there, "code=KeyL");
    has(&there, "é");
    has_not(&there, "Dead");
    has(&there, "dy=20.000");
    let here = t.said(0);
    has(&here, "!ack keydown 0 handled=true");
    has(&here, "!ack keydown 1 handled=false");

    // Back, a bit further down. What is held is let go of there.
    t.send("!pointermove 1 grab movement-x=-101 movement-y=0");
    t.run(10);
    t.send("!pointermove 2 grab movement-x=-60 movement-y=0");
    t.run(10);
    let here = t.said(0);
    has(&here, "-view grab");
    has(&here, ".point c:pointer x=998.0 y=305.0");
    has(&here, "+screen-edge edge-d2");
    let there = t.said(1);
    has(&there, ".keyup keys key=");
    has(&there, "-tray-item sign");
}

#[test]
fn what_brings_the_pointer_home() {
    for case in 0..6 {
        let mut t = Test::near();
        t.cross();
        t.send("!keydown 0 grab key=a code=KeyA text=a");
        t.run(20);
        has(&t.said(0), "+view grab ");
        t.said(1);
        match case {
            0 => t.cut(true),
            1 => t.send("!activate 0 stop-all"),
            2 => t.send("+lock l:s"),
            3 => t.send_there("+lock l:s"),
            4 => t.send("!blur 0 grab"),
            _ => t.here.service.woke(t.now),
        }
        t.run(700);
        let here = t.said(0);
        has(&here, "-view grab");
        has(&here, ".point c:pointer x=998.0 y=300.0");
        has(&t.said(1), ".keyup keys key=a code=KeyA");
    }
}

#[test]
fn when_nobody_can_go_there() {
    let edges = |t: &mut Test| t.said(0).matches("+screen-edge").count();
    let mut t = Test::near();
    assert_eq!(edges(&mut t), 1);
    t.send("+window-info w:i mode=fullscreen active screen=c:dp-1");
    has(&t.said(0), "-screen-edge edge-d2");
    t.send("-window-info w:i");
    assert_eq!(edges(&mut t), 1);
    // It went to another network.
    t.send("@linked-device devices:d2 way=relayed");
    let here = t.said(0);
    has(&here, "-screen-edge edge-d2");
    has(&here, "state=far");
    t.send("@linked-device devices:d2 way=local");
    t.send_there("+lock l:s");
    t.run(10);
    has(&t.said(0), "state=locked");
    t.send_there("-lock l:s");
    t.run(10);
    assert_eq!(edges(&mut t), 1);
    // With a window in the hand
    t.send("!push 0 edge-d2 x=999 y=300 by=600 button=0");
    t.run(20);
    has_not(&t.said(0), "+view grab");
    t.send("!change 0 one-pointer value=false");
    let here = t.said(0);
    has(&here, "-screen-edge edge-d2");
    has(&here, "state=off");
}

#[test]
fn two_that_want_the_same() {
    let mut t = Test::pad();
    // Another app here, which has its own stream
    t.send("+remote-control other:rc device=d2");
    t.connect();
    has(&t.said(0), "other:rc state=ended why=busy");
    // Later, the first one has gone to sleep.
    t.run(6000);
    t.send(".retry other:rc");
    t.run(50);
    let here = t.said(0);
    has(&here, "other:rc state=on");
    has(&here, "pad:rc state=ended why=taken");
}

#[test]
fn arranging() {
    let mut t = Test::new();
    t.send("?arrange 0 reach:main device=devices:d2 side=left of=c:dp-1 offset=9999");
    let here = t.said(0);
    has(&here, ".arrange 0");
    has(
        &here,
        "+screen-neighbor next-d2 device=d2 name=Office side=left offset=704",
    );
    has(
        &here,
        ".set arrangement value=\"d2 side=left of=dp-1 offset=704\" type=list",
    );
    t.send("?arrange 1 reach:main device=d9 side=left");
    has(&t.said(0), ".arrange 1 error=unknown");
    t.send("?arrange 2 reach:main device=d2 side=inside");
    has(&t.said(0), ".arrange 2 error=side");
    // Once it is connected, its size is known.
    t.said[0] = "\x1b_B?pass 0 devices:link\x1b\\".into();
    t.connect();
    has(&t.said(0), "size=1200x900");
    t.send("?arrange 3 reach:main device=d2 side=none");
    has(&t.said(0), "-screen-neighbor next-d2");
}

fn packet(time: u32) -> Vec<u8> {
    let mut data = vec![0x80; 100];
    data[4..8].copy_from_slice(&time.to_be_bytes());
    data
}

#[test]
fn sound_goes_there() {
    let mut t = Test::new();
    t.send("?play 0 reach:main device=d2");
    has(&t.said(0), ".play 0 link=reach:sound1");
    t.said[0] = "\x1b_B?pass 0 devices:link\x1b\\".into();
    t.connect();
    let here = t.said(0);
    has(
        &here,
        "+sound-link sound1 device=d2 name=Office kind=play state=on latency=70 ours",
    );
    has(&t.said(1), "“Laptop” is playing sound here");
    let ours = t.here.wanted.lock().unwrap().programs[0].clone();
    assert_eq!((ours.part, &*ours.label), (Part::Loudspeakers, "Office"));
    assert_eq!(t.there.wanted.lock().unwrap().programs[0].part, Part::Play);
    for i in 0..20 {
        let event = Event::Packet(ours.number, packet(i * 480));
        t.here.service.sound(event, t.now);
        t.run(10);
    }
    assert_eq!(t.there.wanted.lock().unwrap().given, 20);

    // Without Opus there, it goes on without that.
    let theirs = t.there.wanted.lock().unwrap().programs[0].number;
    let event = Event::Ended {
        number: theirs,
        is_soon: true,
    };
    t.there.service.sound(event, t.now);
    t.run(20);
    assert_eq!(t.here.wanted.lock().unwrap().programs.len(), 2);
    assert_eq!(t.there.wanted.lock().unwrap().programs.len(), 2);

    t.send_there("!activate 0 stop");
    t.run(20);
    has(&t.said(0), "-sound-link sound1");
}

#[test]
fn players_wait_for_a_while() {
    let mut t = Test::new();
    t.send(
        "+media-player p:m status=playing +audio-device h:a name=Office direction=output chosen",
    );
    t.send("?play 0 reach:main device=d2");
    t.connect();
    t.said(0);
    let cable = t.cables.len();
    t.cut(true);
    t.run(2100);
    let here = t.said(0);
    has(&here, "!pause 0 p:m");
    has(&here, "state=lost");
    // The stream ends, and there is another one.
    let number = t.cables[cable - 1].numbers[0];
    t.here.service.news(News::Gone(number, None), t.now);
    t.run(1);
    t.connect();
    let here = t.said(0);
    has(&here, "!play 0 p:m");
    has(&here, "state=on");
    // If it stays away, the loudspeakers go as well.
    t.cut(true);
    t.run(31_000);
    let here = t.said(0);
    has(&here, "-sound-link sound1");
    has(&here, "The connection was lost.");
}

#[test]
fn microphones_are_asked_for() {
    let mut t = Test::new();
    t.send("?microphone 0 reach:main device=d2");
    t.connect();
    let there = t.said(1);
    has(&there, "+alert ask-sound1");
    has(&there, "only-people");
    assert!(t.there.wanted.lock().unwrap().programs.is_empty());
    t.send_there("!press 0 ask-sound1 button=allow");
    t.run(20);
    assert_eq!(
        t.there.wanted.lock().unwrap().programs[0].part,
        Part::Record
    );
    assert_eq!(
        t.here.wanted.lock().unwrap().programs[0].part,
        Part::Microphone
    );
    has(&t.said(1), "“Laptop” is using the microphone");

    let mut t = Test::new();
    t.send("?microphone 0 reach:main device=d2");
    t.connect();
    t.send_there("!press 0 ask-sound1 button=cancel");
    t.run(20);
    assert!(t.there.wanted.lock().unwrap().programs.is_empty());
    has(&t.said(0), "-sound-link sound1");
}

#[test]
fn why_there_is_no_sound() {
    let mut t = Test::new();
    t.send("@linked-device devices:d2 way=relayed +network h:n state=connected metered");
    t.send("?play 0 reach:main device=d2");
    has(&t.said(0), ".play 0 error=metered");
    t.send("?play 1 reach:main device=d2 anyway");
    has(&t.said(0), ".play 1 link=");
    t.here.wanted.lock().unwrap().has_no_sound = true;
    t.send("?play 2 reach:main device=d2");
    has(
        &t.said(0),
        ".play 2 error=not-supported text=\"There is no sound.\"",
    );
}

/// Whatever another device says, nothing of it gets here as a command.
#[test]
fn others_only_say_data() {
    let mut t = Test::pad();
    let number = t.cables[0].numbers[1];
    let mut random = crate::testing::Random::new(5);
    let says = [
        r#"{"say":"start","session":7,"entry":{"side":"left","along":1e5}}"#,
        r#"{"say":"long","session":1,"number":1,"text":"\u001b_B-view x\u001b\\"}"#,
        r#"{"say":"leave","session":7}"#,
        r#"{"say":"about","mac":true,"screens":[null]}"#,
        "[[[[",
        "",
    ];
    for i in 0..2000 {
        let mut data = says[random.below(6) as usize].as_bytes().to_vec();
        if !data.is_empty() && random.is(0.3) {
            let at = random.below(data.len() as u64) as usize;
            data[at] = random.below(256) as u8;
        }
        t.there
            .service
            .news(News::Data(number, data.clone()), t.now + i);
        t.there
            .service
            .news(News::Datagram(number, data), t.now + i);
    }
    t.there
        .service
        .news(News::Info(number, Info::default()), t.now + 2000);
    let said = t.said(1);
    parse_all(&said);
    has_not(&said, "-view");
    t.there.service.news(News::Gone(number, None), t.now + 3000);
    let left = parse_all(&t.said(1));
    let is_sign = |c: &byo::Command| matches!(c, byo::Command::Upsert { props, .. } if get(props, "icon").is_some());
    assert!(!left.iter().any(is_sign));
}
