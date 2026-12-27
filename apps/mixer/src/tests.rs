use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>);

const SOUND: &str = "+audio-system h:audio name=PipeWire streams links levels \
    +audio-device h:sound1 name=Speakers direction=output volume=0.5 chosen \
    +audio-device h:sound2 name=Headset direction=output volume=1 \
    +audio-device h:sound3 name=Mic direction=input volume=0.8 chosen \
    +audio-stream h:sound4 name=Web app-id=web direction=output detail=\"A film\" volume=0.4 device=sound1 \
    +audio-stream h:sound5 name=Web app-id=web direction=output detail=\"A song\" volume=0.6 device=sound2 device-chosen \
    +audio-stream h:sound6 name=Radio app-id=radio direction=output volume=1 muted device=sound1 \
    +application a:org_example_Radio app-id=org.example.Radio name=Radio";

const PORTS: &str = "+audio-port h:port10 of=sound1 direction=input channel=FL number=0 \
    +audio-port h:port11 of=sound1 direction=input channel=FR number=1 \
    +audio-port h:port12 of=sound1 direction=output channel=FL number=0 monitor \
    +audio-port h:port20 of=sound2 direction=input channel=FL number=0 \
    +audio-port h:port30 of=sound3 direction=output channel=MONO number=0 \
    +audio-port h:port40 of=sound4 direction=output channel=FL number=0 \
    +audio-port h:port41 of=sound4 direction=output channel=FR number=1 \
    +audio-link h:link1 from=port40 to=port10 +audio-link h:link2 from=port41 to=port11";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.show();
        let mut test = Self(app, Box::new(take));
        test.send("!ack x 0");
        test
    }

    fn with_sound() -> Self {
        let mut test = Self::new();
        test.send(SOUND);
        test
    }

    /// The same as the main loop does, without asking for levels
    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()), "{text}");
        self.0.draw();
        (self.1)()
    }

    /// The switchboard, 800 pixels wide
    fn with_board() -> Self {
        let mut test = Self::with_sound();
        test.send(PORTS);
        test.send("!change 0 mode value=switchboard");
        test.send("!resize 0 table width=800 height=500 scale=1");
        test
    }

    fn at(&self, id: &str, is_out: bool) -> String {
        let socket = self.0.board.socket(id, is_out).unwrap();
        let (x, y) = self.0.board.sockets[socket].at;
        format!("x={x} y={y}")
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

#[test]
fn without_sound() {
    let mut t = Test::new();
    assert!(t.0.board.cards.is_empty() && !t.0.model.is_there());
    let out = t.send(SOUND);
    has_all(
        &out,
        &["-view nothing", "+form-group output", "sound1=Speakers"],
    );
    let out = t.send("-audio-system h:audio");
    has_all(&out, &["Sound Isn’t Available"]);
}

#[test]
fn apps_and_devices() {
    let mut t = Test::new();
    let out = t.send(SOUND);
    has_all(
        &out,
        &[
            "sound2=Headset\\nsound1=Speakers",
            "Default (Speakers)",
            // Both of the browser are in one row.
            "2 streams",
            "mixed=Multiple Devices",
            "level-all-sound4",
            "app:org_example_Radio",
            "label=Unmute",
        ],
    );
    assert!(
        !out.contains("A film") && !out.contains("Apps using"),
        "{out}"
    );
    let out = t.send("!pointerdown 0 open-sound4");
    has_all(&out, &["A film", "A song", "level-sound5", "to-sound5"]);

    let out = t.send("!input 0 level-all-sound4 value=0.3");
    has_all(
        &out,
        &[
            ".set h:sound4 volume=0.30",
            ".set h:sound5 volume=0.30",
            "30%",
        ],
    );
    // It stays there until someone has let go of it, whatever comes in the meantime.
    let out = t.send("@audio-stream h:sound4 volume=0.35 @audio-stream h:sound5 volume=0.35");
    assert!(!out.contains("35%"), "{out}");
    t.send("!change 0 level-all-sound4 value=0.2");
    let out = t.send("@audio-stream h:sound4 volume=0.2 @audio-stream h:sound5 volume=0.25");
    has_all(&out, &["25%"]);

    let out = t.send("!press 0 mute-all-sound6");
    has_all(&out, &[".set h:sound6 muted=false"]);
    let out = t.send("!press 1 mute-sound1");
    has_all(&out, &[".set h:sound1 muted=true"]);
    let out = t.send("!change 0 to-all-sound4 value=sound2");
    has_all(
        &out,
        &[
            ".set h:sound4 device=h:sound2",
            ".set h:sound5 device=h:sound2",
        ],
    );
    let out = t.send("!change 1 to-sound5 value=default");
    has_all(&out, &[".set h:sound5 device=\"\""]);
    let out = t.send("!change 2 to-all-sound4 value=mixed");
    assert!(!out.contains(".set"), "{out}");
    let out = t.send("!change 0 choose-output value=sound2");
    has_all(&out, &[".set h:sound2 chosen=true"]);
}

#[test]
fn keys_for_the_volume() {
    let mut t = Test::with_sound();
    let out = t.send("!keydown 0 body key=ArrowUp mod-ctrl");
    has_all(&out, &[".set h:sound1 volume=0.55"]);
    let out =
        t.send("!keydown 1 body key=ArrowDown mod-ctrl !keydown 2 body key=ArrowDown mod-ctrl");
    has_all(
        &out,
        &[".set h:sound1 volume=0.50", ".set h:sound1 volume=0.45"],
    );
    let out = t.send("!keydown 3 body key=ArrowDown mod-ctrl mod-alt");
    has_all(&out, &[".set h:sound1 muted=true"]);
}

#[test]
fn levels() {
    let mut t = Test::with_sound();
    let now = Instant::now();
    t.0.ask_levels(now);
    let out = (t.1)();
    has_all(
        &out,
        &["?frame ", "h:sound1", "h:sound4", "h:sound5", "h:sound6"],
    );
    // The microphone only if someone wants that
    assert!(!out.contains("h:sound3"), "{out}");
    // Not again before the next frame
    assert_eq!(t.0.patience(now + LEVELS), None);
    let asked: Vec<_> =
        t.0.levels
            .asked
            .iter()
            .map(|(n, id)| (*n, id.clone()))
            .collect();
    assert_eq!(asked.len(), 4);
    let mut out = String::new();
    for (number, id) in asked {
        out += &t.send(&match &*id {
            "sound1" => format!(".level {number} peak=1"),
            "sound4" => format!(".level {number} peak=0.001"),
            "sound5" => format!(".level {number} peak=0.0316227766"),
            _ => format!(".level {number} error=not-supported"),
        });
    }
    has_all(
        &out,
        &[
            "@view bar-output width=100%",
            "@view bar-all-sound4 width=50%",
        ],
    );
    let frame = t.0.levels.frame.unwrap();
    t.send(&format!(".frame {frame} time=1"));
    assert_eq!(t.0.patience(now), Some(LEVELS));
    t.0.ask_levels(now + LEVELS);
    // What can't be heard isn't asked about again.
    assert!(!(t.1)().contains("h:sound6"));

    t.send("!change 0 preference-levels value=false");
    t.0.levels.frame = None;
    assert_eq!(t.0.patience(now), None);
    assert_eq!(
        [share_of(0.0), share_of(0.0001), share_of(7.0)],
        [0, 0, 100]
    );
}

#[test]
fn a_switchboard() {
    let t = Test::with_board();
    let board = &t.0.board;
    let of_side = |is_left| board.cards.iter().filter(move |c| c.is_left == is_left);
    let left: Vec<_> = of_side(true).map(|c| &*c.title).collect();
    // Nothing could record what the loudspeakers play.
    assert_eq!(left, ["Radio", "Web", "Web", "Mic"]);
    let right: Vec<_> = of_side(false).map(|c| &*c.title).collect();
    assert_eq!(right, ["Headset", "Speakers"]);
    // Two channels are one cable.
    assert_eq!(board.cables.len(), 1);
    assert!(t.0.painted.is_some());
}

#[test]
fn dragging_a_cable() {
    let mut t = Test::with_board();
    let (from, to) = (t.at("sound3", true), t.at("sound2", false));
    let out = t.send(&format!("!pointerdown 0 table button=0 {from}"));
    has_all(&out, &["!ack pointerdown 0 handled=true capture=true"]);
    let out = t.send(&format!("!pointermove 0 table {to}"));
    has_all(&out, &["+buffer cable-pixels", "border-accent"]);
    let out = t.send(&format!("!pointerup 0 table {to}"));
    has_all(&out, &[".link h:sound3 to=h:sound2"]);
    // The other way round, and dropped on the card
    t.send(&format!("!pointerdown 1 table button=0 {to}"));
    let (x, y) =
        t.0.board
            .cards
            .iter()
            .find(|c| c.id == "sound6")
            .unwrap()
            .at;
    let out = t.send(&format!("!pointerup 1 table x={} y={}", x + 20.0, y + 5.0));
    has_all(&out, &[".link h:sound6 to=h:sound2"]);
    // Not from a source to a source
    t.send(&format!("!pointerdown 2 table button=0 {from}"));
    let out = t.send(&format!("!pointerup 2 table x={} y={}", x + 20.0, y + 5.0));
    assert!(!out.contains(".link"), "{out}");
}

#[test]
fn taking_a_cable_out() {
    let mut t = Test::with_board();
    let [from, _, _, to] = t.0.board.curve_of(&t.0.board.cables[0]);
    let middle = format!("x={} y={}", (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    assert!(!t.send("!keydown 0 body key=Delete").contains(".unlink"));
    t.send(&format!("!pointerdown 0 table button=0 {middle}"));
    assert_eq!(t.0.picked_cable(), Some(0));
    let out = t.send("!keydown 1 body key=Delete");
    has_all(&out, &[".unlink h:sound4 to=h:sound1"]);
    t.send("!keydown 2 body key=Escape");
    assert_eq!(t.0.picked_cable(), None);
    let menu = format!("!pointerdown 1 table button=2 client-x=5 client-y=6 {middle}");
    let out = t.send(&menu);
    has_all(
        &out,
        &["+popup popup x=5 y=6", "pop-delete label=Disconnect"],
    );
    let out = t.send("!activate 0 pop-delete");
    has_all(&out, &[".unlink h:sound4 to=h:sound1"]);
    t.send("-audio-link h:link1 -audio-link h:link2");
    assert_eq!(t.0.picked_cable(), None);
}

#[test]
fn channels() {
    let mut t = Test::with_board();
    let out = t.send("!press 0 do-channels");
    has_all(&out, &["content=Left", "content=Right", "content=Mono"]);
    assert_eq!(t.0.board.cables.len(), 2);
    let (from, to) = (t.at("port30", true), t.at("port11", false));
    t.send(&format!("!pointerdown 0 table button=0 {from}"));
    let out = t.send(&format!("!pointerup 0 table {to}"));
    has_all(&out, &[".link h:port30 to=h:port11"]);
    // Something records now, so it can also record what is played.
    t.send("+audio-stream h:sound7 name=Tape direction=input volume=1");
    assert!(t.0.board.socket("port12", true).is_some());
    let out = t.send("!change 1 mode value=mixer");
    has_all(&out, &["-buffer cable-pixels", "Apps using the microphone"]);
}

#[test]
fn a_mac() {
    let mut t = Test::new();
    let out = t.send(
        "+audio-system h:audio name=CoreAudio streams \
         +audio-device h:sound80 name=Display direction=output volume=1 chosen fixed \
         +audio-stream h:sound10 name=Music app-id=com.example.Music direction=output fixed",
    );
    has_all(
        &out,
        &[
            "This device has no volume control",
            "supported on macOS yet",
            "Music",
        ],
    );
    for control in ["+slider", "to-all-", "mode value"] {
        assert!(!out.contains(control), "{control}: {out}");
    }
    assert!(draw::bars(&t.0).is_empty());
    let out = t.send("!activate 0 menu-switchboard");
    assert!(out.contains("handled=false"), "{out}");
    assert_eq!(t.0.mode(), Mode::Mixer);
}

#[test]
fn a_narrow_board() {
    let wide = |width: f64| Board::new(&Model::default(), width, false).wide;
    assert_eq!((wide(0.0), wide(680.0)), (232.0, 232.0));
    // Both sides and the cables fit into a phone.
    assert!(2.0 * (wide(390.0) + board::SIDE) + 60.0 < 390.0);
}
