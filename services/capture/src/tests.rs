use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    capture: Capture,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
    seq: u64,
    folder: PathBuf,
}

impl Test {
    fn new(name: &str) -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = channel();
        let capture = Capture::new(out, sender, "capture".into());
        capture.start();
        let folder =
            std::env::temp_dir().join(format!("byo-capture-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let out = take();
        assert!(out.contains("+setting set-save-to"), "{out}");
        assert!(out.contains("+shortcut key-area "), "{out}");
        let mut test = Self {
            capture,
            inputs,
            take: Box::new(take),
            seq: 0,
            folder,
        };
        let folder = test.folder.to_string_lossy().into_owned();
        test.send("!resize 0 screen width=1000 height=800");
        test.send(&format!("!change 0 set-save-to value=\"{folder}\""));
        test
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.capture.now = Instant::now();
        self.capture.input(Input::Commands(commands));
        self.capture.wait();
        (self.take)()
    }

    fn event(&mut self, kind: &str, id: &str, props: &str) -> String {
        self.seq += 1;
        self.send(&format!("!{kind} {} {id} {props}", self.seq))
    }

    fn pointer(&mut self, kind: &str, x: u32, y: u32) -> String {
        let at = format!("client-x={x} client-y={y} button=0");
        self.event(kind, "overlay", &at)
    }

    /// Wait for what a thread does.
    fn wait(&mut self) -> String {
        let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
        self.capture.now = Instant::now();
        self.capture.input(input);
        (self.take)()
    }

    /// Some time goes by.
    fn later(&mut self, seconds: u64) -> String {
        self.capture.now += Duration::from_secs(seconds);
        self.capture.wait();
        (self.take)()
    }

    /// The compositor answers the last request with a picture of 2 × 1 pixels.
    fn answer(&mut self) -> String {
        let path = self.folder.join("pixels");
        std::fs::write(&path, [10, 20, 30, 0, 40, 50, 60, 0]).unwrap();
        let (seq, path) = (self.capture.requests, path.to_string_lossy().into_owned());
        self.send(&format!(
            ".screenshot {seq} path=\"{path}\" width=2 height=1 stride=8 format=xrgb8888 scale=1 \
             time=5"
        ))
    }

    fn files(&self) -> Vec<PathBuf> {
        let all = std::fs::read_dir(&self.folder).unwrap();
        let all = all.map(|e| e.unwrap().path());
        all.filter(|p| !p.ends_with("pixels")).collect()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn all_of_the_screen() {
    let mut t = Test::new("screen");
    let out = t.event("activate", "key-screen", "seat=compositor:seat");
    assert!(out.contains("?screenshot 1 screen"), "{out}");
    assert!(!out.contains("pointer"), "{out}");
    t.answer();
    let out = t.wait();
    assert!(out.contains("+view corner"), "{out}");
    let files = t.files();
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Screenshot 2") && name.ends_with(".png"),
        "{name}"
    );
    let picture = byo_kit::icons::decode(&std::fs::read(&files[0]).unwrap(), 100).unwrap();
    assert_eq!(picture.rgba, [30, 20, 10, 255, 60, 50, 40, 255]);
    // A click opens it.
    t.event(
        "pointerdown",
        "corner",
        "button=0 client-x=900 client-y=700",
    );
    let out = t.event("pointerup", "corner", "button=0 client-x=900 client-y=700");
    assert!(out.contains("?open 2 apps:opener paths="), "{out}");
    assert!(out.contains("-view corner"), "{out}");
}

#[test]
fn the_corner_waits_for_the_pointer() {
    let mut t = Test::new("corner");
    t.event("activate", "key-screen", "");
    t.answer();
    t.wait();
    t.event("pointerenter", "corner", "");
    assert!(!t.later(60).contains("-view corner"));
    t.event("pointerleave", "corner", "");
    assert!(t.later(60).contains("-view corner"));
}

#[test]
fn dragging_the_small_picture() {
    let mut t = Test::new("drag");
    t.event("activate", "key-screen", "");
    t.answer();
    t.wait();
    let out = t.event(
        "pointerdown",
        "corner",
        "button=0 client-x=900 client-y=700",
    );
    assert!(out.contains("capture=true"), "{out}");
    let out = t.event(
        "pointermove",
        "corner",
        "client-x=880 client-y=700 seat=compositor:seat",
    );
    assert!(
        out.contains("+drag drag") && out.contains("image/png,text/uri-list"),
        "{out}"
    );
    let id = t.capture.drags.keys().next().unwrap().clone();
    let out = t.send(&format!("?paste 7 {id} type=text/uri-list"));
    assert!(out.contains("file:///") && out.contains(".png"), "{out}");
    let out = t.send(&format!("?paste 8 {id} type=\"image/*\""));
    assert!(
        out.contains("type=image/png") && out.contains("path="),
        "{out}"
    );
    let out = t.event("dragend", &id, "action=copy");
    assert!(!out.contains("-drag"), "it is still needed: {out}");
    let out = t.send(&format!(".dropped {id} action=copy"));
    assert!(out.contains(&format!("-drag {id}")), "{out}");
}

#[test]
fn control_copies_it() {
    let mut t = Test::new("copy");
    t.event("activate", "key-screen-copy", "seat=compositor:seat");
    t.answer();
    let out = t.wait();
    assert!(
        out.contains("+clipboard picture1") && out.contains("image/png"),
        "{out}"
    );
    assert!(!out.contains("corner"), "{out}");
    assert!(t.files().is_empty());
    let out = t.send("?paste 3 picture1 type=\"text/plain\"");
    assert!(out.contains("no-such-type"), "{out}");
    let out = t.send("?paste 4 picture1 type=\"image/*\" inline");
    // The start of a PNG
    assert!(
        out.contains("data=\"iVBORw0KGgo") || out.contains("data=iVBORw0KGgo"),
        "{out}"
    );
    let out = t.send("+clipboard notes:c1 seat=compositor:seat types=text/plain");
    assert!(out.contains("-clipboard picture1"), "{out}");
}

#[test]
fn drawing_an_area() {
    let mut t = Test::new("area");
    let out = t.event("activate", "key-area", "seat=compositor:seat");
    assert!(
        out.contains("+view overlay") && out.contains("crosshair"),
        "{out}"
    );
    assert!(out.contains(".focus keys"), "{out}");
    let out = t.pointer("pointerdown", 100, 100);
    assert!(out.contains("capture=true"), "{out}");
    let out = t.pointer("pointermove", 300, 220);
    assert!(
        out.contains("content=200") && out.contains("content=120"),
        "{out}"
    );
    let out = t.pointer("pointerup", 300, 220);
    assert!(out.contains("-view overlay"), "{out}");
    assert!(
        out.contains("?screenshot") && out.contains("area=\"100 100 200 120\""),
        "{out}"
    );
    let removed = out.find("-view overlay").unwrap();
    assert!(
        removed < out.find("?screenshot").unwrap(),
        "it isn't on the picture"
    );
}

#[test]
fn escape_ends_it() {
    let mut t = Test::new("escape");
    t.event("activate", "key-area", "");
    let out = t.event("keydown", "overlay", "key=Escape");
    assert!(
        out.contains("-view overlay") && !out.contains("?screenshot"),
        "{out}"
    );
}

#[test]
fn choosing_a_window() {
    let mut t = Test::new("window");
    t.send("+window-info windows:n-info title=Notes order=10");
    t.event("activate", "key-area", "");
    let out = t.event("keydown", "overlay", "key=\" \"");
    assert!(out.contains("?measure 1 windows:n-root"), "{out}");
    t.send(".measure 1 x=100 y=100 width=400 height=300");
    let out = t.pointer("pointermove", 200, 200);
    assert!(
        out.contains("+view window") && out.contains("content=Notes"),
        "{out}"
    );
    let out = t.pointer("pointermove", 900, 700);
    assert!(out.contains("-view window"), "{out}");
    let out = t.pointer("pointerup", 200, 200);
    assert!(out.contains("?screenshot 2 windows:n-root alone"), "{out}");
    assert!(!out.contains("bare"), "{out}");
}

#[test]
fn the_bar_and_its_menu() {
    let mut t = Test::new("bar");
    let out = t.event("activate", "key-bar", "seat=compositor:seat");
    assert!(
        out.contains("+button do-take") && out.contains("+view handle-7"),
        "{out}"
    );
    let out = t.event("press", "mode-screen", "");
    assert!(out.contains(".set set-mode value=screen"), "{out}");
    assert!(out.contains("-view area"), "{out}");
    let out = t.event("press", "do-options", "seat=compositor:seat");
    assert!(
        out.contains("+popup options") && out.contains("order=890000"),
        "{out}"
    );
    assert!(!out.contains("microphone"), "only for videos: {out}");
    let out = t.event("activate", "timer-5", "");
    assert!(out.contains(".set set-timer value=5"), "{out}");
    let out = t.event("close", "options", "reason=done");
    assert!(
        out.contains("-popup options") && out.contains("order=1600000"),
        "{out}"
    );
    let out = t.event("press", "do-take", "");
    assert!(
        out.contains("+view countdown") && !out.contains("?screenshot"),
        "{out}"
    );
    assert!(t.later(1).contains("content=4"));
    let out = t.later(5);
    assert!(
        out.contains("-view countdown") && out.contains("?screenshot"),
        "{out}"
    );
}

#[test]
fn others_can_only_show_the_bar() {
    let mut t = Test::new("show");
    let out = t.send(".show capture:capture mode=window");
    assert!(
        out.contains("+view overlay") && !out.contains("?screenshot"),
        "{out}"
    );
    assert_eq!(t.capture.tool.as_ref().unwrap().mode, Mode::Window);
}

#[test]
fn someone_else_records() {
    let mut t = Test::new("others");
    let out = t.send("+screen-recording compositor:recording");
    assert!(out.contains("+tray-item others"), "{out}");
    let out = t.send("-screen-recording compositor:recording");
    assert!(out.contains("-tray-item others"), "{out}");
}

#[test]
fn a_picture_that_isnt_there() {
    let mut t = Test::new("error");
    t.event("activate", "key-screen", "");
    let out = t.send(".screenshot 1 error=locked");
    assert!(
        out.contains("+notification note-") && out.contains("locked"),
        "{out}"
    );
}

#[test]
fn a_color_of_the_screen() {
    let mut t = Test::new("color");
    let out = t.send("?color 7 capture:capture seat=compositor:seat");
    assert!(
        out.contains("?screenshot 1 screen") && !out.contains(".color"),
        "{out}"
    );
    t.answer();
    let out = t.wait();
    assert!(
        out.contains("+view colors") && out.contains("+view magnifier"),
        "{out}"
    );
    assert!(
        out.contains(".focus colors-keys seat=compositor:seat"),
        "{out}"
    );
    let at = |x: u32| format!("client-x={x} client-y=0 button=0");
    let out = t.event("pointermove", "colors", &at(0));
    assert!(out.contains("content=\"#1e140a\""), "{out}");
    let out = t.event("keydown", "colors", "key=ArrowRight");
    assert!(out.contains("content=\"#3c3228\""), "{out}");
    let out = t.event("pointerdown", "colors", &at(0));
    assert!(out.contains("capture=true"), "{out}");
    let out = t.event("pointerup", "colors", &at(0));
    assert!(out.contains(".color 7 value=\"#1e140a\""), "{out}");
    assert!(out.contains("-view colors"), "{out}");
}

#[test]
fn no_color_of_the_screen() {
    let mut t = Test::new("no-color");
    t.send("?color 1 capture:capture");
    t.answer();
    t.wait();
    let out = t.event("keydown", "colors", "key=Escape");
    assert!(
        out.contains(".color 1 error=cancelled") && out.contains("-view colors"),
        "{out}"
    );
    t.send("?color 2 capture:capture");
    let out = t.send(".screenshot 2 error=locked");
    assert!(out.contains(".color 2 error=locked"), "{out}");
    // Only one at a time, and what is still on its way for the old one is left alone.
    t.send("?color 3 capture:capture");
    let out = t.send("?color 4 capture:capture");
    assert!(out.contains(".color 3 error=cancelled"), "{out}");
    let out = t.send(".screenshot 3 error=locked");
    assert!(!out.contains(".color"), "{out}");
    let out = t.event("activate", "key-area", "");
    assert!(out.contains(".color 4 error=cancelled"), "{out}");
    let out = t.send("?color 5 capture:screen");
    assert!(out.contains(".color 5 error=unhandled"), "{out}");
}

#[test]
fn the_corner_stays_while_it_is_shared() {
    let mut t = Test::new("share");
    t.event("activate", "key-screen", "");
    t.answer();
    t.wait();
    let out = t.event("activate", "corner-share", "seat=c:s");
    assert!(out.contains("+share sharing anchor=corner paths="), "{out}");
    t.event("close", "corner-menu", "");
    t.event("pointerleave", "corner", "");
    assert!(!t.later(60).contains("-view corner"));
    // Nobody was chosen.
    let out = t.event("close", "sharing", "");
    assert!(out.contains("-share sharing"), "{out}");
    assert!(!out.contains("-view corner"), "{out}");
    t.event("activate", "corner-share", "");
    let out = t.event("done", "sharing", "");
    assert!(
        out.contains("-share sharing") && out.contains("-view corner"),
        "{out}"
    );
}

#[test]
fn pixels_around_the_pointer() {
    let mut t = Test::new("pixels");
    let out = t.send("?pixels 7 capture:capture size=3 y=4 since=12 last=\"5 4\"");
    assert!(out.contains("?screenshot 1 screen"), "{out}");
    for part in ["around=\"3 3\"", "y=4", "since=12", "last=\"5 4\""] {
        assert!(out.contains(part), "no {part} in {out}");
    }
    // That isn't someone else who records.
    let out = t.send("+screen-recording compositor:recording");
    assert!(!out.contains("+tray-item"), "{out}");
    let out = t.send(".screenshot 1 error=locked");
    assert!(out.contains(".pixels 7 error=locked"), "{out}");
    t.send("?pixels 8 capture:capture");
    let path = t.folder.join("pixels");
    std::fs::write(&path, [3, 2, 1, 255]).unwrap();
    let picture = format!("path=\"{}\" width=1 height=1 stride=4", path.display());
    let out = t.send(&format!(
        ".screenshot 2 {picture} format=xrgb8888 scale=2 time=13 x=5 y=4"
    ));
    assert!(out.contains(".pixels 8 x=5 y=4 size=1"), "{out}");
    assert!(out.contains("pixels=010203"), "{out}");
}

const TWO_SCREENS: &str = "+screen c:dp-1 x=0 y=0 width=1000 height=800 scale=1 main
    +screen c:dp-2 x=-600 y=100 width=600 height=500 scale=1";

#[test]
fn a_picture_of_each_screen() {
    let mut t = Test::new("each-screen");
    let out = t.send(TWO_SCREENS);
    assert!(
        out.contains("+view all-screens") && out.contains("left-[-600px]"),
        "{out}"
    );
    let out = t.event("activate", "key-screen", "seat=compositor:seat");
    assert!(
        out.contains("?screenshot 1 all-screens area=\"0 100 600 500\""),
        "{out}"
    );
    t.answer();
    let out = t.wait();
    assert!(
        out.contains("?screenshot 2 all-screens area=\"600 0 1000 800\""),
        "{out}"
    );
    t.answer();
    assert!(!t.wait().contains("?screenshot"));
    assert_eq!(t.files().len(), 2);

    // To the clipboard, only the one that someone uses
    t.send("+space w:s2 number=2 current shown screen=c:dp-2");
    let out = t.event("activate", "key-screen-copy", "seat=compositor:seat");
    assert!(out.contains("area=\"0 100 600 500\""), "{out}");
    let out = t.send("-screen c:dp-2");
    assert!(out.contains("-view all-screens"), "{out}");
}

#[test]
fn an_area_of_another_screen() {
    let mut t = Test::new("other-screen");
    t.send(TWO_SCREENS);
    let out = t.event("activate", "key-area", "seat=compositor:seat");
    assert!(out.contains("+view everywhere"), "{out}");
    for (kind, x, y) in [("down", -500, 200), ("move", -300, 300), ("up", -300, 300)] {
        let at = format!("client-x={x} client-y={y} button=0");
        let out = t.event(&format!("pointer{kind}"), "overlay", &at);
        if kind == "up" {
            assert!(out.contains("area=\"100 200 200 100\""), "{out}");
        }
    }
}
