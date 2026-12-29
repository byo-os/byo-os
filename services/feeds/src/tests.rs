//! An app, both sides, and a compositor, without processes. Time only passes when a test says so.

use std::collections::HashMap;

use byo::memory::Shared;
use byo::{Command, MessageKind, Prop};
use byo_kit::props::get;
use byo_remote_frames::codec::NoVideo;
use byo_remote_frames::feed::{Far, Near, Out};
use byo_remote_frames::memory::Picture;

use crate::{far, near, written};

fn parse(text: &str) -> Vec<Command> {
    byo::parser::parse(text).unwrap()
}

/// What commands look like, each in a line
fn text(commands: &[Command]) -> String {
    let text = String::from_utf8(written(commands)).unwrap();
    text.trim_start_matches("\x1b_B")
        .trim_end_matches("\x1b\\")
        .trim()
        .to_owned()
}

struct World {
    far: far::Side,
    near: near::Side,
    now: u64,
    is_connected: bool,
    /// What the orchestrator has got since someone looked
    said: Vec<Command>,
    /// What the app has got
    heard: Vec<Command>,
    /// The memory of the app
    memory: HashMap<String, Shared>,
}

impl World {
    fn new() -> Self {
        let mut world = Self {
            far: far::Side::new(Far::new(Box::new(NoVideo)), false, 1000),
            near: near::Side::new(Near::new(Box::new(NoVideo), false)),
            now: 1000,
            is_connected: false,
            said: Vec::new(),
            heard: Vec::new(),
            memory: HashMap::new(),
        };
        world.connect();
        world
    }

    fn connect(&mut self) {
        self.is_connected = true;
        self.far.connected();
        let hello = self.near.connected();
        self.far.hear(hello, self.now).unwrap();
    }

    fn disconnect(&mut self) {
        self.is_connected = false;
        self.far.disconnected();
        self.near.disconnected();
    }

    /// The app writes this.
    fn app(&mut self, commands: Vec<Command>) {
        let reply = self.far.from_app(commands, self.now);
        self.heard.extend(reply.back);
        assert!(reply.out.is_empty());
        if !reply.on.is_empty() {
            let batches = self.near.from_app(reply.on, self.now);
            self.said.extend(batches.into_iter().flatten());
        }
        self.pass(0);
    }

    /// So many milliseconds pass.
    fn pass(&mut self, time: u64) {
        for _ in 0..=time {
            let reply = self.far.tick(self.now);
            assert!(reply.on.is_empty());
            self.heard.extend(reply.back);
            for out in reply.out {
                if let Out::Send(message) = out
                    && self.is_connected
                {
                    self.near.hear(message, self.now).unwrap();
                }
            }
            let batches = self.near.poll(self.now);
            self.said.extend(batches.into_iter().flatten());
            for message in self.near.say() {
                if self.is_connected {
                    self.far.hear(message, self.now).unwrap();
                }
            }
            self.now += 1;
        }
        self.now -= 1;
    }

    /// The compositor writes this.
    fn compositor(&mut self, commands: &str) {
        let heard = self.far.to_app(parse(commands));
        self.heard.extend(heard);
        self.pass(0);
    }

    /// Draw a picture with one color, and return the props of a buffer that has it.
    fn draw(&mut self, name: &str, (width, height): (usize, usize), color: u32) -> Vec<Prop> {
        let length = (width * height * 4) as u64;
        let shared = Shared::new(length).unwrap();
        // SAFETY: Nobody makes it smaller.
        let mut memory = unsafe { memmap2::MmapMut::map_mut(shared.file()).unwrap() };
        let pixels = memory.as_chunks_mut::<4>().0.iter_mut();
        pixels
            .take(width * height)
            .for_each(|p| *p = color.to_le_bytes());
        let props = vec![
            shared.prop(),
            Prop::val("width", width.to_string()),
            Prop::val("height", height.to_string()),
            Prop::val("format", "argb8888"),
        ];
        self.memory.insert(name.to_owned(), shared);
        props
    }

    fn buffer(&mut self, name: &str, size: (usize, usize), color: u32, frame: u64) -> Command {
        let mut props = self.draw(name, size, color);
        props.push(Prop::val("frame", frame.to_string()));
        Command::Upsert {
            kind: "buffer".into(),
            id: name.into(),
            props,
        }
    }

    fn said(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.said)
    }

    fn heard(&mut self) -> String {
        text(&std::mem::take(&mut self.heard))
    }
}

/// What a command for a buffer shows: its size, and the first and the last pixel
fn shown(command: &Command) -> (usize, usize, u32, u32) {
    let (Command::Upsert { props, .. } | Command::Patch { props, .. }) = command else {
        panic!("{command:?}");
    };
    let picture = Picture::open(props).unwrap();
    let pixels = picture.pixels().as_chunks::<4>().0;
    let [first, last] = [pixels[0], pixels[pixels.len() - 1]].map(u32::from_le_bytes);
    (picture.width, picture.height, first, last)
}

#[test]
fn a_picture_of_another_computer() {
    let mut world = World::new();
    let first = world.buffer("b", (100, 70), 0xff11_2233, 0);
    let mut batch = vec![first];
    batch.extend(parse("+view v background-image=\"$buf(b)\""));
    world.app(batch);
    // The app has its memory back at once.
    assert_eq!(world.heard(), ".release b frame=0");
    let said = world.said();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(matches!(&said[0], Command::Upsert { .. }));
    assert_eq!(shown(&said[0]), (100, 70, 0xff11_2233, 0xff11_2233));
    assert!(text(&said[1..]).starts_with("+view v"));

    // Only the new picture is said, not that there is a new one.
    let next = world.buffer("b", (100, 70), 0x8011_2233, 1);
    world.app(vec![next]);
    let said = world.said();
    assert_eq!(said.len(), 1);
    assert!(matches!(&said[0], Command::Patch { .. }));
    assert_eq!(shown(&said[0]), (100, 70, 0x8011_2233, 0x8011_2233));

    // Both pieces of memory are being read, so the next one waits.
    let next = world.buffer("b", (100, 70), 0xff00_0000, 2);
    world.app(vec![next]);
    assert!(world.said().is_empty());
    let batches = world
        .near
        .released("b", &[Prop::val("frame", "1")], world.now);
    assert_eq!(shown(&batches[0][0]), (100, 70, 0xff00_0000, 0xff00_0000));

    world.app(parse("-buffer b"));
    assert_eq!(text(&world.said()), "-buffer b");
}

#[test]
fn only_the_damage() {
    let mut world = World::new();
    let first = world.buffer("b", (64, 64), 0xff00_0000, 0);
    world.app(vec![first]);
    world.said();
    // Everything has changed in the memory, but the app only says so for a part.
    let mut props = world.draw("b", (64, 64), 0xffff_ffff);
    props.push(Prop::val("frame", "1"));
    props.push(Prop::val("damage", "0 0 10 10"));
    world.app(vec![Command::Patch {
        kind: "buffer".into(),
        id: "b".into(),
        props,
    }]);
    assert_eq!(shown(&world.said()[0]), (64, 64, 0xffff_ffff, 0xff00_0000));
    // Without a new damage, it is all of it.
    world
        .near
        .released("b", &[Prop::val("frame", "2")], world.now);
    world.app(parse("@buffer b frame=2"));
    assert_eq!(shown(&world.said()[0]), (64, 64, 0xffff_ffff, 0xffff_ffff));
}

#[test]
fn another_size_comes_with_its_picture() {
    let mut world = World::new();
    let first = world.buffer("b", (10, 10), 0xff00_00ff, 0);
    world.app(vec![first]);
    let first = world.said();
    let (Command::Upsert { props, .. }, [_]) = (&first[0], &first[..]) else {
        panic!("{first:?}");
    };
    assert_eq!(get(props, "frame"), Some("1"));
    world.disconnect();
    let mut batch = vec![world.buffer("b", (20, 10), 0xff00_ff00, 1)];
    batch.extend(parse("@view v class=\"w-20\""));
    world.app(batch);
    world.app(parse("!ack click 0 handled=true"));
    world.pass(100);
    // Only the answer doesn't wait.
    assert_eq!(text(&world.said()), "!ack click 0 handled=true");
    world.connect();
    world.pass(1);
    let said = world.said();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(shown(&said[0]), (20, 10, 0xff00_ff00, 0xff00_ff00));
    // The numbers go on, so a late `.release` of the old one doesn't mean the new one.
    let (Command::Upsert { props, .. } | Command::Patch { props, .. }) = &said[0] else {
        panic!();
    };
    assert_eq!(get(props, "frame"), Some("2"));
}

#[test]
fn a_slow_connection_does_not_hold_up_windows() {
    let mut world = World::new();
    world.disconnect();
    let mut batch = vec![world.buffer("b", (10, 10), 0xff00_00ff, 0)];
    batch.extend(parse("+app-window w title=A"));
    world.app(batch);
    world.pass(1500);
    assert_eq!(text(&world.said()), "+app-window w title=A");
    world.connect();
    world.pass(1);
    let said = world.said();
    assert_eq!(said.len(), 1);
    assert_eq!(shown(&said[0]), (10, 10, 0xff00_00ff, 0xff00_00ff));
}

#[test]
fn what_cannot_be_read() {
    let mut world = World::new();
    world.app(parse(
        "+buffer b path=/nowhere/at/all width=10 height=10 frame=3
         +buffer c path=/proc/1/fd/1 modifier=0 width=10 height=10 frame=4
         ?buffer-formats 7 v",
    ));
    let heard = world.heard();
    let lines: Vec<&str> = heard.lines().collect();
    assert_eq!(lines.len(), 3, "{heard}");
    assert!(lines[0].starts_with(".release b frame=3 error="), "{heard}");
    assert!(lines[1].starts_with(".release c frame=4 error="), "{heard}");
    assert!(
        lines[2].starts_with(".buffer-formats 7 formats="),
        "{heard}"
    );
    assert!(world.said().is_empty());
}

fn frames(world: &mut World) -> usize {
    let heard = std::mem::take(&mut world.heard);
    let is_frame = |c: &&Command| matches!(c, Command::Response { .. });
    heard.iter().filter(is_frame).count()
}

#[test]
fn an_app_draws_no_more_than_what_arrives() {
    let mut world = World::new();
    let first = world.buffer("b", (10, 10), 0xff00_00ff, 0);
    world.app(vec![first]);
    world.pass(20);
    world.heard();
    // The first ones are answered before the compositor has, but not all at once.
    let mut count = 0;
    let mut asked = 0;
    for _ in 0..10 {
        world.app(parse(&format!("?frame {asked} v")));
        asked += 1;
        count += frames(&mut world);
        world.pass(17);
        count += frames(&mut world);
    }
    assert!((1..=8).contains(&count), "{count}");
    // Nobody sees it, so there is nothing more.
    world.pass(3000);
    assert_eq!(frames(&mut world), 0);
    // Now someone does.
    for seq in 0..asked {
        world.compositor(&format!(".frame {seq} time=5 refresh=16666"));
        world.pass(20);
    }
    assert_eq!(count + frames(&mut world), 10);

    // Without a connection, it only goes on slowly.
    world.disconnect();
    let next = world.buffer("b", (10, 10), 0xff00_0000, 1);
    world.app(vec![next]);
    world.app(parse("?frame 99 v"));
    world.compositor(".frame 99 time=5 refresh=16666");
    world.pass(500);
    assert_eq!(frames(&mut world), 0);
    world.pass(600);
    assert_eq!(frames(&mut world), 1);
}

#[test]
fn apps_without_buffers() {
    let mut world = World::new();
    world.app(parse("+view v ?frame 0 v"));
    assert_eq!(text(&world.said()), "+view v\n?frame 0 v");
    assert!(world.heard().is_empty());
    world.compositor(".frame 0 time=5 refresh=16666 .release other frame=1");
    let heard = world.heard();
    assert!(heard.contains(".frame 0") && heard.contains(".release other"));
    // The clock is another one.
    assert!(
        !heard.contains("time=5 ") && !heard.ends_with("time=5"),
        "{heard}"
    );
}

#[test]
fn when_an_app_for_wayland_has_ended() {
    let far = Far::new(Box::new(NoVideo));
    let mut side = far::Side::new(far, true, 1000);
    let reply = side.from_app(parse("+environment display A=1 +view screen"), 1000);
    assert_eq!(text(&reply.on), "+view screen");
    assert!(!side.is_over(100_000) && side.is_over(200_000));
    side.from_app(parse("+app-window w1 +app-window w2"), 100_000);
    assert!(!side.is_over(1_000_000));
    side.from_app(parse("-app-window w1"), 1_000_000);
    assert!(!side.is_over(2_000_000));
    side.from_app(parse("-app-window w2"), 2_000_000);
    assert!(!side.is_over(2_004_000) && side.is_over(2_006_000));
}

/// Nothing of the other computer may say which memory of this one to show.
#[test]
fn whatever_the_other_side_says() {
    let mut side = near::Side::new(Near::new(Box::new(NoVideo), false));
    side.connected();
    let mut now = 1000;
    for command in [
        "+buffer b path=/etc/passwd width=1 height=1",
        "+buffer b shm=/x feed=1 color=\"srgb\" path=/etc/passwd",
        "@buffer b path=/etc/passwd frame=1",
        "+buffer b feed=-1",
        "+buffer b feed=nan",
        "+buffer b feed=99999999999999",
        "-buffer nobody",
    ] {
        let mut batches = side.from_app(parse(command), now);
        now += 5000;
        batches.extend(side.poll(now));
        assert!(batches.is_empty(), "{command}: {batches:?}");
    }
    // What is inside still has to be inside of something.
    let batches = side.from_app(parse("+buffer c path=/etc/passwd { +view v }"), now);
    assert_eq!(text(&batches[0]), "@buffer c {\n+view v\n}");
    side.released("b", &[Prop::flag("frame")], now);
    // More than anyone needs
    for number in 0..1000 {
        side.from_app(parse(&format!("+buffer b{number} feed={number}")), now);
    }
    now += 5000;
    assert!(side.poll(now).is_empty());
}

#[test]
fn both_kinds_of_messages() {
    let mut world = World::new();
    let first = world.buffer("b", (10, 10), 0xff00_00ff, 0);
    world.app(vec![first]);
    world.heard();
    // The compositor means its own memory, and the app has heard it already.
    world.compositor(".release b frame=1");
    assert!(world.heard().is_empty());
    let text = Command::Message {
        kind: MessageKind::Text,
        target: "b".into(),
        props: vec![Prop::val("text", "a")],
        body: None,
    };
    assert_eq!(world.far.to_app(vec![text.clone()]), [text]);
}
