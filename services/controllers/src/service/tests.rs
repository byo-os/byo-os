use std::sync::mpsc;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    service: Service,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

const SCREEN: &str =
    "+screen compositor:main x=0 y=0 width=390 height=844 scale=1 main device=phone";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut service = Service::new(out, mpsc::channel().0);
        service.start();
        service.draw();
        take();
        Self {
            service,
            take: Box::new(take),
            now: Instant::now(),
        }
    }

    fn input(&mut self, input: Input) -> String {
        self.service.update(input, self.now);
        self.service.wait(self.now);
        self.service.draw();
        (self.take)()
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.input(Input::Commands(commands))
    }

    fn later(&mut self, millis: u64) -> String {
        self.now += Duration::from_millis(millis);
        self.service.wait(self.now);
        self.service.draw();
        (self.take)()
    }

    fn connect(&mut self, key: &str, lettering: Lettering) -> String {
        let info = Info {
            key: key.to_owned(),
            name: "A Pad".to_owned(),
            lettering,
            buttons: Button::ALL.to_vec(),
            sticks: 2,
            can_rumble: true,
            kind: "1234-5678".to_owned(),
            path: None,
        };
        self.input(Input::Real(News::Added(info, None)))
    }

    fn hold(&mut self, key: &str, all: &[Button], left: [f32; 2]) -> String {
        let mut state = State {
            left,
            ..State::default()
        };
        all.iter().for_each(|b| state.set(*b, 1.0));
        self.input(Input::Real(News::Changed(key.to_owned(), Box::new(state))))
    }

    fn start_game(&mut self, more: &str) -> String {
        self.send(&format!(
            "+window-info w:1 window=chess:w app-id=chess active
             +game-controls chess:pad window=w kind=custom {more} {{
                +game-control chess:jump on=south label=Jump
                +game-control chess:move on=left-stick
             }}"
        ))
    }
}

fn has(text: &str, part: &str) {
    assert!(text.contains(part), "no {part:?} in {text}");
}

fn has_no(text: &str, part: &str) {
    assert!(!text.contains(part), "{part:?} in {text}");
}

#[test]
fn a_game_hears_of_what_it_wants() {
    let mut t = Test::new();
    has(
        &t.connect("a", Lettering::Redmond),
        "+game-controller controller-1 name=\"A Pad\" lettering=redmond",
    );
    let out = t.start_game("");
    has(
        &out,
        "!game-layout 0 chess:pad lettering=generic labels=\"south=A\"",
    );
    let out = t.hold("a", &[Button::South], [0.0, 0.0]);
    has(&out, "!game-input 0 chess:pad player=1 values=\"jump=1\"");
    has(&out, "lettering=redmond");
    // Sticks wait for the answer, and buttons don't.
    has_no(&t.hold("a", &[Button::South], [0.5, 0.5]), "!game-input");
    let out = t.hold("a", &[], [1.0, 0.0]);
    has(
        &out,
        "!game-input 1 chess:pad player=1 values=\"jump=0 move=1,0\"",
    );
    has_no(&t.hold("a", &[], [0.0, 1.0]), "!game-input");
    has(
        &t.send("!ack game-input 1 handled=true"),
        "values=\"move=0,1\"",
    );
    // East does nothing there.
    has_no(&t.hold("a", &[Button::East], [0.0, 1.0]), "!game-input");
    // Another window is in front.
    let out = t.send("@window-info w:1 ~active +window-info w:2 window=notes:w active");
    has(&out, "values=\"move=0,0\"");
}

#[test]
fn what_was_held_before_doesnt_count() {
    let mut t = Test::new();
    t.connect("a", Lettering::Generic);
    t.hold("a", &[Button::South], [0.0, 0.0]);
    has_no(&t.start_game(""), "!game-input");
    has_no(&t.hold("a", &[], [0.0, 0.0]), "!game-input");
    has(
        &t.hold("a", &[Button::South], [0.0, 0.0]),
        "values=\"jump=1\"",
    );
}

#[test]
fn several_players() {
    let mut t = Test::new();
    t.connect("a", Lettering::Generic);
    t.connect("b", Lettering::Generic);
    t.start_game("players=2");
    has(
        &t.hold("b", &[Button::South], [0.0, 0.0]),
        "player=2 values=\"jump=1\"",
    );
    has(
        &t.hold("a", &[Button::South], [0.0, 0.0]),
        "player=1 values=\"jump=1\"",
    );
    // Whoever comes back is the same player.
    let out = t.input(Input::Real(News::Removed("a".to_owned())));
    has(&out, "-game-controller controller-1");
    has(&out, "player=1 values=\"jump=0\"");
    has(&t.connect("c", Lettering::Generic), "controller-1");
}

#[test]
fn everything_else_is_gone_through() {
    let mut t = Test::new();
    t.send("+window-info w:1 window=notes:w active");
    t.connect("a", Lettering::Generic);
    let out = t.hold("a", &[Button::DPadDown], [0.0, 0.0]);
    has(&out, ".keydown keys key=ArrowDown code=ArrowDown");
    has(
        &t.later(400),
        ".keydown keys key=ArrowDown code=ArrowDown repeat",
    );
    has(&t.hold("a", &[], [0.0, 0.0]), ".keyup keys key=ArrowDown");
    has(
        &t.hold("a", &[Button::Start], [0.0, 0.0]),
        ".keydown keys key=GamepadStart",
    );
    has(
        &t.hold("a", &[Button::Mode], [0.0, 0.0]),
        ".show-windows windows:manager",
    );
    has(&t.hold("a", &[], [1.0, 0.0]), "");
    has(&t.later(20), ".point compositor:pointer dx=");
    has(
        &t.hold("a", &[], [0.0, 0.0]),
        ".point compositor:pointer snap",
    );
    // The keyboard on the screen gets the buttons, and arrows from the stick.
    t.send("+keyboard keyboard:screen-keys steered");
    let out = t.hold("a", &[Button::West], [1.0, 0.0]);
    has(&out, ".keydown keys key=GamepadWest");
    has(&out, ".keydown keys key=ArrowRight");
    t.hold("a", &[], [0.0, 0.0]);
    t.send("!change 0 set-navigate value=false");
    has_no(&t.hold("a", &[Button::DPadDown], [0.0, 0.0]), ".keydown");
}

#[test]
fn a_controller_on_a_phone() {
    let mut t = Test::new();
    t.send(&format!("{SCREEN} +appearance s:a device=phone"));
    let out = t.start_game("for=board");
    has(&out, "+screen-inset inset bottom=");
    has(&out, "+view pane-0");
    has(&out, "?measure");
    let out = t.send(".measure 1 x=0 y=0 width=390 height=500");
    has(&out, "on-screen place=docked safe-area=\"0 0 0 0\"");
    has(&out, "jump circle");
    let jump = t
        .service
        .screen
        .layout
        .spots
        .iter()
        .find(|s| s.control == 0);
    let (x, y) = jump.unwrap().at.middle();
    let at = format!("pointer-id=7 pointer-type=touch client-x={x} client-y={y}");
    let out = t.send(&format!("!pointerdown 0 pane-0 {at}"));
    has(&out, "!ack pointerdown 0 handled=true capture");
    has(&out, "values=\"jump=1\"");
    has(
        &t.send(&format!("!pointerup 0 pane-0 {at}")),
        "values=\"jump=0\"",
    );
    // Another word on it while someone plays
    let out = t.send("@game-control chess:jump label=Swim");
    has(&out, "Swim");
    // A real one is better.
    has(&t.connect("a", Lettering::Generic), "-screen-inset inset");
}

#[test]
fn a_game_for_fingers() {
    let mut t = Test::new();
    t.send(&format!("{SCREEN} +appearance s:a device=phone"));
    has_no(&t.start_game("optional"), "+view pane-0");
    t.connect("a", Lettering::Generic);
    has(&t.hold("a", &[Button::South], [0.0, 0.0]), "jump=1");
}

#[test]
fn on_top_of_a_game() {
    let mut t = Test::new();
    t.send(&format!("{SCREEN} +appearance s:a device=phone"));
    let out = t.start_game("place=overlay");
    has_no(&out, "+screen-inset");
    has(&out, "+view area-0");
    has(&out, "place=overlay");
    has(&t.send("!change 0 set-show value=never"), "-view on-screen");
}

#[test]
fn a_phone_that_is_a_controller() {
    let mut t = Test::new();
    t.start_game("");
    let hold = ".hold controllers:all from=ana name=Phone state=\"south=1 left-stick=0,1\"";
    let out = t.send(hold);
    has(&out, "+game-controller controller-1 name=Phone");
    // It is held as it connects.
    has(&out, "values=\"jump=1 move=0,1\"");
    // Nothing stays pressed if the network is lost.
    let out = t.later(1300);
    has(&out, "-game-controller controller-1");
    has(&out, "jump=0 move=0,0");
    has_no(
        &t.send(".hold controllers:all from=ana state=\"south=x\""),
        "+game-controller",
    );
}

#[test]
fn only_the_game_that_is_played_rumbles() {
    let mut t = Test::new();
    t.connect("a", Lettering::Generic);
    t.start_game("");
    t.send(".rumble other:pad strong=1 time=100 .rumble chess:pad strong=1 weak=0.5 time=100000");
    t.later(10);
}

#[test]
fn a_controller_that_one_can_move() {
    let mut t = Test::new();
    t.send(&format!("{SCREEN} +appearance s:a device=phone"));
    t.send("!change 0 set-place value=floating");
    let out = t.start_game("for=board");
    lacks_takes(&out);
    let panel = |t: &Test| t.service.screen.layout.panel.unwrap();
    let old = panel(&t);
    let touch = |t: &mut Test, kind: &str, (x, y): (f64, f64)| {
        t.send(&format!(
            "!pointer{kind} 0 pane-0 pointer-id=3 pointer-type=touch client-x={x} client-y={y}"
        ))
    };
    let bar = (old.at.x + 60.0, old.at.y + 10.0);
    touch(&mut t, "down", bar);
    touch(&mut t, "move", (bar.0, bar.1 - 100.0));
    assert_eq!(panel(&t).at.y, old.at.y - 100.0);
    let out = touch(&mut t, "up", (bar.0, bar.1 - 100.0));
    has(&out, ".set set-moved value=");
    assert!((panel(&t).at.y - old.at.y + 100.0).abs() < 1.0);
    // Closing it is about this game.
    let close = panel(&t).close().middle();
    touch(&mut t, "down", close);
    has(&touch(&mut t, "up", close), "-view on-screen");
}

/// Everything else stays where it is.
fn lacks_takes(out: &str) {
    has(out, "+view pane-0");
    has_no(out, "+screen-inset");
    has_no(out, "+reserve");
}

#[test]
fn a_mouse_moves_the_controller() {
    let mut t = Test::new();
    t.send("+screen compositor:screen-1 x=0 y=0 width=1000 height=700 scale=2 main");
    t.send("!change 0 set-place value=floating");
    t.send("!change 0 set-show value=always");
    t.start_game("for=board");
    let mouse = |t: &mut Test, kind: &str, x: f64, y: f64| {
        t.send(&format!(
            "!pointer{kind} 0 pane-0 pointer-id=1 pointer-type=mouse client-x={x} client-y={y}"
        ))
    };
    mouse(&mut t, "move", 500.0, 505.0);
    mouse(&mut t, "down", 500.0, 505.0);
    t.send("!gotpointercapture 0 pane-0 pointer-id=1");
    has(&mouse(&mut t, "move", 480.0, 400.0), "+view pane-0 class");
    has(&mouse(&mut t, "up", 480.0, 160.0), ".set set-moved value=");
}

#[test]
fn the_controller_on_the_screen_has_its_own_pointer() {
    let mut t = Test::new();
    t.send("+screen compositor:screen-1 x=0 y=0 width=1000 height=700 scale=2 main");
    t.send("+window-info w:1 window=notes:w active");
    t.send("!change 0 set-place value=floating");
    let out = t.send("!change 0 set-show value=always");
    has(&out, "+view pane-0");
    let spot = |t: &Test, id: &str| {
        let wants = t.service.screen.wants().unwrap();
        let control = wants.controls.iter().position(|c| c.id == id).unwrap();
        let spots = &t.service.screen.layout.spots;
        let spot = spots.iter().find(|s| s.control == control);
        spot.unwrap().at.middle()
    };
    let mouse = |t: &mut Test, kind: &str, id: u8, (x, y): (f64, f64)| {
        t.send(&format!(
            "!pointer{kind} 0 pane-0 pointer-id={id} pointer-type=mouse client-x={x} client-y={y} seat=compositor:seat"
        ))
    };
    let stick = spot(&t, "left-stick");
    let (south, far) = (spot(&t, "south"), (stick.0 + 40.0, stick.1));
    mouse(&mut t, "down", 1, stick);
    mouse(&mut t, "move", 1, far);
    let out = t.later(20);
    has(&out, "+pointer stick-pointer seat=compositor:seat");
    has(
        &out,
        ".point stick-pointer x=500 y=350 screen=compositor:screen-1",
    );
    has(&out, ".point stick-pointer dx=");
    has_no(&out, "compositor:pointer");
    let out = mouse(&mut t, "up", 1, far);
    has(&out, ".point stick-pointer snap");
    // The buttons click with it, but it can't press them itself.
    has(
        &mouse(&mut t, "down", 1, south),
        ".press stick-pointer button=left",
    );
    has(
        &mouse(&mut t, "up", 1, south),
        ".release stick-pointer button=left",
    );
    has_no(&mouse(&mut t, "down", 2, south), ".press");
    // A real one moves the mouse.
    t.connect("a", Lettering::Generic);
    let out = t.hold("a", &[], [1.0, 0.0]) + &t.later(20);
    has(&out, "@pointer stick-pointer disabled");
    has(&out, ".point compositor:pointer dx=");
    t.hold("a", &[], [0.0, 0.0]);
    // It goes on from where it was.
    mouse(&mut t, "down", 1, stick);
    mouse(&mut t, "move", 1, far);
    let out = t.later(20);
    has(&out, ".point stick-pointer dx=0");
    has_no(&out, "x=500");
}
