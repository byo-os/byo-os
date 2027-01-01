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
        let data = pixels::encode(&picture, pixels::Format::Png, None).unwrap();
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
    let out = t.send("?expand 0 app:c kind=color-well value=\"#ff0000\" label=Ink popover");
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
    assert!(t.pickers.cx.groups.is_empty());
}

#[test]
fn a_well_that_is_a_bubble() {
    let mut t = start();
    let out = t.send("?expand 0 app:c kind=color-well value=\"#ff0000\" variant=bubble");
    has(&out, "w-tool h-tool p-1.5 skin-bubble");
    let out = t.send("!click 0 p1-well");
    has(&out, "skin-well-bubble-active");
    let out = t.send("?expand 1 app:c kind=color-well variant=bubble size=sm disabled");
    has(&out, "w-7 h-7 p-[5px] skin-bubble skin-bubble-disabled");
}

#[test]
fn one_panel_for_all_wells_of_an_app() {
    let mut t = start();
    t.send("!resize 0 screen width=1000 height=800");
    t.send("+window-info w:a_1-info window=app:one active");
    t.send("?expand 0 app:a kind=color-well value=\"#ff0000\" label=Ink");
    t.send("?expand 1 app:b kind=color-well value=\"#00ff00\" label=Paper");
    let out = t.send("!click 0 p1-well");
    has(&out, "?measure 1 w:a_1-root");
    has(&out, "skin-well-active");
    let out = t.send(".measure 1 x=100 y=100 width=400 height=300");
    has(&out, "+app-window p3-board title=Ink");
    has(&out, "x=510 y=100");
    has(&out, "parent=app:one");
    // The first well hears what is chosen, and shows it.
    let slide = "x=9 y=3 width=118 height=16 button=0";
    let out = t.send(&format!("!pointerdown 0 p3-s-brightness {slide}"));
    has(&out, "!input 0 app:a value=\"#000000\"");
    has(&out, "@view p1-well");
    let out = t.send(&format!("!pointerup 0 p3-s-brightness {slide}"));
    has(&out, "!change 0 app:a value=\"#000000\"");
    lacks(&out, "app:b");
    // The second one takes it over.
    let out = t.send("!click 1 p2-well");
    has(&out, "+app-window p3-board title=Paper");
    let out = t.send("!keydown 0 p3-wheel key=ArrowLeft");
    has(&out, "app:b value=");
    lacks(&out, "app:a");
    // The app changes its color, which the panel follows.
    let out = t.send("?expand 2 app:b kind=color-well value=\"#123456\" label=Paper");
    has(&out, "value=\"#123456\"");
    has(&out, "p3-hex");
    // Another click, and it is gone.
    has(&t.send("!click 2 p2-well"), "-app-window p3-board");
    assert_eq!(t.pickers.items.len(), 2);
    // It comes back where it was moved to.
    t.send("!click 3 p2-well");
    t.send(".measure 2 x=100 y=100 width=400 height=300");
    t.send("!configure 0 p4-board x=30 y=40 width=256 height=360");
    t.send("!close 0 p4-board");
    let out = t.send("!click 4 p1-well");
    has(&out, "+app-window p5-board title=Ink");
    has(&out, "x=30 y=40");
    has(&t.send("-window-info w:a_1-info"), "-app-window p5-board");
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
fn a_dialog_that_stays_open() {
    let mut t = start();
    let out = t.send("?expand 0 app:c kind=color-dialog value=\"#336699\" parent=w title=Ink");
    has(&out, "+app-window p2-board title=Ink");
    has(&out, "parent=app:w");
    lacks(&out, "modal");
    let out = t.send("!keydown 0 p2-s-brightness key=ArrowRight mod-shift");
    has(&out, "!change 0 app:c value=");
    // A well of the same app gets it.
    t.send("?expand 1 app:a kind=color-well value=\"#ff0000\"");
    has(&t.send("!click 0 p3-well"), "!close 0 app:c");
    let out = t.send("-color-dialog app:c");
    lacks(&out, "-app-window");
    has(&t.send("-color-well app:a"), "-app-window p2-board");
}

#[test]
fn a_dialog_that_waits() {
    let mut t = start();
    let out =
        t.send("?expand 0 app:c kind=color-dialog value=\"#336699\" parent=w title=Ink modal");
    has(&out, "+app-window p1-window title=Ink");
    has(&out, "parent=app:w modal sheet");
    // It is as high as what is in it.
    has(
        &t.send("!resize 0 p1-column width=256 height=401.5"),
        "height=402",
    );
    let out = t.send("!press 0 p1-choose");
    has(&out, "!select 0 app:c value=\"#336699\"");
    let out = t.send("!press 1 p1-cancel");
    has(&out, "!close 0 app:c");
}

#[test]
fn the_panel_of_the_platform() {
    let mut t = start();
    t.send("+native-widgets c:w types=\"color-dialog no-alpha\"");
    t.send("+window-info w:a_1-info window=app:one active");
    t.send("?expand 0 app:a kind=color-well value=\"#ff0000\" label=Ink popover");
    t.send("?expand 1 app:b kind=color-well value=\"#00ff0080\" label=Paper alpha");
    let out = t.send("!click 0 p1-well");
    has(
        &out,
        "+native-dialog p3-board kind=color title=Ink value=\"#ff0000\" parent=app:one modeless",
    );
    // What it says isn't said again until someone is done.
    let out = t.send("!input 0 p3-board value=\"#00aa00\"");
    has(&out, "!input 0 app:a value=\"#00aa00\"");
    lacks(&out, "native-dialog");
    let out = t.send("!change 0 p3-board value=\"#00bb00\"");
    has(&out, "!change 0 app:a value=\"#00bb00\"");
    has(
        &out,
        "+native-dialog p3-board kind=color title=Ink value=\"#00bb00\"",
    );
    // It can't do that, so ours comes.
    let out = t.send("!click 1 p2-well");
    has(&out, "-native-dialog p3-board");
    t.send(".measure 1 x=100 y=100 width=400 height=300");
    let out = t.send("!keydown 0 p4-wheel key=ArrowLeft");
    has(&out, "app:b value=");
    has(&t.send("!click 2 p2-well"), "-app-window p4-board");
    // One that can't stay open says what was chosen at the end.
    t.send("!click 3 p1-well");
    let out = t.send("!select 0 p5-board value=\"#0000ff\"");
    has(&out, "!change 2 app:a value=\"#0000ff\"");
    has(&out, "-native-dialog p5-board");
    t.send("!click 4 p1-well");
    has(&t.send("!close 0 p6-board"), "-native-dialog p6-board");
    // People can want ours anyway.
    t.send("+appearance s:look panels=byo");
    has(&t.send("!click 5 p1-well"), "?measure 2 p1-well");
}

#[test]
fn a_dialog_of_the_platform_that_waits() {
    let mut t = start();
    t.send("+native-widgets c:w types=color-dialog");
    let out =
        t.send("?expand 0 app:c kind=color-dialog value=\"#336699\" parent=w title=Ink modal");
    has(
        &out,
        "+native-dialog p1-window kind=color title=Ink value=\"#336699\" parent=app:w",
    );
    lacks(&out, "modeless");
    lacks(&t.send("!input 0 p1-window value=\"#ff0000\""), "app:c");
    let out = t.send("!select 0 p1-window value=\"#ff0000\"");
    has(&out, "!select 0 app:c value=\"#ff0000\"");
    has(&t.send("!close 0 p1-window"), "!close 0 app:c");
}

#[test]
fn some_pages_and_parts() {
    let mut t = start();
    let out = t.send("?expand 0 app:c kind=color-picker pages=crayons parts=\"\"");
    has(&out, "+view p1-page-crayons");
    for part in ["p1-tabs", "p1-foot", "p1-row"] {
        lacks(&out, part);
    }
    let out = t.send("?expand 1 app:c kind=color-picker pages=\"wheel,sliders\" parts=field alpha");
    has(&out, "+button p1-tab-sliders");
    has(&out, "+view p1-s-alpha");
    has(&out, "+text-field p1-hex");
    lacks(&out, "p1-tab-image");
    lacks(&out, "p1-keep");
    let out = t.send("?expand 2 app:c kind=color-picker disabled");
    has(&out, "opacity-50");
    has(
        &t.send("!keydown 0 p1-wheel key=ArrowLeft"),
        "handled=false",
    );
}

#[test]
fn pieces_in_step() {
    let mut t = start();
    t.send("?expand 0 app:h kind=color-slider channel=hue value=\"#ff0000\" group=ink");
    t.send("?expand 1 app:s kind=color-slider channel=saturation group=ink class=\"h-40\" orientation=vertical");
    let out = t.send("?expand 2 app:other kind=color-wheel value=\"#ffffff\"");
    has(&out, "+view p3-piece");
    // It has the color of the first one.
    let half = "x=59 y=3 width=118 height=16 button=0";
    let out = t.send(&format!("!pointerdown 0 p1-piece {half}"));
    has(&out, "!ack pointerdown 0 handled=true capture=true");
    has(&out, "!input 0 app:h value=\"#00ffff\"");
    has(&out, "p2-piece-fill");
    lacks(&out, "app:s");
    lacks(&out, "p3-piece");
    // Without a color, the hue stays the same.
    let out = t.send("!keydown 0 p2-piece key=ArrowDown mod-shift");
    has(&out, "!change 0 app:s value=\"#1");
    t.send("?expand 3 app:s kind=color-slider channel=saturation group=ink disabled");
    has(
        &t.send("!keydown 1 p2-piece key=ArrowDown"),
        "handled=false",
    );
}

#[test]
fn swatches_and_crayons() {
    let mut t = start();
    let out = t.send("?expand 0 app:s kind=color-swatches colors=\"#111111, #222222\"");
    has(&out, "+view p1-swatch-1");
    lacks(&out, "p1-swatch-2");
    let out = t.send("!pointerdown 0 p1-swatch-1 button=0");
    has(&out, "!change 0 app:s value=\"#222222\"");
    let out = t.send("!keydown 0 p1-piece key=ArrowLeft");
    has(&out, "value=\"#111111\"");
    // What was just used
    let out = t.send("?expand 1 app:r kind=color-swatches palette=recent");
    has(&out, "+view p2-swatch-0");
    let out = t.send("?expand 2 app:c kind=color-crayons");
    has(&out, "+layer p3-piece-row-5");
    let (x, y) = crayons::place(3);
    let at = format!("x={} y={}", x + crayons::APART / 2.0, y + 26.0);
    let out = t.send(&format!("!pointerdown 1 p3-piece {at} button=0"));
    has(
        &out,
        &format!("app:c value=\"{}\"", crayons::color(3).hex()),
    );
    assert_eq!(t.pickers.cx.saved.uses(3), 1);
}

#[test]
fn a_new_box() {
    let mut t = start();
    t.send("?expand 0 app:c kind=color-picker pages=crayons");
    let (x, y) = crayons::place(3);
    let at = format!("x={} y={}", x + crayons::APART / 2.0, y + 26.0);
    // The name of what the pointer is on
    let out = t.send(&format!("!pointermove 0 p1-box {at}"));
    has(&out, crayons::ALL[3].0);
    lacks(&t.send(&format!("!pointermove 1 p1-box {at}")), "p1-box");
    has(&t.send("!pointerleave 0 p1-box"), "Choose a crayon");
    let out = t.send("!pointerdown 0 p1-box button=2 client-x=5 client-y=6");
    has(&out, "+menu-item p1-do-box");
    has(&out, "disabled");
    t.send("!close 0 p1-menu");
    t.send(&format!("!pointerdown 1 p1-box {at} button=0"));
    let out = t.send("!pointerdown 2 p1-box button=2 client-x=5 client-y=6");
    lacks(&out, "disabled");
    has(&t.send("!activate 0 p1-do-box"), "+button p1-new-box");
    has(&t.send("!press 0 p1-old-box"), "+view p1-page-crayons");
    assert_eq!(t.pickers.cx.saved.uses(3), 1);
    t.send("!activate 1 p1-do-box");
    t.send("!press 1 p1-new-box");
    assert_eq!(t.pickers.cx.saved.uses(3), 0);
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
    has(&out, "content=100%");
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
    // On a phone, the form is below the preview.
    let out = t.send("!configure 1 p1-window width=390 height=700");
    has(&out, "width=390");
    has(&out, "w-full flex-1 min-h-0 flex-col");
    t.send("!configure 2 p1-window width=780 height=520");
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

mod scanner {
    use std::sync::Arc;

    use byo_cameras::frame::Frame;
    use byo_cameras::source::{Backend, Camera, Facing, Feed, Wish};

    use super::*;

    /// Cameras that all see the same code
    struct Fake(Vec<Camera>);

    struct Still(Frame);

    impl Feed for Still {
        fn next(&mut self) -> Result<Option<Frame>, String> {
            std::thread::sleep(Duration::from_millis(5));
            Ok(Some(self.0.clone()))
        }
    }

    impl Backend for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }

        fn list(&self) -> Result<Vec<Camera>, String> {
            Ok(self.0.clone())
        }

        fn open(&self, _: &Camera, _: Wish) -> Result<Box<dyn Feed>, String> {
            let code = qrcode::QrCode::new("https://example.org").unwrap();
            let (side, dark) = (code.width(), code.to_colors());
            let mut frame = Frame::plain(480, 320, [220, 128, 128]);
            for (at, y) in frame.pixels[..480 * 320].iter_mut().enumerate() {
                let (Some(x), Some(row)) =
                    ((at % 480).checked_sub(120), (at / 480).checked_sub(60))
                else {
                    continue;
                };
                let (x, row) = (x / 7, row / 7);
                if x < side && row < side && dark[row * side + x] == qrcode::Color::Dark {
                    *y = 20;
                }
            }
            Ok(Box::new(Still(frame)))
        }
    }

    fn with(names: &[(&str, Facing)]) -> Test {
        let cameras = names.iter().map(|(name, facing)| Camera {
            id: (*name).to_owned(),
            name: (*name).to_owned(),
            facing: *facing,
            turn: 0,
            device: String::new(),
        });
        let mut t = start();
        let all: Vec<Box<dyn Backend>> = vec![Box::new(Fake(cameras.collect()))];
        t.pickers.cx.cameras = Arc::new(all);
        t
    }

    const BOTH: [(&str, Facing); 2] = [("One", Facing::Front), ("Two", Facing::Back)];

    #[test]
    fn it_reads_a_code_once() {
        let mut t = with(&BOTH);
        t.send("+window-info w:a_1-info window=app:one app-id=org.a active");
        let mut out = t.send("?expand 0 app:s kind=code-scanner kinds=qr");
        has(&out, "+view p1-scan");
        has(&out, "?frame 1 p1-scan");
        out += &t.until("+button p1-flip");
        // Nobody has seen it yet.
        lacks(&out, "camera-use");
        let out = t.send(".frame 1 time=1 refresh=16666");
        has(&out, "+camera-use p1-on camera=One app-id=org.a");
        let mut out = t.until("!found 0 app:s");
        has(&out, "https://example.org");
        has(&out, "+buffer p1-pixels");
        has(&out, "$buf(p1-pixels)");
        out.clear();
        for _ in 0..40 {
            let input = t.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
            t.pickers.input(input);
            out += &(t.take)();
        }
        lacks(&out, "!found");
        let out = t.send("!press 0 p1-flip");
        has(&out, "-camera-use p1-on");
        has(&out, "camera=Two");
        let out = t.send("-code-scanner app:s");
        has(&out, "-camera-use p1-on");
        has(&out, "-buffer p1-pixels");
        assert!(t.pickers.items.is_empty());
    }

    #[test]
    fn it_is_off_if_nobody_sees_it() {
        let mut t = with(&BOTH);
        // On a phone, the one on the back comes first.
        t.send("?expand 0 app:s kind=code-scanner device=phone");
        t.until("+button p1-flip");
        has(&t.send(".frame 1 time=1"), "camera=Two");
        // The next question isn't answered.
        t.until("?frame 2 p1-scan");
        t.until("-camera-use p1-on");
        has(&t.send(".frame 2 time=1"), "+camera-use p1-on");
    }

    #[test]
    fn no_camera() {
        let mut t = with(&[]);
        t.send("?expand 0 app:s kind=code-scanner");
        let out = t.until("!problem 0 app:s");
        has(&out, "No camera was found.");
        has(&out, "+text p1-problem-text");
        lacks(&t.send(".frame 1 time=1"), "camera-use");
    }
}
