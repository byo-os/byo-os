use std::sync::mpsc::Receiver;
use std::time::Duration;

use byo::parser::parse;
use byo_kit::icons::Picture;
use byo_kit::out::test_out;

use super::*;

struct Test {
    pickers: Pickers,
    take: Box<dyn Fn() -> String>,
    inputs: Receiver<Input>,
}

fn start() -> Test {
    let (out, take) = test_out();
    let (sender, inputs) = mpsc::channel();
    // Without a path, nothing is saved.
    let pickers = Pickers::new(out, Saved::default(), sender);
    pickers.start();
    Test {
        pickers,
        take: Box::new(take),
        inputs,
    }
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        self.pickers.input(Input::Commands(parse(payload).unwrap()));
        (self.take)()
    }

    /// Wait for threads until something is said.
    #[track_caller]
    fn until(&mut self, part: &str) -> String {
        let mut all = String::new();
        while !all.contains(part) {
            match self.inputs.recv_timeout(Duration::from_secs(20)) {
                Ok(input) => self.pickers.input(input),
                Err(_) => panic!("no {part:?} in {all}"),
            }
            all += &(self.take)();
        }
        all
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

/// A white picture in a file that is gone at the end
struct File(std::path::PathBuf);

impl File {
    fn new(name: &str) -> Self {
        let name = format!("byo-pickers-{name}-{}.png", std::process::id());
        let path = std::env::temp_dir().join(name);
        let picture = Picture {
            width: 100,
            height: 50,
            rgba: vec![255; 100 * 50 * 4],
        };
        let data = pixels::encode(&picture, pixels::Format::Png).unwrap();
        std::fs::write(&path, data).unwrap();
        Self(path)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn it_says_what_it_does() {
    let mut t = start();
    let out = (t.take)();
    for kind in TYPES {
        has(&out, kind);
    }
    has(&out, "annotation-view?save");
    has(&t.send("!ping 3 _"), "!ack ping 3 handled=true");
    has(&t.send("?what 4 app:x"), ".what 4 error=unhandled");
}

#[test]
fn names_of_others() {
    assert_eq!(whole("w", "app:x"), "app:w");
    assert_eq!(whole("other:w", "app:x"), "other:w");
    assert_eq!(whole("w", "x"), "w");
}

#[test]
fn a_well_that_opens() {
    let mut t = start();
    t.send("!resize 0 screen width=1000 height=800");
    let out = t.send("?expand 0 app:c kind=color-well value=\"#ff0000\" label=Ink");
    has(&out, ".expand 0 {");
    has(&out, "+view p1-well");
    has(&out, "background-color=\"#ff0000\"");
    let out = t.send("!click 0 p1-well seat=c:s");
    has(&out, "?measure 1 p1-well");
    has(&out, "!ack click 0 handled=true");
    let out = t.send(".measure 1 x=100 y=100 width=44 height=24");
    has(&out, "+view p1-over");
    has(&out, ".focus p1-over seat=c:s");
    has(&t.send("!press 0 p1-tab-sliders"), "+view p1-page-sliders");
    let out = t.send("!keydown 0 p1-over key=Escape");
    has(&out, "-view p1-over");
    // The app says what it was told, which changes nothing.
    let out = t.send("?expand 1 app:c kind=color-well value=\"#00ff00\"");
    has(&out, "background-color=\"#00ff00\"");
    t.send("-color-well app:c");
    assert!(t.pickers.items.is_empty() && t.pickers.numbers.is_empty());
}

#[test]
fn colors_of_the_screen() {
    let mut t = start();
    let out = t.send("?expand 0 app:c kind=color-picker value=\"#ff0000\"");
    lacks(&out, "eyedropper");
    let out = t.send("+capture-tool capture:capture colors");
    has(&out, "+button p1-eyedropper");
    let out = t.send("-capture-tool capture:capture");
    lacks(&out, "+button p1-eyedropper");
    has(&out, "p1-foot");
}

#[test]
fn a_dialog_for_a_color() {
    let mut t = start();
    let out = t.send("?expand 0 app:c kind=color-dialog value=\"#336699\" parent=w title=Ink");
    has(&out, "+app-window p1-window title=Ink");
    has(&out, "parent=app:w modal sheet");
    let out = t.send("!press 0 p1-choose");
    has(&out, "!select 0 app:c value=\"#336699\"");
    let out = t.send("!press 1 p1-cancel");
    has(&out, "!close 0 app:c");
}

#[test]
fn choosing_a_picture() {
    let file = File::new("choose");
    let mut t = start();
    let path = file.0.display();
    let out = t.send(&format!(
        "?expand 0 app:i kind=image-picker path='{path}' ratio=1:1 title=Portrait"
    ));
    has(&out, "+app-window p1-window title=Portrait");
    t.until("p1-stage");
    let out = t.send("!resize 0 p1-stage width=600 height=400");
    has(&out, "p1-stage-picture");
    let out = t.send("!press 0 p1-right");
    has(&out, "rotate=90deg");
    has(&out, "content=0°");
    has(&out, "content=\"100 %\"");
}

#[test]
fn drawing_on_a_picture() {
    let file = File::new("draw");
    let mut t = start();
    let path = file.0.display().to_string();
    let object = format!("app:a kind=annotation-view path='{path}' tools");
    let out = t.send(&format!(
        "?expand 0 {object} tool=rect color=\"#0000ff\" width=20"
    ));
    has(&out, "+view p1-stage");
    has(&out, "+color-well p1-color value=\"#0000ff\"");
    let out = t.until("!load");
    has(&out, "pages=1 width=100 height=50");
    // Twice as large as the picture, with space above and below it
    t.send("!resize 0 p1-stage width=200 height=200");
    let out = t.send("!pointerdown 0 p1-stage x=20 y=70 button=0 seat=c:s");
    has(&out, "!ack pointerdown 0 handled=true capture=true");
    lacks(&out, "!change");
    t.send("!pointermove 0 p1-stage x=60 y=90 buttons=1");
    let out = t.send("!pointerup 0 p1-stage x=60 y=90");
    has(&out, "!change 0 app:a data=");
    has(&out, "10,10 30,20");
    has(&out, "color=\"#0000ff\"");
    has(&out, "+state marks-app-a for=app:a");
    // What the app was told changes nothing.
    let data = "+page _ number=1 +rect _ at='10,10 30,20' color='#0000ff' width=4";
    let out = t.send(&format!(
        "?expand 1 {object} tool=rect color=\"#0000ff\" width=20 data=\"{data}\""
    ));
    has(&out, "+view p1-m");
    lacks(&out, "!change");

    // Its edge can be grabbed, it can get another color, and Delete removes it.
    let out = t.send("!press 0 p1-tool-select");
    has(&out, "!tool 0 app:a value=select");
    let out = t.send("!pointerdown 1 p1-stage x=20 y=80 button=0");
    has(&out, "!select 0 app:a selected");
    let out = t.send("!pointerup 1 p1-stage x=20 y=80");
    lacks(&out, "!change");
    let out = t.send(".do app:a name=color value=\"#00ff00\"");
    has(&out, "color=\"#00ff00\"");
    t.send(".do app:a name=undo");
    let out = t.send("!keydown 0 p1-stage key=Delete");
    has(&out, "!change 3 app:a");
    has(&out, "!select 1 app:a");
    let out = t.send("!keydown 1 p1-stage key=z mod-ctrl");
    has(&out, "10,10 30,20");
    has(&out, "redo");

    // Nothing is written until the app wants it.
    let to = File::new("drawn");
    let out = t.send(&format!("?save 7 app:a to='{}'", to.0.display()));
    lacks(&out, ".save");
    let out = t.until(".save 7");
    has(&out, "flattened");
    let drawn = pixels::read(&to.0, 100).unwrap();
    assert_eq!(drawn.rgba[(10 * 100 + 20) * 4..][..3], [0, 0, 255]);
    let old = pixels::read(&file.0, 100).unwrap();
    assert!(old.rgba.iter().all(|c| *c == 255));
}

#[test]
fn text_on_a_picture() {
    let file = File::new("text");
    let mut t = start();
    let path = file.0.display();
    t.send(&format!(
        "?expand 0 app:a kind=annotation-view path='{path}' tool=text"
    ));
    t.until("!load");
    t.send("!resize 0 p1-stage width=200 height=100");
    let out = t.send("!pointerdown 0 p1-stage x=20 y=20 button=0 seat=c:s");
    has(&out, "+text-field p1-field");
    has(&out, ".focus p1-field");
    let start = out.find("p1-field").unwrap() + 8;
    let digits: String = out[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    // What is said about another field doesn't count.
    let out = t.send("!input 0 p1-field0 value=no");
    lacks(&out, "+state");
    let first = t.send(&format!("!input 1 p1-field{digits} value='Hello'"));
    has(&first, "!change 0 app:a");
    has(&first, "unfinished");
    let out = t.send(&format!("!input 2 p1-field{digits} value='Hello there'"));
    has(&out, "!change 1 app:a");
    // The app says the first of them only now, which is old.
    let from = first.find("data='").unwrap() + 6;
    let old = first[from..].split('\'').next().unwrap();
    t.send(&format!(
        "?expand 1 app:a kind=annotation-view path='{path}' tool=text data='{old}'"
    ));
    let out = t.send(&format!("!change 0 p1-field{digits} value='Hello there'"));
    has(&out, "Hello there");
    has(&out, "!change 2 app:a");
    lacks(&out, "unfinished");
    // Without text, there is nothing.
    t.send("!pointerdown 1 p1-stage x=150 y=80 button=0 seat=c:s");
    let out = t.send("!keydown 0 p1-stage key=Escape");
    lacks(&out, "!change");
}

#[test]
fn marks_from_before_a_crash() {
    let file = File::new("crash");
    let path = file.0.display();
    let expand = format!("?expand 0 app:a kind=annotation-view path='{path}' tool=oval data=''");
    let mut old = start();
    old.send(&expand);
    old.until("!load");
    old.send("!resize 0 p1-stage width=100 height=50");
    old.send("!pointerdown 0 p1-stage x=5 y=5 button=0");
    old.send("!pointermove 0 p1-stage x=40 y=30 buttons=1");
    let out = old.send("!pointerup 0 p1-stage x=40 y=30");
    let mut lines = out.split(['\n', '\x1b']);
    let kept = lines.find(|l| l.starts_with("+state marks-app-a")).unwrap();

    // The orchestrator gives it to the next one before anything else.
    let mut new = start();
    new.send(kept);
    new.send(&expand);
    new.until("!load");
    let out = new.send("!resize 0 p1-stage width=100 height=50");
    has(&out, "+view p1-m");
    let out = new.send("!pointerdown 0 p1-stage x=60 y=10 button=0");
    lacks(&out, "!change");
    new.send("!pointermove 0 p1-stage x=90 y=30 buttons=1");
    let out = new.send("!pointerup 0 p1-stage x=90 y=30");
    has(&out, "5,5 40,30");
    has(&out, "60,10 90,30");
}

#[test]
fn printing() {
    let file = File::new("print");
    let mut t = start();
    let path = file.0.display();
    let out = t.send(&format!(
        "?expand 0 app:p kind=print-dialog paths='{path}\n{path}' title=Holidays parent=w"
    ));
    has(&out, "+app-window p1-window title=Print");
    has(&out, "parent=app:w modal sheet");
    let out = t.send("!configure 0 p1-window width=780 height=520 max-height=400");
    has(&out, "height=400");
    t.until("Sheet 1 of 2");
    let out = t.send("!change 0 p1-per-sheet value=2");
    has(&out, "Sheet 1 of 1");
    t.send("!change 1 p1-which value=some");
    let out = t.send("!change 2 p1-range value=1-7");
    has(&out, "There are only 2 pages");
    let out = t.send("!press 0 p1-print");
    lacks(&out, "!print");
    t.send("!change 3 p1-which value=all");
    // Without a printer, or if someone wants that, it is a file.
    t.send("!change 4 p1-printer value=:pdf");
    let out = t.send("!press 1 p1-print");
    has(&out, "+file-dialog p1-file mode=save");
    has(&out, "name=Holidays.pdf");
    let out = t.send("!close 0 p1-file");
    has(&out, "-file-dialog p1-file");
    has(&t.send("!press 2 p1-cancel"), "!close 0 app:p");
}
