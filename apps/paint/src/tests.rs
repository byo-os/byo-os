use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::file::tests::Folder;
use crate::pixels::{Area, BLACK, WHITE};

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    inputs: mpsc::Receiver<Input>,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let app = App::new(out, sender, "paint".into());
        Self {
            app,
            take: Box::new(take),
            inputs,
        }
    }

    /// With a window that has nothing in it yet
    fn with_window() -> Self {
        let mut t = Self::new();
        t.app.create("");
        t.send(
            "!resize 0 stage1 width=600 height=400 !resize 1 paper1 scale=1 width=600 height=400",
        );
        t
    }

    /// What is written if others say this
    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        self.app.draw(Instant::now());
        (self.take)()
    }

    /// Wait until everything in threads is done.
    fn wait(&mut self) -> String {
        while !self.app.works.is_empty() {
            let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
            self.app.take(input);
        }
        self.send("")
    }

    fn window(&self) -> &Window {
        self.app.windows.values().next().unwrap()
    }

    fn at(&self, x: i32, y: i32) -> pixels::Color {
        self.window().board.sheet.image().get(x, y).unwrap()
    }

    /// Drag from one pixel of the image to another. The margin is 24.
    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) -> String {
        let at =
            |(x, y): (i32, i32)| format!("x={}.5 y={}.5 client-x={x} client-y={y}", x + 24, y + 24);
        self.send(&format!(
            "!pointerdown 0 paper1 button=0 {} !pointermove 0 paper1 {} !pointerup 0 paper1 {}",
            at(from),
            at(to),
            at(to)
        ))
    }
}

#[test]
fn a_new_image() {
    let mut t = Test::new();
    t.app.create("");
    let out = t.send("");
    assert!(out.contains("+app-window w1 title=Untitled"), "{out}");
    assert!(out.contains("+view tool1-pencil"), "{out}");
    assert!(out.contains("width=848 height=648"), "{out}");
    assert!(out.contains("+view edge1-se"), "{out}");
    // Nobody knows yet how large the window is.
    assert!(!out.contains("+buffer"), "{out}");
    let out = t.send("!resize 0 stage1 width=600 height=400");
    assert!(out.contains("+buffer pixels1"), "{out}");
    assert!(out.contains("background-image=$buf(pixels1)"), "{out}");
}

#[test]
fn drawing() {
    let mut t = Test::with_window();
    let out = t.drag((5, 5), (9, 5));
    assert!(out.contains("capture=true"), "{out}");
    assert!(out.contains("edited"), "{out}");
    assert_eq!((t.at(9, 5), t.at(10, 5)), (BLACK, WHITE));
    // The first picture was not read yet.
    assert!(!out.contains("damage="), "{out}");
    let out = t.send(".release paint:pixels1 frame=1");
    assert!(out.contains("@buffer pixels1 frame=2 damage="), "{out}");
    t.send("!keydown 0 body1 key=z code=KeyZ mod-ctrl");
    assert_eq!(t.at(9, 5), WHITE);
    let out = t.send("!activate 0 do1-redo-m");
    assert_eq!(t.at(9, 5), BLACK);
    assert!(out.contains("!ack activate 0 handled=true"), "{out}");
    // Another color, for the right button
    t.send("!pointerdown 1 color1-16 button=2");
    t.send("!pointerdown 2 paper1 button=2 x=44.5 y=44.5 !pointerup 1 paper1 x=44.5 y=44.5");
    assert_eq!(t.at(20, 20), [255, 0, 0, 255]);
    let out = t.send("!pointermove 5 paper1 x=26 y=27");
    assert!(out.contains("2, 3"), "{out}");
}

#[test]
fn tools_and_options() {
    let mut t = Test::with_window();
    let out = t.send("!pointerdown 0 tool1-rectangle button=0");
    assert!(out.contains("+view opt1-fill-both"), "{out}");
    t.send("!pointerdown 1 opt1-fill-inside button=0 !pointerdown 2 opt1-size-5 button=0");
    assert_eq!((t.app.tools.size(), t.app.tools.fill), (5, Fill::Inside));
    t.drag((10, 10), (20, 20));
    assert_eq!((t.at(15, 15), t.at(21, 21)), (BLACK, WHITE));
    t.send("!keydown 0 body1 key=]");
    assert_eq!(t.app.tools.size(), 8);
    t.send("!change 0 ink1-0 value=\"#336699\"");
    assert_eq!(t.app.tools.colors[0], [0x33, 0x66, 0x99, 255]);
    t.send("!press 0 do1-swap");
    assert_eq!(t.app.tools.colors[1], [0x33, 0x66, 0x99, 255]);
}

#[test]
fn selecting() {
    let mut t = Test::with_window();
    t.drag((5, 5), (9, 5));
    t.send("!pointerdown 3 tool1-select button=0");
    let out = t.drag((4, 4), (10, 8));
    assert!(
        out.contains("+view grip1-nw") && out.contains("7 × 5"),
        "{out}"
    );
    t.send("!keydown 0 body1 key=ArrowDown mod-shift");
    assert_eq!((t.at(5, 5), t.at(5, 15)), (WHITE, BLACK));
    // At its right edge, twice as wide
    t.send("!pointerdown 5 grip1-e client-x=100 client-y=100");
    t.send("!pointermove 5 grip1-e client-x=107 client-y=100 !pointerup 5 grip1-e");
    let area = t.window().board.selection.as_ref().unwrap().area;
    assert_eq!(area, Area::new(4, 14, 18, 19));
    let out = t.send("!keydown 1 body1 key=Escape");
    assert!(out.contains("-view grip1-se"), "{out}");
    assert!(t.window().board.selection.is_none());
}

#[test]
fn the_clipboard() {
    let mut t = Test::with_window();
    t.send("!pointerdown 0 tool1-select button=0");
    t.drag((0, 0), (9, 4));
    let out = t.send("!activate 0 do1-copy-m");
    assert!(out.contains("+clipboard copy2 types=image/png"), "{out}");
    // It is asked for before it is ready.
    let out = t.send("?paste 7 paint:copy2 type=\"image/*\"");
    assert!(!out.contains(".paste 7"), "{out}");
    let out = t.wait();
    assert!(out.contains(".paste 7 type=image/png path="), "{out}");
    let out = t.send("?paste 8 paint:copy2 type=text/plain");
    assert!(out.contains(".paste 8 error=no-such-type"), "{out}");
    let out = t.send("?paste 9 paint:copy2 type=image/png inline");
    assert!(out.contains(".paste 9 type=image/png data="), "{out}");
    // What we have copied can be pasted without asking anyone.
    t.send("!keydown 0 body1 key=v code=KeyV mod-ctrl");
    assert!(t.window().board.selection.as_ref().unwrap().is_floating());
    // Something of someone else
    let out = t.send("+clipboard browser:c1 types=\"text/html,image/png\"");
    assert!(out.contains("-clipboard copy2"), "{out}");
    let out = t.send("!activate 1 do1-new-clipboard-m");
    let seq = out
        .split("?paste ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let data = file::encode(&Image::new(3, 2, BLACK), Format::Png, 90, WHITE).unwrap();
    let data = BASE64_STANDARD.encode(data);
    t.send(&format!(".paste {seq} type=image/png data=\"{data}\""));
    t.wait();
    assert_eq!(t.app.windows.values().last().unwrap().size(), (3, 2));
}

#[test]
fn files() {
    let folder = Folder::new("files");
    let mut t = Test::with_window();
    t.drag((5, 5), (9, 5));
    let out = t.send("!activate 0 do1-save-m");
    assert!(
        out.contains("+file-dialog to1") && out.contains("name=Untitled.png"),
        "{out}"
    );
    let path = folder.0.join("a");
    t.send(&format!(
        "!select 0 to1 paths=\"{}\" filter=BMP",
        path.display()
    ));
    let out = t.wait();
    assert!(
        out.contains("title=a.bmp") && !t.window().is_changed(),
        "{out}"
    );
    // Another one with a name that the dialog hasn't seen
    let out = t.send(&format!(
        "!select 1 to1 paths=\"{}\" filter=BMP",
        path.display()
    ));
    assert!(out.contains("“a.bmp” already exists"), "{out}");
    t.send("!press 0 ask1-1 button=cancel");
    assert!(t.window().target.is_none());

    let mut other = Test::new();
    other.app.open(vec![folder.0.join("a.bmp")]);
    other.wait();
    assert_eq!((other.at(9, 5), other.window().size()), (BLACK, (800, 600)));
    // Someone else changes it.
    std::fs::write(folder.0.join("a.bmp"), "?").unwrap();
    // The first number was for reading the file.
    other.app.check(2);
    let out = other.send("");
    assert!(out.contains("was changed by another app"), "{out}");
    other.send("!press 0 ask2-1 button=keep");
    assert!(other.window().is_changed());
    other.app.open(vec![folder.0.join("missing.png")]);
    let out = other.wait();
    assert!(out.contains("“missing.png” couldn’t be opened"), "{out}");
}

#[test]
fn closing() {
    let mut t = Test::with_window();
    t.drag((5, 5), (9, 5));
    let out = t.send("!close 0 w1");
    assert!(out.contains("Save changes to “Untitled”?"), "{out}");
    t.send("!press 0 ask1-1 button=cancel");
    assert_eq!(t.app.windows.len(), 1);
    t.app.create("");
    let out = t.send("!quit 0 main");
    assert!(out.contains("Save changes"), "{out}");
    let out = t.send("!press 1 ask1-2 button=discard");
    assert!(
        t.app.windows.is_empty() && out.contains("-app-window w1"),
        "{out}"
    );
}

#[test]
fn another_size() {
    let mut t = Test::with_window();
    let out = t.send("!activate 0 do1-resize-m");
    assert!(
        out.contains("+app-window size1") && out.contains("value=800"),
        "{out}"
    );
    let out = t.send("!input 0 size1-width value=400");
    assert!(out.contains("value=300"), "{out}");
    let out = t.send("!press 0 size1-yes");
    assert!(out.contains("-app-window size1"), "{out}");
    assert_eq!(t.window().size(), (400, 300));
    // With the handle at the corner
    t.send("!pointerdown 0 edge1-se client-x=400 client-y=300");
    let out = t.send("!pointermove 0 edge1-se client-x=410 client-y=290");
    assert!(
        out.contains("+view ghost1") && out.contains("410 × 290"),
        "{out}"
    );
    t.send("!pointerup 0 edge1-se client-x=410 client-y=290");
    assert_eq!(t.window().size(), (410, 290));
}

#[test]
fn zooming() {
    let mut t = Test::with_window();
    let out = t.send("!press 0 do1-zoom-in");
    assert!(
        out.contains("150%") && out.contains(".scroll-to stage1"),
        "{out}"
    );
    let out = t.send("!activate 0 do1-fit-m");
    assert!(out.contains("58.7%"), "{out}");
    let out = t.send(
        "!pinch 0 hold1 phase=start x=100 y=100 !pinch 1 hold1 phase=move scale=4 x=100 y=100",
    );
    assert!(out.contains("200%"), "{out}");
}

#[test]
fn writing() {
    let mut t = Test::with_window();
    t.send("!pointerdown 0 tool1-text button=0");
    let out = t.drag((10, 10), (200, 60));
    assert!(out.contains("+text-field letters1-1"), "{out}");
    assert!(out.contains(".focus letters1-1"), "{out}");
    // The field knows what can be undone now.
    assert!(!out.contains("+menu-item do1-undo-m"), "{out}");
    t.send("!input 0 letters1-1 value=Hello");
    let out = t.send("!keydown 0 body1 key=Escape");
    assert!(out.contains("-view write1-1"), "{out}");
    assert!(t.window().board.writing.is_none());
}

#[test]
fn a_narrow_window() {
    let mut t = Test::with_window();
    let out = t.send("!configure 0 w1 width=390 height=800 device=phone");
    // The tools are the last thing in the window now.
    let below = out.split("@view rest1").nth(1).unwrap();
    assert!(
        below.find("+view colors1") < below.find("+view side1"),
        "{out}"
    );
    let out = t.send("!resize 2 stage1 width=390 height=500");
    assert!(out.contains("42.8%"), "{out}");
    // All of it can be seen, in the middle.
    let margin = t.window().lens.margin;
    assert!(margin.0 == 24.0 && margin.1 > 100.0, "{margin:?}");
    // Two fingers move it, once it is larger than the window.
    t.send("!pinch 0 hold1 phase=start source=touch x=200 y=200");
    t.send("!pinch 1 hold1 phase=move source=touch scale=5 x=200 y=200");
    let before = t.window().lens.scroll;
    let out = t.send("!pinch 2 hold1 phase=move source=touch scale=5 x=180 y=190");
    assert!(out.contains(".scroll-to stage1"), "{out}");
    let after = t.window().lens.scroll;
    assert_eq!((after.0 - before.0, after.1 - before.1), (20.0, 10.0));
    let out = t.send("!configure 1 w1 width=900 height=700");
    let beside = out.split("@view middle1").nth(1).unwrap();
    assert!(
        beside.find("+view side1") < beside.find("@view hold1"),
        "{out}"
    );
}
