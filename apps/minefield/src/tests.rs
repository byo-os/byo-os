use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::board::tests::{board, show};

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

impl Test {
    /// There are mines in all corners but the upper right one.
    fn new() -> Self {
        let (out, take) = test_out();
        let app = App::new(out, Files::default(), None, 1);
        let mut test = Self {
            app,
            take: Box::new(take),
            goes_on: true,
        };
        test.play("*........ ......... ......... ......... *.......*");
        test
    }

    fn play(&mut self, rows: &str) {
        self.app.board = board(rows);
        let (width, height) = layout::needed(self.app.board.size, layout::CELL);
        self.send(&format!(
            "!resize 0 stage width={width} height={height} scale=1"
        ));
    }

    /// Without the pictures, which aren't commands
    fn output(&self) -> String {
        let out = (self.take)();
        let parts = out.split('\u{1b}').filter(|p| p.starts_with("_B"));
        parts.collect()
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            let now = self.app.now;
            self.goes_on &= self.app.update(command, now);
        }
        self.output()
    }

    /// Let time go by.
    fn wait(&mut self, milliseconds: u64) -> String {
        let end = self.app.now + Duration::from_millis(milliseconds);
        while let Some(due) = self.app.due().filter(|d| *d <= end) {
            self.app.tick(due);
        }
        self.app.now = end;
        self.output()
    }

    fn pointer(&mut self, kind: &str, at: usize, more: &str) -> String {
        let (x, y) = self.app.layout().place(at);
        let (x, y) = (x + 3.0, y + 3.0);
        self.send(&format!("!{kind} 0 field x={x} y={y} {more}"))
    }

    fn click(&mut self, at: usize, more: &str) -> String {
        self.pointer("pointerdown", at, more) + &self.pointer("pointerup", at, more)
    }

    fn keys(&mut self, keys: &str) -> String {
        let events = keys.split(' ').map(|key| {
            let key = if key == "Space" { " " } else { key };
            format!("!keydown 0 body key=\"{key}\" ")
        });
        let events: String = events.collect();
        self.send(&events)
    }

    fn hold(&mut self, values: &str) -> String {
        self.send(&format!("!game-input 0 pad player=1 values=\"{values}\""))
    }

    fn show(&self) -> String {
        show(&self.app.board)
    }
}

/// All but the mines
const OPEN: &str = "F1....... 11....... ......... 11.....11 F1.....1F";

#[test]
fn a_window() {
    let (out, take) = test_out();
    let app = App::new(out, Files::default(), None, 1);
    let out = take();
    assert!(out.contains("+app main app-id=org.byo.Minefield"), "{out}");
    assert!(out.contains("+view c-80") && !out.contains("+view c-81"));
    assert!(out.contains("+view mines-2") && out.contains("+view time-0"));
    // A cell, two digits of 010 and 000, and the face
    assert_eq!(out.matches("a=t,").count(), 4);
    assert!(app.due().is_none());

    let mut t = Test::new();
    t.send("!quit 0 main");
    assert!(!t.goes_on);
}

#[test]
fn uncovering() {
    let mut t = Test::new();
    let out = t.pointer("pointerdown", 1, "button=0 buttons=1");
    assert!(
        out.contains("!ack pointerdown 0 handled=true capture=true"),
        "{out}"
    );
    // It looks pressed until the button is released, or the pointer is elsewhere.
    assert!(
        out.contains("+view c-1 ") && out.contains("+view face"),
        "{out}"
    );
    let out = t.pointer("pointermove", 2, "buttons=1");
    assert!(
        out.contains("+view c-1 ") && out.contains("+view c-2 "),
        "{out}"
    );
    assert_eq!(t.app.board.state, State::Ready);
    t.pointer("pointerup", 1, "button=0");
    assert_eq!(t.app.board.state, State::Playing);
    assert!(t.show().starts_with("#1#"));
    t.click(5, "button=0");
    assert_eq!(t.show(), OPEN);
}

#[test]
fn leaving_the_field() {
    let mut t = Test::new();
    t.pointer("pointerdown", 1, "button=0 buttons=1");
    t.send("!pointermove 0 field x=1 y=1 buttons=1 !pointerup 0 field x=1 y=1 button=0");
    assert_eq!(t.app.board.state, State::Ready);
    t.pointer("pointerdown", 1, "button=0 buttons=1");
    t.send("!lostpointercapture 0 field");
    assert!(t.app.press.is_none());
}

#[test]
fn marks() {
    let mut t = Test::new();
    let out = t.pointer("pointerdown", 4, "button=2 buttons=2");
    assert!(
        out.contains("handled=true") && !out.contains("capture="),
        "{out}"
    );
    assert!(t.show().starts_with("####F"));
    // The left button does nothing there.
    t.click(4, "button=0");
    assert!(t.show().starts_with("####F"));
    t.click(4, "button=2");
    assert!(t.show().starts_with("####?"));
    let out = t.send("!activate 0 menu-marks");
    assert!(out.contains(".set preference-marks value=false"), "{out}");
    assert!(t.show().starts_with("#####"));
    t.click(4, "button=0 mod-ctrl");
    assert!(t.show().starts_with("####F"));
    t.click(4, "button=0 mod-meta");
    assert!(t.show().starts_with("#####"));
}

/// A number, with a flag on the only mine next to it
fn ready_for_chord() -> Test {
    let mut t = Test::new();
    t.click(1, "button=0");
    t.click(0, "button=2");
    assert!(t.show().starts_with("F1#"));
    t
}

#[test]
fn both_buttons() {
    let mut t = ready_for_chord();
    t.pointer("pointerdown", 1, "button=0 buttons=1");
    t.pointer("pointerdown", 1, "button=2 buttons=3");
    assert_eq!(t.app.pressed().len(), 6);
    t.pointer("pointerup", 1, "button=0 buttons=2");
    assert_eq!(t.show(), OPEN);

    let mut t = ready_for_chord();
    t.pointer("pointerdown", 1, "button=2 buttons=2");
    t.pointer("pointerdown", 1, "button=0 buttons=3");
    t.pointer("pointerup", 1, "button=2 buttons=1");
    assert_eq!(t.show(), OPEN);
}

#[test]
fn other_ways_for_that() {
    for more in ["button=1", "button=0 mod-shift"] {
        let mut t = ready_for_chord();
        t.click(1, more);
        assert_eq!(t.show(), OPEN, "{more}");
    }
    let mut t = ready_for_chord();
    t.pointer("dblclick", 1, "button=0");
    assert!(t.show().starts_with("F1#"), "it was the first click on it");
    t.pointer("dblclick", 1, "button=0");
    assert_eq!(t.show(), OPEN);
}

#[test]
fn fingers() {
    let mut t = Test::new();
    t.pointer("pointerdown", 0, "button=0 buttons=1 pointer-type=touch");
    t.wait(500);
    assert!(t.show().starts_with("F#"));
    t.pointer("pointerup", 0, "button=0 pointer-type=touch");
    assert!(t.show().starts_with("F#"));
    t.click(1, "button=0 pointer-type=touch");
    assert!(t.show().starts_with("F1#"));
    t.click(1, "button=0 pointer-type=touch");
    assert_eq!(t.show(), OPEN);
}

#[test]
fn a_phone() {
    let mut t = Test::new();
    t.send("!configure 0 w width=390 height=844 mode=maximized device=phone");
    let out = t.send("!change 0 level value=expert !resize 1 stage width=390 height=600 scale=2");
    assert!(out.contains("@view field class"), "{out}");
    let layout = t.app.layout();
    assert_eq!(layout.cell, layout::FINGER);
    let (x, y) = layout.place(0);
    let at = format!("x={} y={}", x + 5.0, y + 5.0);
    // It may still scroll, and then nothing is pressed.
    let out = t.send(&format!("!pointerdown 0 field {at} button=0"));
    assert!(!out.contains("capture=true"), "{out}");
    t.send("!pointercancel 0 field");
    assert!(t.app.press.is_none());
    // It is held, and both sides notice.
    t.send(&format!("!pointerdown 1 field {at} button=0"));
    t.wait(500);
    t.send(&format!(
        "!pointerdown 2 field {at} button=2 !pointerup 0 field {at} button=2"
    ));
    t.send(&format!("!pointerup 1 field {at} button=0"));
    assert!(t.show().starts_with("F#"));
}

#[test]
fn the_keyboard() {
    let mut t = Test::new();
    let out = t.keys("ArrowUp");
    assert!(out.contains("+view cursor"), "{out}");
    assert_eq!(t.app.cursor, Some(2 * 9 + 4));
    t.keys("Home PageUp f ArrowRight Space");
    assert!(t.show().starts_with("F1#"));
    t.keys("Enter");
    assert_eq!(t.show(), OPEN);
    let out = t.keys("Escape");
    assert!(out.contains("-view cursor"), "{out}");
    assert!(t.keys("x").contains("handled=false"));
}

#[test]
fn losing() {
    let mut t = Test::new();
    t.click(1, "button=0");
    t.click(0, "button=0");
    assert_eq!(t.app.board.state, State::Lost);
    let seconds = t.app.board.seconds;
    t.wait(3000);
    assert_eq!(t.app.board.seconds, seconds);
    t.click(2, "button=0");
    assert!(t.show().starts_with("X1#"));
    // The face is for a new game, if the button is released on it.
    t.send("!pointerdown 0 face x=5 y=5 button=0 !pointerup 0 face x=99 y=5 button=0");
    assert_eq!(t.app.board.state, State::Lost);
    t.send("!pointerdown 0 face x=5 y=5 button=0 !pointerup 0 face x=5 y=5 button=0");
    assert_eq!(t.app.board.state, State::Ready);
    assert_eq!(t.app.board.size, Level::Beginner.size().unwrap());
}

#[test]
fn the_clock() {
    let mut t = Test::new();
    t.wait(3000);
    assert_eq!(t.app.board.seconds, 0);
    t.click(1, "button=0");
    assert_eq!(t.app.board.seconds, 1);
    assert!(t.wait(3000).contains("+view time-2"));
    assert_eq!(t.app.board.seconds, 4);
    t.send("!configure 0 w width=300 height=400 minimized");
    t.wait(5000);
    t.send("!configure 0 w width=300 height=400");
    t.wait(1000);
    assert_eq!(t.app.board.seconds, 5);
}

#[test]
fn levels() {
    let mut t = Test::new();
    let out = t.send("!change 0 level value=expert");
    assert!(
        out.contains("@app-window w ") && out.contains("width=880"),
        "{out}"
    );
    assert!(out.contains("+view c-479"), "{out}");
    let out = t.send("!keydown 0 body key=1 mod-ctrl");
    assert!(
        out.contains("-view c-479") && out.contains("-view c-81"),
        "{out}"
    );
    assert_eq!(t.app.shown.len(), 81);
    t.send("!action 0 main name=intermediate");
    assert_eq!(t.app.board.size.mines, 40);
    // Not larger than what fits on the screen
    t.send("!configure 0 w width=500 height=560 max-width=800 max-height=500");
    let out = t.send("!activate 0 menu-expert");
    assert!(out.contains("width=800 height=500"), "{out}");
}

#[test]
fn a_field_of_ones_own() {
    let mut t = Test::new();
    let out = t.send("!activate 0 menu-custom");
    assert!(
        out.contains("+stepper size-mines min=10 max=285 value=50"),
        "{out}"
    );
    t.send("!change 0 size-mines value=285");
    let out = t.send("!change 0 size-width value=9 !change 0 size-height value=9");
    assert!(out.contains("max=64 value=64"), "{out}");
    let out = t.send("!change 0 size-mines value=20 !press 0 sheet-yes");
    assert!(out.contains("-app-window sheet"), "{out}");
    assert_eq!(t.app.board.size, Size::new(9, 9, 20));
    assert_eq!(t.app.saved.level, Level::Custom);
    t.keys("F2");
    assert_eq!(t.app.board.size.mines, 20);
}

#[test]
fn best_times() {
    let mut t = ready_for_chord();
    t.wait(2000);
    let out = t.click(1, "button=1");
    assert!(out.contains("+alert name"), "{out}");
    let out = t.send("!press 9 name button=ok text=\"Ana M\"");
    assert!(
        out.contains("\"3 seconds\"") && out.contains("\"Ana M\""),
        "{out}"
    );
    t.send("!press 0 sheet-no");
    assert!(t.app.sheet.is_none());

    // The same time isn't better.
    t.play("*........ ......... ......... ......... *.......*");
    t.click(1, "button=0");
    t.wait(2000);
    t.click(5, "button=0");
    assert_eq!(t.app.board.state, State::Won);
    assert!(t.app.sheet.is_none());

    // Who doesn't say a name still has the time.
    t.play("*........ ......... ......... ......... *.......*");
    t.click(1, "button=0");
    let out = t.click(5, "button=0");
    assert!(out.contains("field=\"Ana M\""), "{out}");
    t.send("!press 8 name button=ok text=\"\"");
    let best = Best {
        seconds: 1,
        name: saved::NOBODY.into(),
    };
    assert_eq!(t.app.saved.best[0], best);

    t.send("!press 0 sheet-reset");
    assert_eq!(t.app.saved.best[0], Best::default());
    assert_eq!(t.app.sheet, Some(Sheet::Best));
}

#[test]
fn colors() {
    let mut t = Test::new();
    let out = t.send("+appearance settings:look color-scheme=light");
    assert_eq!(out.matches("+view c-").count(), 45);
    let out = t.send("!activate 0 menu-color");
    assert!(out.contains(".set preference-color value=false"), "{out}");
    assert!(t.app.pieces.look().is_gray && !t.app.pieces.look().is_dark);
    t.send("!change 0 preference-color value=true");
    assert!(!t.app.pieces.look().is_gray);
    let out = t.send("!keydown 0 body key=\",\" mod-ctrl");
    assert!(out.contains("title=\"Minefield Settings\""), "{out}");
    t.send("!change 1 preference-in-color checked=false !close 0 preferences");
    assert!(t.app.pieces.look().is_gray);
}

#[test]
fn frames_from_files() {
    let folder = std::env::temp_dir().join(format!("byo-minefield-art-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("128")).unwrap();
    let picture = byo_kit::icons::Picture {
        width: 128,
        height: 128,
        rgba: vec![255; 128 * 128 * 4],
    };
    std::fs::write(folder.join("128/well.png"), picture.to_png().unwrap()).unwrap();
    let (out, take) = test_out();
    App::new(out, Files::of(&folder), None, 1);
    let out = take();
    assert!(
        out.contains(" @1.000x)\" background-image-slice=25"),
        "{out}"
    );
    assert_eq!(out.matches("background-image-slice").count(), 1);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_next_time() {
    let folder = std::env::temp_dir().join(format!("byo-minefield-app-{}", std::process::id()));
    let path = folder.join("game.txt");
    let open = |seed| {
        let (out, _) = test_out();
        App::new(out, Files::default(), Some(path.clone()), seed)
    };
    let mut app = open(5);
    app.start(Level::Intermediate);
    app.board.open(40);
    app.draw();
    let board = app.board.clone();
    drop(app);
    // As if it had crashed
    let app = open(6);
    assert_eq!((&app.board, app.saved.level), (&board, Level::Intermediate));
    // The clock goes on.
    assert!(app.due().is_some());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn with_a_controller() {
    let mut test = Test::new();
    test.hold("go=1,0");
    let start = test.app.cursor.unwrap();
    test.hold("go=0,0");
    test.hold("go=1,0");
    assert_eq!(test.app.cursor, Some(start + 1));
    test.wait(450);
    assert_eq!(test.app.cursor, Some(start + 3));
    test.hold("go=0,0 flag=1");
    assert!(test.app.board.cells[start + 3].mark != board::Mark::None);
    test.hold("flag=0 uncover=0");
}
