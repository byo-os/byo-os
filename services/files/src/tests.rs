use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use byo_kit::out::test_out;

use byo::parser::parse;

use super::*;

pub(super) struct Test {
    pub(super) files: Files,
    pub(super) inputs: Receiver<Input>,
    pub(super) take: Box<dyn Fn() -> String>,
    pub(super) folder: PathBuf,
    /// All that `take` has returned
    pub(super) log: Rc<RefCell<String>>,
    /// What the compositor answers when it is asked where an icon is
    pub(super) place: &'static str,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Test {
    pub(super) fn new(name: &str) -> Self {
        // Nothing should get into the real trash, or be known about the real desktop.
        let data = std::env::temp_dir().join(format!("byo-files-data-{}", std::process::id()));
        // SAFETY: all tests set it to the same.
        unsafe { std::env::set_var("XDG_DATA_HOME", data) };
        let folder = std::env::temp_dir().join(format!("byo-files-{}-{name}", std::process::id()));
        for part in ["b/c", "a"] {
            std::fs::create_dir_all(folder.join(part)).unwrap();
        }
        for (name, content) in [
            ("n10.txt", "x"),
            ("n2.txt", "xxx"),
            (".h", ""),
            ("b/in.txt", ""),
        ] {
            std::fs::write(folder.join(name), content).unwrap();
        }
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let log = Rc::new(RefCell::new(String::new()));
        let written = log.clone();
        let take = move || {
            let out = take();
            written.borrow_mut().push_str(&out);
            out
        };
        Self {
            files: Files::new(out, sender),
            inputs,
            take: Box::new(take),
            folder,
            log,
            place: "error=unhandled",
        }
    }

    pub(super) fn path(&self, name: &str) -> String {
        self.folder.join(name).display().to_string()
    }

    pub(super) fn send(&mut self, commands: &str) -> String {
        self.files.update(Input::Commands(parse(commands).unwrap()));
        self.taken()
    }

    /// What was written, also after answers to where icons are
    fn taken(&mut self) -> String {
        let mut all = (self.take)();
        let mut at = 0;
        while let Some(i) = all[at..].find("?measure ") {
            at += i + "?measure ".len();
            let seq = all[at..].split(' ').next().unwrap_or_default();
            let answer = format!(".measure {seq} {}", self.place);
            self.files.update(Input::Commands(parse(&answer).unwrap()));
            all += &(self.take)();
        }
        all
    }

    /// Until something with that in it was written, as folders are read in the background.
    #[track_caller]
    pub(super) fn wait_for(&mut self, part: &str) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        let mut all = self.taken();
        while !all.contains(part) {
            let left = end.saturating_duration_since(Instant::now());
            let input = self.inputs.recv_timeout(left);
            self.files
                .update(input.unwrap_or_else(|_| panic!("no {part:?} in {all}")));
            all += &self.taken();
        }
        all
    }

    pub(super) fn open(&mut self, kind: &str, props: &str) -> String {
        let path = self.folder.display();
        let props = format!("?expand 0 app:f kind={kind} path=\"{path}\" {props}");
        self.send(&props) + &self.wait_for("count=")
    }
}

/// The names in the order that they were written.
fn names(out: &str) -> Vec<&str> {
    let all = [
        "n10.txt",
        "n2.txt",
        ".h",
        "in.txt",
        "content=a",
        "content=b",
        "content=c",
    ];
    let mut found: Vec<_> = all
        .iter()
        .flat_map(|n| out.match_indices(n).map(|(i, _)| (i, *n)))
        .collect();
    found.sort();
    let mut found: Vec<&str> = found.into_iter().map(|f| f.1).collect();
    found.dedup();
    found
}

#[test]
fn lists_and_selections() {
    let mut t = Test::new("lists");
    let out = t.open("file-view", "multiple");
    assert!(out.contains("count=4"), "{out}");
    assert_eq!(names(&out), ["content=a", "content=b", "n2.txt", "n10.txt"]);

    let out = t.send("!select 0 files:v1-p1 selected=2-3 current=3 seat=c:s");
    let wanted = format!(
        "!select 0 app:f paths=\"{}\\n{}\"",
        t.path("n2.txt"),
        t.path("n10.txt")
    );
    assert!(out.contains(&wanted), "{wanted} in {out}");
    let out = t.send("!open 0 files:v1-p1 index=2");
    assert!(
        out.contains(&format!("!open 0 app:f path=\"{}\"", t.path("n2.txt")))
            || out.contains(&format!("!open 0 app:f path={}", t.path("n2.txt"))),
        "{out}"
    );

    // The other way round, folders still come first. The selection moves with its files.
    let out = t.send("!sort 0 files:v1-p1 column=name descending");
    assert!(out.contains("sort=name descending"), "{out}");
    let options = "!options 0 app:f view=list sort=name descending=true";
    assert!(out.contains(options), "{out}");
    assert_eq!(names(&out), ["content=b", "content=a", "n10.txt", "n2.txt"]);

    // Only what the list wants exists.
    let out = t.send("!range 0 files:v1-p1 first=1 last=2");
    assert!(
        out.contains("-list-item v1-p1-r0") && out.contains("-list-item v1-p1-r3"),
        "{out}"
    );

    let out = t.send("!keydown 0 files:v1-root key=h mod-ctrl");
    assert!(out.contains("count=5"), "{out}");
}

#[test]
fn going_places() {
    let mut t = Test::new("places");
    t.open("file-view", "");
    let out = t.send("!open 0 files:v1-p1 index=1 seat=c:s");
    assert!(
        out.contains("!navigate 0 app:f path=") && out.contains("/b"),
        "{out}"
    );
    assert!(
        out.contains(".focus v1-p2 seat=c:s"),
        "the new list has it: {out}"
    );
    t.wait_for("in.txt");
    let out = t.send("!keydown 0 files:v1-root key=Backspace");
    assert!(out.contains("!navigate 1 app:f"), "{out}");
    let out = t.wait_for("count=");
    assert!(out.contains("selected=1-1"), "where one was: {out}");
    t.send("!keydown 1 files:v1-root key=ArrowLeft mod-alt");
    t.wait_for("in.txt");
    // The app repeats what it said at first, which isn't a wish to go back there.
    let path = t.folder.display().to_string();
    let out = t.send(&format!(
        "?expand 1 app:f kind=file-view path=\"{path}\" class=x"
    ));
    assert!(out.contains("in.txt"), "{out}");
}

#[test]
fn trees_and_columns() {
    let mut t = Test::new("trees");
    t.open("file-view", "view=tree");
    t.send("!pointerdown 0 files:v1-p1-r1-t button=0");
    let out = t.wait_for("in.txt");
    assert!(out.contains("count=6"), "{out}");
    t.send("!select 0 files:v1-p1 selected=1");
    let out = t.send("!keydown 0 files:v1-root key=ArrowLeft");
    assert!(out.contains("count=4"), "{out}");

    t.send("!keydown 1 files:v1-root key=4 mod-ctrl");
    let out = t.send("!select 1 files:v1-p2 selected=1");
    assert!(out.contains("+list-view v1-p3"), "{out}");
    t.wait_for("in.txt");
    let out = t.send("!keydown 2 files:v1-root key=ArrowRight seat=c:s");
    assert!(
        out.contains(".focus v1-p3") || out.contains("+list-view v1-p4"),
        "{out}"
    );
    let out = t.send("!select 2 files:v1-p2 selected=2");
    assert!(out.contains("-view v1-p3-pane"), "{out}");
    assert!(out.contains("+file-preview"), "{out}");
}

#[test]
fn changes_on_the_disk() {
    let mut t = Test::new("changes");
    t.open("file-view", "");
    std::fs::write(t.folder.join("n3.txt"), "").unwrap();
    let out = t.wait_for("count=5");
    assert!(out.contains("n3.txt"), "{out}");
    t.send("!select 0 files:v1-p1 selected=3");
    std::fs::remove_file(t.folder.join("n3.txt")).unwrap();
    let out = t.wait_for("!select 1 app:f");
    assert!(out.contains("count=4"), "{out}");
    let out = t.send("-file-view app:f");
    assert!(out.is_empty() && t.files.numbers.is_empty(), "{out}");
}

#[test]
fn what_is_opened_comes_from_its_icon() {
    let mut t = Test::new("from");
    t.open("file-view", "");
    t.place = "x=10 y=20 width=32 height=32";
    let from = "from=\"10.0 20.0 32.0 32.0\"";
    let out = t.send("!open 0 files:v1-p1 index=2");
    let open = &out[out.find("!open 0 app:f").expect("the app opens it")..];
    assert!(out.contains("?measure 0 v1-p1-r"), "{out}");
    assert!(open.contains(from), "{out}");

    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send("!keydown 0 files:v1-root key=\" \"");
    let look = &out[out.find("+app-window v1-peek").expect("it is shown")..];
    assert!(look.contains(from), "{out}");
    // It goes back there, and has to know that before it is closed.
    let out = t.send("!keydown 1 files:v1-root key=Escape");
    let back = out.find("@app-window v1-peek from=").expect("it goes back");
    let gone = out.find("-app-window v1-peek").expect("it is closed");
    assert!(back < gone && out[back..].contains(from), "{out}");
    // The icon was scrolled away meanwhile.
    t.send("!keydown 2 files:v1-root key=\" \"");
    t.place = "x=10 y=-90 width=32 height=32 hidden";
    let out = t.send("!keydown 3 files:v1-root key=Escape");
    assert!(out.contains("@app-window v1-peek from=\"\""), "{out}");
}

#[test]
fn looking_into_files() {
    let mut t = Test::new("peek");
    t.open("file-view", "");
    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send("!keydown 0 files:v1-root key=\" \"");
    assert!(
        out.contains("+app-window v1-peek title=")
            && out.contains("+file-preview v1-peek-file")
            && out.contains("autoplay"),
        "{out}"
    );
    // It is resized around its middle.
    t.send("!configure 0 files:v1-peek x=100 y=100 max-width=1280 max-height=700");
    let out = t.send("!select 1 files:v1-p1 selected=3");
    assert!(
        out.contains("v1-peek-file") && out.contains("n10.txt"),
        "{out}"
    );
    let out = t.send("!keydown 1 files:v1-root key=Escape");
    assert!(out.contains("-app-window v1-peek"), "{out}");
    t.send("!keydown 2 files:v1-root key=\" \"");
    let out = t.send("!close 0 files:v1-peek");
    assert!(out.contains("-app-window v1-peek"), "{out}");
    t.send("!keydown 3 files:v1-root key=\" \"");
    let out = t.send("-file-view app:f");
    assert!(out.contains("-app-window v1-peek"), "{out}");
}

#[test]
fn folders_that_are_not_there() {
    let mut t = Test::new("none");
    t.send("?expand 0 app:f kind=file-view path=/not/there");
    t.wait_for("This folder doesn’t exist");
}

fn dialog(t: &mut Test, props: &str) {
    let folder = t.folder.display();
    t.send(&format!(
        "?expand 0 app:d kind=file-dialog folder=\"{folder}\" {props}"
    ));
    t.wait_for("count=");
}

#[test]
fn opening() {
    let mut t = Test::new("open");
    dialog(
        &mut t,
        "mode=open parent=main filters=\"Images:*.png;Text:*.txt\"",
    );
    let out = t.send("!change 0 files:v1-foot-filter value=1");
    assert!(out.contains("count=4") && out.contains("value=1"), "{out}");
    let out = t.send("!select 0 files:v1-p1 selected=2");
    assert!(!out.contains("disabled"), "{out}");
    let out = t.send("!press 1 files:v1-foot-accept");
    let has_all = ["!select 0 app:d", "n2.txt", "filter=Text"];
    assert!(has_all.iter().all(|p| out.contains(p)), "{out}");
    let out = t.send("!close 0 files:v1-window");
    assert!(out.contains("!close 0 app:d"), "{out}");
}

#[test]
fn dialogs_of_the_platform() {
    let mut t = Test::new("platform");
    t.send("+native-widgets c:w types=file-dialog");
    let folder = t.folder.display().to_string();
    let props = "parent=main multiple filters=\"Images:*.png;Text:*.txt\"";
    let out = t.send(&format!(
        "?expand 0 app:d kind=file-dialog folder=\"{folder}\" {props}"
    ));
    let has_all = [
        "+native-dialog v1-window kind=files mode=open",
        "parent=app:main",
        "multiple",
    ];
    assert!(has_all.iter().all(|p| out.contains(p)), "{out}");
    assert!(!out.contains("app-window"), "{out}");
    let out = t.send("!select 0 files:v1-window paths=\"/a\\n/b\" filter=Text");
    assert!(
        out.contains("!select 0 app:d paths=\"/a\\n/b\" filter=Text"),
        "{out}"
    );
    let out = t.send("!close 0 files:v1-window");
    assert!(out.contains("!close 0 app:d"), "{out}");
    // It doesn't know places that aren't folders here.
    let out = t.send("?expand 1 app:e kind=file-dialog folder=remote://office/home");
    assert!(out.contains("+app-window"), "{out}");
    t.send("+native-widgets c:w types=\"file-dialog no-folder\"");
    let out = t.send("?expand 2 app:f kind=file-dialog mode=folder");
    assert!(out.contains("+app-window"), "{out}");
    let out = t.send("?expand 3 app:g kind=file-dialog mode=save");
    assert!(out.contains("+native-dialog"), "{out}");
    // On a phone, it is also there with our look.
    t.send("+appearance settings:look look=byo");
    let out = t.send("?expand 4 app:h kind=file-dialog mode=open photos");
    assert!(out.contains("+app-window"), "{out}");
    t.send("+native-widgets c:w types=\"file-dialog no-folder photo-picker\"");
    let out = t.send("?expand 5 app:i kind=file-dialog mode=open photos");
    assert!(
        out.contains("+native-dialog") && out.contains(" photos"),
        "{out}"
    );
}

#[test]
fn not_modal() {
    for (props, is_modal) in [("", true), ("modeless", false)] {
        let mut t = Test::new("modeless");
        let folder = t.folder.display().to_string();
        let out = t.send(&format!(
            "?expand 0 app:d kind=file-dialog folder=\"{folder}\" parent=main {props}"
        ));
        let window = out.lines().find(|l| l.contains("+app-window")).unwrap();
        assert!(window.contains("parent=app:main"), "{window}");
        assert_eq!(window.contains(" modal"), is_modal, "{window}");
        assert_eq!(window.contains(" sheet"), is_modal, "{window}");
    }
}

#[test]
fn saving() {
    let mut t = Test::new("save");
    dialog(&mut t, "mode=save name=n2.txt");
    let out = t.send("!press 0 files:v1-foot-accept");
    assert!(
        out.contains("already exists") && !out.contains("!select"),
        "{out}"
    );
    let out = t.send("!input 0 files:v1-foot-name value=new.txt");
    assert!(out.contains("-view v1-foot-ask"), "{out}");
    let out = t.send("!keydown 0 files:v1-outer key=Enter");
    assert!(
        out.contains("!select 0 app:d") && out.contains("new.txt"),
        "{out}"
    );
    // The question isn't about what is selected after it.
    t.send("!input 1 files:v1-foot-name value=n2.txt");
    has(&t.send("!press 1 files:v1-foot-accept"), "already exists");
    let out = t.send("!select 0 files:v1-p1 selected=1 current=1 seat=c:s");
    has(&out, "-view v1-foot-ask");
    t.send("!input 1 files:v1-foot-name value=\"../up\"");
    let out = t.send("!press 1 files:v1-foot-accept");
    assert!(!out.contains("!select"), "{out}");

    t.send("!press 2 files:v1-foot-folder");
    t.send("!input 2 files:v1-foot-folder-name value=made");
    t.send("!press 3 files:v1-foot-yes");
    assert!(Path::new(&t.path("made")).is_dir());
}

/// A view of files that can be changed, in which `n2.txt` is selected
fn editable(name: &str) -> Test {
    let mut t = Test::new(name);
    let out = t.open("file-view", "editable multiple");
    assert!(out.contains("draggable"), "{out}");
    t.send("!select 0 files:v1-p1 selected=2");
    t
}

#[test]
fn information() {
    let mut t = editable("info");
    let out = t.send("!keydown 0 files:v1-root key=i mod-ctrl");
    assert!(
        out.contains("+view v1-info ") && out.contains("content=n2.txt"),
        "{out}"
    );
    assert!(out.contains("info=true"), "{out}");
    let out = t.wait_for("@text v1-info-size");
    assert!(out.contains("content=\"3 bytes\""), "{out}");
    // It follows what is selected.
    let out = t.send("!select 1 files:v1-p1 selected=1-3");
    assert!(out.contains("content=\"3 files\""), "{out}");
    t.wait_for("content=\"4 bytes, 3 files\"");
    t.send("!select 2 files:v1-p1 selected=2");
    t.send("!change 0 files:v1-info-locked checked=true");
    let is_locked = |t: &Test| {
        t.folder
            .join("n2.txt")
            .metadata()
            .unwrap()
            .permissions()
            .readonly()
    };
    assert!(is_locked(&t));
    t.send("!change 1 files:v1-info-locked checked=false");
    assert!(!is_locked(&t));
    let out = t.send("!keydown 1 files:v1-root key=i mod-ctrl");
    assert!(out.contains("-view v1-info"), "{out}");
}

#[test]
fn sizes_and_columns() {
    let mut t = editable("sizes");
    let out = t.send("!activate 0 files:v1-do-column-kind");
    assert!(
        !out.contains("kind=Kind") && out.contains("size=Size 90 right"),
        "{out}"
    );
    t.send("!columns 0 files:v1-p2 widths=\"name=210 size=77\"");
    t.send("!keydown 0 files:v1-root key=1 mod-ctrl");
    let out = t.send("!keydown 1 files:v1-root key=\"+\" mod-ctrl");
    assert!(out.contains("item-width=144"), "{out}");
    let out = t.send("!keydown 2 files:v1-root key=2 mod-ctrl");
    assert!(
        out.contains("name=Name 210") && out.contains("size=Size 77"),
        "{out}"
    );
}

#[test]
fn folders_that_open_while_dragging() {
    let mut t = editable("spring");
    t.send("!dragstart 0 files:v1-p1 index=2 seat=c:s");
    let over = "!dragover 0 files:v1-root drag=files:drag1 types=text/uri-list action=copy";
    let on_b = format!("{over} target=files:v1-p1-r1-n");
    t.send(&on_b);
    let out = t.send(&on_b);
    assert!(!out.contains("!navigate"), "not at once: {out}");
    std::thread::sleep(Duration::from_millis(950));
    let out = t.send(&on_b);
    assert!(
        out.contains("!navigate 0 app:f") && out.contains("/b"),
        "{out}"
    );
    // It goes back if nothing is dropped.
    let out = t.send("!dragleave 0 files:v1-root");
    assert!(out.contains("!navigate 1 app:f"), "{out}");
}

#[test]
fn renaming() {
    let mut t = editable("rename");
    let out = t.send("!keydown 0 files:v1-root key=F2 seat=c:s");
    assert!(out.contains("+text-field v1-p1-r2-e value=n2.txt"), "{out}");
    assert!(out.contains(".focus v1-p1-r2-e seat=c:s"), "{out}");
    assert_eq!(out.matches(".move v1-p1-r2-e").count(), 4, "{out}");
    t.send("!input 0 files:v1-p1-r2-e value=b");
    let out = t.send("!change 0 files:v1-p1-r2-e value=\"new name.txt\"");
    assert!(out.contains("-text-field v1-p1-r2-e"), "{out}");
    let out = t.wait_for("!select");
    assert!(out.contains("new name.txt"), "{out}");
    let path = t.folder.join("new name.txt");
    assert!(path.exists() && !t.folder.join("n2.txt").exists());

    // And back
    t.send("!keydown 1 files:v1-root key=z mod-ctrl");
    t.wait_for("!select");
    assert!(!path.exists() && t.folder.join("n2.txt").exists());
    // There is one of that name.
    t.send("!keydown 2 files:v1-root key=F2");
    t.send("!change 1 files:v1-p1-r2-e value=n10.txt");
    t.wait_for("!select");
    assert_eq!(std::fs::read(t.folder.join("n10.txt")).unwrap(), b"x");
    assert!(t.folder.join("n10 2.txt").exists());
    t.send("!keydown 3 files:v1-root key=F2");
    let out = t.send("!keydown 4 files:v1-root key=Escape");
    assert!(
        out.contains("-text-field") && !out.contains("status"),
        "{out}"
    );
}

#[test]
fn deleting() {
    let mut t = editable("delete");
    t.send("!keydown 0 files:v1-root key=Delete");
    t.wait_for("count=3");
    assert!(!t.folder.join("n2.txt").exists());
    t.send("!keydown 1 files:v1-root key=z mod-ctrl");
    t.wait_for("count=4");
    assert!(t.folder.join("n2.txt").exists());

    t.send("!select 1 files:v1-p1 selected=2");
    let out = t.send("!keydown 2 files:v1-root key=Delete mod-shift");
    assert!(out.contains("+alert v1-sure"), "{out}");
    let out = t.send("!press 0 files:v1-sure button=cancel");
    assert!(out.contains("-alert v1-sure"), "{out}");
    assert!(t.folder.join("n2.txt").exists());
    t.send("!keydown 3 files:v1-root key=Delete mod-shift");
    t.send("!press 1 files:v1-sure button=yes");
    t.wait_for("count=3");
    assert!(!t.folder.join("n2.txt").exists());
}

#[test]
fn copying() {
    let mut t = editable("copy");
    let out = t.send("!keydown 0 files:v1-root key=c mod-ctrl seat=c:s");
    let types = "text/uri-list,x-special/gnome-copied-files,text/plain";
    let copy = format!("types=\"{types}\" name=n2.txt seat=c:s");
    assert!(out.contains(&copy), "{out}");
    let id = out
        .split("+clipboard ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let out = t.send(&format!("?paste 0 {id} type=\"text/uri-list,*/*\""));
    let uri = format!("file://{}", t.path("n2.txt"));
    assert!(out.contains(&uri), "{out}");
    t.send("!keydown 1 files:v1-root key=v mod-ctrl seat=c:s");
    t.wait_for("n2 2.txt");

    // Someone else has cut a file.
    let out = t.send("+clipboard x:a seat=c:s types=text/uri-list");
    assert!(out.contains(&format!("-clipboard {id}")), "{out}");
    let out = t.send("!keydown 2 files:v1-root key=v mod-ctrl seat=c:s");
    assert!(out.contains("?paste 0 x:a"), "{out}");
    let from = t.path("b/in.txt");
    let list = format!("cut\\nfile://{from}");
    t.send(&format!(
        ".paste 0 type=\"x-special/gnome-copied-files\" text=\"{list}\""
    ));
    t.wait_for("in.txt");
    assert!(t.folder.join("in.txt").exists() && !t.folder.join("b/in.txt").exists());

    // Or a picture
    t.send("!keydown 3 files:v1-root key=v mod-ctrl seat=c:s");
    t.send(".paste 1 type=image/png data=\"aGk=\"");
    t.wait_for("Pasted.png");
    assert_eq!(std::fs::read(t.folder.join("Pasted.png")).unwrap(), b"hi");
}

#[test]
fn standard_edit_menu() {
    let mut t = editable("standard");
    let out = t.send("!focus 0 files:v1-p1 seat=c:s");
    let expected = "+app-actions v1-actions for=app:f names=\"cut copy delete\" \
        disabled=\"undo redo paste select-all\" seat=c:s";
    assert!(out.contains(expected), "{out}");
    let out = t.send("!activate-action 0 files:v1-actions name=copy seat=c:s");
    assert!(out.contains("+clipboard copy1 "), "{out}");
    assert!(out.contains("!ack activate-action 0 handled=true"), "{out}");
    assert!(out.contains("names=\"cut copy paste delete\""), "{out}");
    let out = t.send("!select 1 files:v1-p1 selected=\"\"");
    assert!(out.contains("names=paste"), "{out}");
    let out = t.send("!blur 0 files:v1-p1 seat=c:s");
    assert!(out.contains("-app-actions v1-actions"), "{out}");
}

#[test]
fn menus() {
    let mut t = editable("menu");
    t.send("+opener apps:opener +application apps:vi name=Vi icon=\"$img(3)\"");
    let press = "!pointerdown 0 files:v1-root button=2 client-x=5 client-y=6 seat=c:s";
    let out = t.send(&format!("{press} target=files:v1-p1-r2-n"));
    assert!(out.contains("+popup v1-menu x=5 y=6 seat=c:s"), "{out}");
    assert!(out.contains("+menu-item v1-do-rename"), "{out}");
    let delete = "+menu-item v1-do-delete label=\"Delete Immediately\"";
    assert!(out.contains(delete) && out.contains(" alternate"), "{out}");
    assert!(out.contains("?apps 0 apps:opener"), "{out}");
    let out = t.send(".apps 0 type=text/plain apps=\"apps:vi apps:gone\"");
    assert!(out.contains("+menu-item v1-do-app0 label=Vi"), "{out}");
    let out = t.send("!activate 0 files:v1-do-app0");
    let paths = format!("?launch 1 apps:vi paths=\"{}\"", t.path("n2.txt"));
    assert!(out.contains(&paths), "{out}");
    let out = t.send("!activate 5 files:v1-do-copy-path seat=c:s");
    assert!(
        out.contains("+clipboard copy1 types=text/plain seat=c:s"),
        "{out}"
    );
    let out = t.send("?paste 3 files:copy1 type=text/plain");
    assert!(
        out.contains(&format!("text=\"{}\"", t.path("n2.txt"))),
        "{out}"
    );
    let out = t.send("!close 0 files:v1-menu");
    assert!(out.contains("-popup v1-menu"), "{out}");
    // Next to the files
    let out = t.send(&format!("{press} target=files:v1-p1"));
    assert!(out.contains("+menu-item v1-do-folder"), "{out}");
    t.send("!activate 1 files:v1-do-folder seat=c:s");
    let out = t.wait_for("+text-field");
    assert!(out.contains("value=\"Untitled Folder\""), "{out}");
}

#[test]
fn dragging() {
    let mut t = editable("drag");
    let out = t.send("!dragstart 0 files:v1-p1 index=2 seat=c:s");
    assert!(out.contains("+drag drag1"), "{out}");
    let over = "files:v1-root drag=files:drag1 types=text/uri-list action=copy";
    // It is there already.
    let out = t.send(&format!("!dragover 0 {over} target=files:v1-p1"));
    assert!(out.contains("handled=false"), "{out}");
    let out = t.send(&format!("!dragover 1 {over} chosen target=files:v1-p1"));
    assert!(out.contains("handled=true action=copy"), "{out}");
    // Into the folder `b`
    let out = t.send(&format!("!dragover 2 {over} target=files:v1-p1-r1-n"));
    assert!(out.contains("handled=true action=move"), "{out}");
    assert!(out.contains("@list-item v1-p1-r1"), "{out}");
    let out = t.send("!drop 0 files:v1-root drag=files:drag1 action=move");
    assert!(
        out.contains("-view v1-over") && out.contains("-drag drag1"),
        "{out}"
    );
    t.wait_for("count=3");
    assert!(t.folder.join("b/n2.txt").exists());

    // From someone else
    let over = "files:v1-root drag=x:d types=\"text/uri-list\" action=move";
    let out = t.send(&format!("!dragover 3 {over} target=files:v1-p1"));
    assert!(out.contains("handled=true action=copy"), "{out}");
    let out = t.send("!drop 1 files:v1-root drag=x:d action=copy");
    assert!(out.contains("?paste 0 x:d"), "{out}");
    let list = format!("file://{}", t.path("b/in.txt"));
    let out = t.send(&format!(".paste 0 type=text/uri-list text=\"{list}\""));
    assert!(out.contains(".dropped x:d action=copy"), "{out}");
    t.wait_for("in.txt");
    assert!(t.folder.join("b/in.txt").exists());
}

#[test]
fn menus_of_the_app() {
    let mut t = editable("do");
    let out = t.send(".do app:f name=rename seat=c:s");
    assert!(out.contains("+text-field v1-p1-r2-e"), "{out}");
    t.send("!change 0 files:v1-p1-r2-e value=n2.txt");
    t.send(".do app:f name=trash");
    t.wait_for("!select");
    assert!(!t.folder.join("n2.txt").exists());
    assert_eq!(t.send(".do app:f name=nothing"), "");
}

/// The desktop, with its files. There is space for 5 by 4 of them.
fn desktop(name: &str, props: &str) -> (Test, String) {
    let mut t = Test::new(name);
    let path = t.folder.display();
    let props = format!(
        "?expand 0 app:f kind=file-view path=\"{path}\" multiple editable desktop view=grid {props}"
    );
    t.send(&props);
    t.send("!resize 0 files:v1-p1 width=600 height=480");
    let out = t.wait_for("content=a ");
    (t, out)
}

/// The object with something in it that was just drawn
fn tile_of(out: &str, content: &str) -> String {
    let end = out
        .rfind(content)
        .unwrap_or_else(|| panic!("no {content} in {out}"));
    let start = out[..end].rfind("+text ").expect("it is a text") + "+text ".len();
    let id = out[start..].split(' ').next().unwrap();
    id.strip_suffix("-n").unwrap().to_owned()
}

#[test]
fn what_the_app_has_in_the_menu() {
    let (mut t, _) = desktop("own", "menu=\"next=Next Picture\\nb d=No\"");
    let out = t.send(
        "!pointerdown 0 files:v1-root button=2 client-x=5 client-y=6 seat=c:s target=files:v1-p1",
    );
    assert!(
        out.contains("+menu-item v1-do-own-next label=\"Next Picture\""),
        "{out}"
    );
    assert!(!out.contains("label=No\n"), "{out}");
    let out = t.send("!activate 0 files:v1-do-own-next seat=c:s");
    assert!(out.contains("!do 0 app:f name=next seat=c:s"), "{out}");
}

#[test]
fn stacks_on_the_desktop() {
    let (mut t, out) = desktop("stacks", "stacks");
    // Two folders, and all texts in one
    assert!(
        out.contains("Documents (2)") && out.contains("skin-desktop-name"),
        "{out}"
    );
    assert!(!out.contains("content=n2.txt"), "{out}");
    let stack = tile_of(&out, "\"Documents (2)\"");
    let press = format!("files:{stack} button=0 client-x=5 client-y=5 seat=c:s");
    let out = t.send(&format!("!pointerdown 0 {press}"));
    assert!(out.contains("capture=true"), "{out}");
    assert!(
        out.contains("n2.txt") && out.contains("n10.txt"),
        "all in it: {out}"
    );
    t.send(&format!("!pointerup 0 {press}"));
    let out = t.send(&format!("!click 0 {press}"));
    // They come from where the stack is.
    let file = tile_of(&out, "content=n2.txt");
    assert!(out.contains("enter=\"translate-start-["), "{out}");
    assert!(out.contains("!select 1 app:f paths=\"\""), "{out}");
    // The second click of a double click means nothing.
    t.send(&format!("!pointerdown 1 {press}"));
    t.send(&format!("!pointerup 1 {press}"));
    let out = t.send(&format!("!click 1 {press}"));
    assert!(!out.contains("scale=0.6"), "{out}");

    std::thread::sleep(Duration::from_millis(320));
    t.send(&format!("!pointerdown 2 {press}"));
    t.send(&format!("!pointerup 2 {press}"));
    let out = t.send(&format!("!click 2 {press}"));
    // They go back, and are only removed once they are there.
    assert!(out.contains("scale=0.6"), "{out}");
    assert!(!out.contains(&format!("-view {file}")), "{out}");
    // It can be opened again meanwhile, with the same objects.
    std::thread::sleep(Duration::from_millis(320));
    t.send(&format!("!pointerdown 3 {press}"));
    t.send(&format!("!pointerup 3 {press}"));
    let out = t.send(&format!("!click 3 {press}"));
    assert!(out.contains(&format!("+view {file} ")), "{out}");
    assert!(!out.contains("enter=\"translate-start"), "{out}");
    std::thread::sleep(Duration::from_millis(320));
    t.send(&format!("!pointerdown 4 {press}"));
    t.send(&format!("!pointerup 4 {press}"));
    t.send(&format!("!click 4 {press}"));
    t.wait_for(&format!("-view {file}"));

    // Two fingers go through it, and then it is about the file that one sees.
    let out = t.send(&format!("!scroll 0 files:{stack} delta-x=0 delta-y=-40"));
    assert!(out.contains("content=n10.txt"), "{out}");
    let out = t.send(&format!("!pointerleave 0 files:{stack}"));
    assert!(out.contains("Documents (2)"), "{out}");
}

#[test]
fn ways_to_stack() {
    let (mut t, out) = desktop("groups", "");
    assert!(out.contains("content=n2.txt"), "{out}");
    let out = t.send("!pointerdown 0 files:v1-root button=2 target=files:v1-p1 seat=c:s");
    assert!(out.contains("+menu-item v1-do-stack-modified"), "{out}");
    assert!(out.contains("+menu-item v1-do-stack-added"), "{out}");
    // No file has any.
    assert!(!out.contains("v1-do-stack-tags"), "{out}");
    let out = t.send("!activate 0 files:v1-do-stack-modified seat=c:s");
    assert!(out.contains("Today (2)"), "{out}");
    assert!(out.contains("stacks=modified"), "{out}");
    // Files fly into it.
    assert!(out.contains("scale=0.6"), "{out}");
    let out = t.send("!activate 1 files:v1-do-stack-none seat=c:s");
    assert!(
        out.contains("content=n2.txt") && out.contains("stacks=none"),
        "{out}"
    );
    // In a window as well, also from the menu bar
    let mut t = editable("groups2");
    t.send("!keydown 0 files:v1-root key=1 mod-ctrl");
    let out = t.send(".do app:f name=stack-size");
    assert!(out.contains("Up to 1 KB (2)"), "{out}");
}

#[test]
fn stacks_in_a_window() {
    let mut t = editable("fly");
    t.send("!keydown 0 files:v1-root key=1 mod-ctrl");
    let pane = "files:v1-p2";
    let out = t.send(".do app:f name=stack-size");
    // The files keep their items, and fly into the stack in row 2.
    assert!(out.contains("Up to 1 KB (2)"), "{out}");
    let stack = tile_of(&out, "\"Up to 1 KB (2)\"");
    assert!(out.contains("index=2 class=\"flex-col items-center p-2 gap-1 scale-"));
    let out = t.wait_for("-list-item");
    assert!(!out.contains("moves="), "{out}");

    // One after the other, and out of it
    let out = t.send(&format!("!open 0 {pane} index=2"));
    let (first, second) = (
        tile_of(&out, "content=n2.txt"),
        tile_of(&out, "content=n10.txt"),
    );
    let item = |id: &str| {
        let start = out.rfind(&format!("+list-item {id} ")).unwrap();
        out[start..].split('{').next().unwrap().to_owned()
    };
    assert!(item(&first).contains("ease-out 0ms") && item(&first).contains("from=2"));
    assert!(item(&second).contains("ease-out 20ms") && item(&second).contains("index=4"));
    assert!(out.contains(&format!("-list-item {stack}")), "{out}");
    assert!(out.contains("sf:chevron.down"), "{out}");
    // The names of items aren't those of rows.
    let press = format!("target=files:{second} button=2 seat=c:s");
    t.send(&format!("!select 0 {pane} selected=4"));
    let out = t.send(&format!("!pointerdown 0 files:v1-root {press}"));
    assert!(out.contains("+menu-item v1-do-rename"), "{out}");
}

#[test]
fn stacks_in_lists() {
    let mut t = Test::new("rows");
    t.open("file-view", "view=list editable multiple");
    let out = t.send(".do app:f name=stack-size");
    assert!(
        out.contains("Up to 1 KB (2)") && out.contains("count=3"),
        "{out}"
    );
    assert!(
        out.contains("skin-row-sign") && out.contains("4 bytes"),
        "{out}"
    );
    let key = |t: &mut Test, key: &str| t.send(&format!("!keydown 0 files:v1-root key={key}"));

    // It stands for its files, not for a path of its own.
    let out = t.send("!select 0 files:v1-p1 selected=2");
    let both = format!("paths=\"{}\\n{}\"", t.path("n2.txt"), t.path("n10.txt"));
    assert!(out.contains(&both), "{both} in {out}");
    let out = key(&mut t, "ArrowRight");
    assert!(
        out.contains("count=5") && out.contains("skin-row-sign-open"),
        "{out}"
    );
    assert!(out.contains("+view v1-p1-r3-d width=16"), "{out}");
    let out = key(&mut t, "ArrowRight");
    assert!(out.contains(".select v1-p1 selected=3"), "{out}");
    let one = t.path("n2.txt");
    assert!(out.contains(&one) && !out.contains("n10.txt"), "{out}");

    // A file in it is the real one.
    let out = t.send(".do app:f name=rename");
    assert!(out.contains("+text-field v1-p1-r3-e value=n2.txt"), "{out}");
    t.send("!change 0 files:v1-p1-r3-e value=new.txt");
    t.wait_for("content=new.txt");
    assert!(t.folder.join("new.txt").exists() && !t.folder.join("n2.txt").exists());

    // First to the stack, and then that closes.
    t.send("!select 1 files:v1-p1 selected=4");
    let out = key(&mut t, "ArrowLeft");
    assert!(out.contains(".select v1-p1 selected=2"), "{out}");
    let out = key(&mut t, "ArrowLeft");
    assert!(out.contains("count=3"), "{out}");

    // What was selected in one that closes can still be seen.
    let sign = "!pointerdown 0 files:v1-p1-r2-t button=0";
    assert!(t.send(sign).contains("count=5"));
    t.send("!select 2 files:v1-p1 selected=3");
    let out = t.send(sign);
    assert!(
        out.contains("count=3") && out.contains(".select v1-p1 selected=2"),
        "{out}"
    );
    assert!(!t.log.borrow().contains('\0'));
}

#[test]
fn stacks_in_trees() {
    let mut t = Test::new("branches");
    for name in ["b/x1.txt", "b/x2.txt"] {
        std::fs::write(t.folder.join(name), "").unwrap();
    }
    let out = t.open("file-view", "view=tree stacks=size");
    assert!(
        out.contains("Up to 1 KB (2)") && out.contains("count=3"),
        "{out}"
    );
    t.send("!pointerdown 0 files:v1-p1-r1-t button=0");
    let out = t.wait_for("Up to 1 KB (3)");
    assert!(out.contains("count=5"), "{out}");
    // Only that in the folder opens, although both have the same name.
    let out = t.send("!pointerdown 1 files:v1-p1-r3-t button=0");
    assert!(
        out.contains("count=8") && out.contains("+view v1-p1-r4-d width=32"),
        "{out}"
    );
    assert!(out.contains("Up to 1 KB (2)"), "{out}");
}

#[test]
fn stacks_in_columns() {
    let mut t = Test::new("beside");
    t.open("file-view", "view=columns stacks=size multiple");
    let out = t.send("!select 0 files:v1-p1 selected=2");
    assert!(out.contains("+list-view v1-p2 count=2"), "{out}");
    assert!(
        out.contains("content=n2.txt") && !out.contains("!navigate"),
        "{out}"
    );
    let key = |t: &mut Test, key: &str| t.send(&format!("!keydown 0 files:v1-root key={key}"));
    let out = key(&mut t, "ArrowRight");
    assert!(out.contains(".select v1-p2 selected=0"), "{out}");
    assert!(out.contains("+file-preview"), "{out}");
    let out = key(&mut t, "ArrowLeft");
    assert!(out.contains(".select v1-p1 selected=2"), "{out}");
    assert!(
        out.contains("-view v1-p2-pane") && out.contains("+list-view v1-p3"),
        "{out}"
    );
    // Without stacks, there is no such column.
    let out = t.send(".do app:f name=stack-none");
    assert!(
        out.contains("-view v1-p3-pane") && out.contains("count=4"),
        "{out}"
    );
    assert!(!t.log.borrow().contains('\0'));
}

#[test]
fn putting_files_somewhere() {
    let (mut t, out) = desktop("spots", "");
    let file = tile_of(&out, "content=n2.txt");
    let place = |out: &str, id: &str| {
        let start = out
            .rfind(&format!("view {id} "))
            .unwrap_or_else(|| panic!("no {id}: {out}"));
        let value = |name: &str| {
            let rest = out[start..].split(&format!("{name}=")).nth(1).unwrap();
            let end = rest.find([' ', '\n']).unwrap();
            rest[..end].parse::<f64>().unwrap()
        };
        (value("translate-start"), value("translate-y"))
    };
    let before = place(&out, &file);
    let press = format!("files:{file} button=0 client-x=300 client-y=50 seat=c:s");
    t.send(&format!("!pointerdown 0 {press}"));
    let out = t.send(&format!(
        "!pointermove 0 files:{file} client-x=320 client-y=60 seat=c:s"
    ));
    assert!(out.contains("+drag drag1"), "{out}");
    let over = "files:v1-root drag=files:drag1 types=text/uri-list x=590 y=470";
    let out = t.send(&format!("!dragover 0 {over} target=files:v1-p1"));
    assert!(out.contains("handled=true action=move"), "{out}");
    assert!(!out.contains("v1-over"), "{out}");
    let out = t.send(&format!("!drop 0 {over} action=move"));
    assert!(out.contains("-drag drag1"), "{out}");
    let after = place(&out, &file);
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "{before:?} {after:?}"
    );
    assert!(t.folder.join("n2.txt").exists());

    // On a smaller screen it is at another place, and then back at its own.
    let out = t.send("!resize 1 files:v1-p1 width=300 height=250");
    let small = place(&out, &file);
    assert!(small.0 < 300.0 && small.1 < 250.0);
    let out = t.send("!resize 2 files:v1-p1 width=600 height=480");
    assert_eq!(place(&out, &file), after);

    // Sorting puts them in order, and they can go back.
    let out = t.send("!activate 0 files:v1-do-by-name");
    assert_eq!(place(&out, &file), before);
    let out = t.send("!pointerdown 1 files:v1-root button=2 target=files:v1-p1");
    assert!(out.contains("+menu-item v1-do-by-hand"), "{out}");
    let out = t.send("!activate 1 files:v1-do-by-hand");
    assert_eq!(place(&out, &file), after);

    // Another view of the folder knows it, too.
    let path = t.folder.display().to_string();
    t.send(&format!(
        "?expand 1 app:g kind=file-view path=\"{path}\" desktop view=grid"
    ));
    let out = t.send("!resize 3 files:v2-p1 width=600 height=480");
    let other = tile_of(&out, "content=n2.txt");
    assert_eq!(place(&out, &other), after);
}

#[test]
fn no_scrolling_on_the_desktop() {
    let (mut t, _) = desktop("full", "");
    for i in 0..60 {
        std::fs::write(t.folder.join(format!("file {i}.bin")), "").unwrap();
    }
    let out = t.wait_for("23 more\"");
    // 7 by 6 at the smallest, of which one is for the rest: 2 folders, 62 files
    assert!(out.contains("content=\"23 more\""), "{out}");
    let more = tile_of(&out, "\"23 more\"");
    let press = format!("files:{more} button=0 client-x=5 client-y=5 seat=c:s");
    t.send(&format!("!pointerdown 0 {press}"));
    t.send(&format!("!pointerup 0 {press}"));
    let out = t.send(&format!("!click 0 {press}"));
    // All of them are in a window.
    let folder = t.folder.display().to_string();
    assert!(
        out.contains("!open 0 app:f path=") && out.contains(&folder),
        "{out}"
    );
    let out = t.send("!keydown 0 files:v1-p1 key=a mod-ctrl");
    assert!(
        out.contains("file 59.bin"),
        "also those in the stack: {out}"
    );
}

#[test]
fn a_controller_gets_away_from_the_desktop() {
    let (mut t, _) = desktop("deskpad", "");
    // One sees where one is as soon as it has the focus.
    let out = t.send("!focus 0 files:v1-p1 directional seat=c:s");
    assert!(out.contains("!select 0 app:f"), "{out}");
    assert!(out.contains("focus-mark"), "{out}");
    let mut press = |seq, key| {
        let out = t.send(&format!(
            "!keydown {seq} files:v1-p1 key={key} directional seat=c:s"
        ));
        out.contains("handled=true")
    };
    assert!(press(0, "ArrowDown") || press(1, "ArrowRight"));
    let rights = (2..40).take_while(|n| press(*n, "ArrowRight")).count();
    assert!(rights < 38);
}

#[test]
fn keys_on_the_desktop() {
    let (mut t, _) = desktop("deskkeys", "");
    let out = t.send("!keydown 0 files:v1-p1 key=ArrowRight seat=c:s");
    assert!(
        out.contains("!select 0 app:f") && out.contains("/a"),
        "{out}"
    );
    let out = t.send("!keydown 1 files:v1-p1 key=End mod-shift seat=c:s");
    assert!(out.contains("/a\\n") && out.contains("n10.txt"), "{out}");
    let out = t.send("!keydown 2 files:v1-p1 key=End seat=c:s");
    assert!(!out.contains("/a\\n") && out.contains("n10.txt"), "{out}");
    let out = t.send("!keydown 3 files:v1-p1 key=Enter seat=c:s");
    assert!(
        out.contains("!open 0 app:f") && out.contains("n10.txt"),
        "{out}"
    );
    // Letters are for the view.
    assert!(
        t.send("!keydown 4 files:v1-p1 key=n text=n")
            .contains("handled=false")
    );
    t.send("!keydown 5 files:v1-root key=n text=n");
    let out = t.send("!keydown 6 files:v1-root key=F2 seat=c:s");
    assert!(
        out.contains("+text-field") && out.contains("value=n2.txt"),
        "{out}"
    );
    let field = out.split("+text-field ").nth(1).unwrap();
    let field = field.split(' ').next().unwrap().to_owned();
    let out = t.send(&format!(
        "!change 0 files:{field} value=other.txt entered seat=c:s"
    ));
    assert!(out.contains(&format!("-text-field {field}")), "{out}");
    let out = t.wait_for("!select");
    assert!(out.contains("other.txt"), "{out}");
}

#[test]
fn searching() {
    let mut t = Test::new("search");
    let path = t.path("");
    let path = path.trim_end_matches('/').to_owned();
    t.send(&format!(
        "+search search:files ?expand 0 a:f kind=file-browser editable path=\"{path}\""
    ));
    t.wait_for("n2.txt");
    let out = t.send("!keydown 0 files:v1-root key=f mod-ctrl seat=c:s");
    assert!(out.contains("+text-field v1-query"), "{out}");
    assert!(out.contains(".focus v1-query"), "{out}");
    // Nothing was typed yet.
    let out = t.wait_for("Type to search");
    assert!(!out.contains("?search"), "{out}");
    let out = t.send("!input 0 files:v1-query value=\"in/x\" seat=c:s");
    // The field stays, as someone is typing in it.
    assert!(!out.contains("v1-query"), "{out}");
    let out = t.wait_for("?search 0 search:files");
    assert!(
        out.contains("text=\"in/x\"") || out.contains("text=in/x"),
        "{out}"
    );
    let found = [t.path("b/in.txt"), t.path("gone"), t.path("a")].join("\\n");
    t.send(&format!(".search 0 paths=\"{found}\""));
    let out = t.wait_for("content=in.txt");
    // The best is first, although the other one is a folder.
    assert!(out.find("in.txt") < out.find("content=a "), "{out}");
    assert!(!out.contains("gone"), "{out}");
    assert!(out.contains("::place"), "{out}");
    // Letters in the field aren't for the files.
    for part in ["find", "root"] {
        let out = t.send(&format!("!keydown 1 files:v1-{part} key=b seat=c:s"));
        assert!(out.contains("handled=false"), "{out}");
    }
    let out = t.send("!change 0 files:v1-query value=\"in/x\" entered seat=c:s");
    assert!(out.contains("b/in.txt"), "{out}");
    // New folders go where it was searched.
    t.send("!keydown 2 files:v1-root key=n mod-ctrl mod-shift seat=c:s");
    assert!(t.folder.join("Untitled Folder").is_dir());
    let out = t.send("!keydown 3 files:v1-root key=Escape seat=c:s");
    assert!(out.contains("-view v1-find"), "{out}");
    t.wait_for("n2.txt");
}

#[test]
fn folders_for_other_tabs() {
    let mut t = Test::new("tabs");
    t.open("file-browser", "multiple editable tabs");
    // The middle button, on a folder and on a file
    let press = "!pointerdown 0 files:v1-root button=1 seat=c:s target=files:v1-p1";
    let out = t.send(&format!("{press}-r1"));
    let wanted = format!("{} name=b", t.path("b"));
    assert!(
        out.contains("!new-tab 0 app:f path=") && out.contains(&wanted.replace(" name", "\" name")),
        "{out}"
    );
    let out = t.send(&format!("{press}-r2"));
    assert!(!out.contains("!new-tab"), "{out}");
    // A place at the side, with a key held
    let out = t.send("!pointerdown 1 files:v1-place0 button=0 mod-ctrl seat=c:s");
    assert!(out.contains("!new-tab 1 app:f"), "{out}");
    assert!(!out.contains("!navigate"), "{out}");
    // Without it, it is up to the list, which says so then.
    let out = t.send("!pointerdown 2 files:v1-place0-in button=0 seat=c:s");
    assert!(out.contains("!ack pointerdown 2 handled=false"), "{out}");
    let out = t.send("!pointerdown 3 files:v1-place0-in button=2 seat=c:s");
    assert!(out.contains("Remove from Sidebar"), "{out}");
    let out = t.send("!pointerdown 4 files:v1-places button=2 seat=c:s");
    assert!(
        out.contains("Restore Default Folders") && !out.contains("Remove from Sidebar"),
        "{out}"
    );
    // What is selected
    t.send("!select 0 files:v1-p1 selected=0-2");
    let out = t.send(".do app:f name=tab");
    assert_eq!(out.matches("!new-tab").count(), 2, "{out}");
    let out = t.send("!pointerdown 2 files:v1-root button=2 target=files:v1-p1-r0");
    assert!(out.contains("+menu-item v1-do-tab"), "{out}");

    // Without tabs, there is nothing like that.
    let mut t = editable("no-tabs");
    let out = t.send("!pointerdown 0 files:v1-root button=1 target=files:v1-p1-r1");
    assert!(!out.contains("!new-tab"), "{out}");
    t.send("!select 0 files:v1-p1 selected=0");
    let out = t.send("!pointerdown 1 files:v1-root button=2 target=files:v1-p1-r0");
    assert!(!out.contains("do-tab"), "{out}");
}

#[test]
fn dropping_on_a_tab() {
    let mut t = editable("drop-tab");
    let path = t.path("b");
    t.send(&format!(
        "?expand 1 app:g kind=file-view path=\"{path}\" editable"
    ));
    t.send("!select 0 files:v1-p1 selected=2");
    t.send("!dragstart 0 files:v1-p1 index=2 seat=c:s");
    let out = t.send(".drop app:g drag=files:drag1 action=move");
    assert!(out.contains("-drag drag1"), "{out}");
    let end = Instant::now() + Duration::from_secs(10);
    while !t.folder.join("b/n2.txt").exists() {
        let left = end.saturating_duration_since(Instant::now());
        let input = t.inputs.recv_timeout(left).expect("it is moved");
        t.files.update(input);
    }
    assert!(!t.folder.join("n2.txt").exists());
    // Files of others are asked for.
    let out = t.send(".drop app:g drag=photos:d1 action=copy");
    assert!(out.contains("?paste") && out.contains("photos:d1"), "{out}");
}

#[test]
fn sending_to_a_device() {
    let mut t = Test::new("sending");
    t.open("file-view", "editable multiple");
    t.send("!select 0 files:v1-p1 selected=2");
    let menu = "!pointerdown 0 files:v1-root button=2 client-x=5 client-y=6 target=files:v1-p1-r2";
    let out = t.send(menu);
    assert!(
        out.contains("v1-do-share") && !out.contains("Send To"),
        "{out}"
    );
    t.send(
        "+linked-device devices:me name=Laptop own this state=online services=send
         +linked-device devices:tab name=Tablet own state=online services=send
         +linked-device devices:off name=Attic own state=offline services=send
         +linked-device devices:tv name=Beamer own state=online services=screen
         +linked-device devices:anas name=Phone person=ana state=online services=send may=send
         +linked-device evil:x name=Evil own state=online services=send",
    );
    let out = t.send(menu);
    assert!(
        out.contains("+menu-item v1-do-send-tab label=Tablet"),
        "{out}"
    );
    for other in ["Phone", "Laptop", "Evil", "Attic", "Beamer"] {
        assert!(!out.contains(other), "{other}: {out}");
    }
    let out = t.send("!activate 0 files:v1-do-send-tab seat=c:s");
    assert!(
        out.contains(" transfer:files to=device:tab paths="),
        "{out}"
    );
    let seq = out
        .split("?send ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_owned();
    for wrong in ["anas", "me", "x"] {
        let out = t.send(&format!("!activate 0 files:v1-do-send-{wrong}"));
        assert!(!out.contains("?send "), "{wrong}: {out}");
    }
    assert!(
        !t.send(&format!(".send {seq} transfer=transfer:out-1"))
            .contains("+alert")
    );
    let out = t.send(&format!(
        ".send {seq} error=files text=\"There are too many files.\""
    ));
    assert!(
        out.contains("+alert unsent1") && out.contains("too many"),
        "{out}"
    );
    assert!(
        t.send("!press 0 files:unsent1 button=ok")
            .contains("-alert unsent1")
    );
}

#[test]
fn sharing() {
    let mut t = Test::new("sharing");
    t.open("file-view", "editable multiple window=w");
    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send("!activate 0 files:v1-do-share seat=c:s");
    assert!(out.contains("+share share"), "{out}");
    assert!(
        out.contains("paths=") && out.contains(":w seat=c:s"),
        "{out}"
    );
    let id = out.split("+share ").nth(1).unwrap();
    let id = id.split(' ').next().unwrap().to_owned();
    let out = t.send(&format!("!done 0 files:{id}"));
    assert!(out.contains(&format!("-share {id}")), "{out}");
    // For the menu of an app
    let out = t.send(".do app:f name=share seat=c:s");
    assert!(out.contains("+share share"), "{out}");
}

#[test]
fn the_button_to_share() {
    let mut t = Test::new("sharing-button");
    let out = t.open(
        "file-browser",
        "toolbar=org.a.B multiple view=list window=w",
    );
    let button = out.split("+button v1-act-share").nth(1).expect(&out);
    assert!(
        button.lines().next().unwrap().contains("disabled"),
        "{button}"
    );
    assert!(!t.send("!press 0 files:v1-act-share").contains("+share"));
    let out = t.send("!select 0 files:v1-p1 selected=2");
    assert!(out.contains("@button v1-act-share ~disabled"), "{out}");
    let out = t.send("!press 1 files:v1-act-share seat=c:s");
    assert!(
        out.contains("+share share") && out.contains("paths="),
        "{out}"
    );
}

#[test]
fn views_that_nobody_gets_out_of() {
    let of = |text: &str| {
        let commands = parse(&format!("+file-view f {text}")).unwrap();
        let byo::Command::Upsert { props, .. } = &commands[0] else {
            panic!("{commands:?}");
        };
        Settings::parse(props, true)
    };
    let office = "within=\"remote://office\"";
    let settings = of(&format!("{office} path=\"remote://office/home\""));
    let mut view = View::new("v1".into(), settings);
    assert_eq!(view.here(), Path::new("remote://office/home"));
    view.navigate("/etc".into());
    view.navigate("remote://nas/home".into());
    view.navigate("remote://office2".into());
    assert_eq!(view.here(), Path::new("remote://office/home"));
    view.navigate("remote://office/home/ana".into());
    assert_eq!(view.here(), Path::new("remote://office/home/ana"));
    // It can't begin elsewhere either.
    for path in ["", "path=\"/etc\"", "path=\"~\""] {
        let view = View::new("v1".into(), of(&format!("{office} {path}")));
        assert_eq!(view.here(), Path::new("remote://office"), "{path}");
    }
    assert!(of(office).own_places().is_empty());
}

#[test]
fn dialogs_about_other_computers() {
    let of = |folder: &str| {
        let props = [
            val("mode", "save"),
            val("folder", folder),
            val("within", "remote://office"),
        ];
        Dialog::new("v1".into(), "app", &props)
    };
    assert_eq!(
        of("remote://office/home").view.here(),
        Path::new("remote://office/home")
    );
    assert_eq!(of("/").view.here(), Path::new("remote://office"));
}

#[test]
fn badges_of_version_control() {
    let mut t = Test::new("versions");
    let out = t.open("file-browser", "editable");
    assert!(!out.contains("version-viewer"), "{out}");
    let out = t.send("+versions versions:all");
    assert!(out.contains("+version-viewer versions1 path="), "{out}");
    assert!(out.contains("?file-states 2 versions:all path="), "{out}");

    // The answer comes after that, so there is nothing to ask again.
    let out = t.send("+repository versions:r1 path=\"/x\" version=1 branch=main ahead=2 behind=0");
    assert!(!out.contains("?file-states"), "{out}");
    let out =
        t.send(r#".file-states 2 repository=r1 names="n2.txt\nb" states="modified\nchanged""#);
    assert!(out.contains("content=M"), "{out}");
    assert!(out.contains("•") && !out.contains("n10.txt"), "{out}");
    assert!(
        out.contains("+view v1-branch") && out.contains("main ↑2"),
        "{out}"
    );

    let out = t.send("!pointerdown 0 files:v1-branch button=0");
    assert!(out.contains(".show versions:all path="), "{out}");
    t.send("!select 0 files:v1-p1 selected=2");
    let out = t.send(".do app:f name=versions");
    assert!(out.contains("n2.txt"), "{out}");
    assert!(out.contains(".show versions:all path="), "{out}");

    let out = t.send("@repository versions:r1 version=2");
    assert!(out.contains("?file-states 3 versions:all"), "{out}");
    let out = t.send(r#".file-states 3 repository=r1 names="n2.txt" states=modified"#);
    assert!(out.contains("hidden") && !out.contains("n2.txt"), "{out}");

    let out = t.send("-repository versions:r1");
    assert!(out.contains("-view v1-branch"), "{out}");
    assert!(!out.contains("content=M"), "{out}");
}

#[test]
fn with_little_space() {
    let mut t = Test::new("narrow");
    let out = t.open("file-browser", "");
    assert!(
        out.contains("panes=both") && out.contains("toggles=v1-nav"),
        "{out}"
    );
    let out = t.send("!resize 0 files:v1-root width=390 height=700");
    assert!(
        out.contains("@navigation-view v1-nav panes=content"),
        "{out}"
    );
    assert!(!out.contains("toggles="), "{out}");
    // The places are a page of their own, until one of them is chosen.
    let out = t.send("!press 0 files:v1-side");
    assert!(out.contains("panes=sidebar"), "{out}");
    let out = t.send("!select 0 files:v1-list selected=0 current=0 seat=c:s");
    assert!(out.contains("panes=content"), "{out}");
    let out = t.send("!back 0 files:v1-nav");
    assert!(out.contains("panes=sidebar"), "{out}");
    let out = t.send("!resize 1 files:v1-root width=900 height=700");
    assert!(
        out.contains("panes=both") && out.contains("toggles=v1-nav"),
        "{out}"
    );
}

#[test]
fn with_a_finger() {
    let mut t = Test::new("finger");
    let out = t.open("file-browser", "device=phone");
    assert!(out.contains("panes=content"), "{out}");
    t.send("!open 0 files:v1-p1 index=0 seat=c:s");
    let at = |kind: &str, x: u32| {
        format!("!{kind} 0 files:v1-main pointer-id=1 button=0 client-x={x} client-y=300 seat=c:s")
    };
    t.send(&at("pointerdown", 5));
    let out = t.send(&at("pointermove", 100));
    assert!(out.contains(".capture v1-main pointer-id=1"), "{out}");
    let out = t.send(&at("pointerup", 100));
    // That was the only folder before.
    assert!(out.contains("can-go-back=true"), "{out}");
    assert!(out.contains("+list-view v1-p3"), "{out}");
}

#[test]
fn a_dialog_is_where_its_window_is() {
    let mut t = Test::new("dialog-device");
    dialog(&mut t, "mode=open multiple");
    let size = "width=390 height=700";
    let out = t.send(&format!("!configure 0 files:v1-window {size} device=phone"));
    assert!(out.contains("panes=content"), "{out}");
    // Each of them takes one more there.
    let out = t.send("!select 0 files:v1-p1 selected=2 current=2 !open 0 files:v1-p1 index=2");
    assert!(!out.contains("!select 0 app:d"), "{out}");
    // On a monitor, that is all.
    t.send("!resize 0 files:v1-root width=390 height=700");
    t.send("!configure 1 files:v1-window width=820 height=520");
    let out = t.send("!resize 1 files:v1-root width=820 height=520");
    assert!(out.contains("panes=both"), "{out}");
    let out = t.send("!select 1 files:v1-p1 selected=2 current=2 !open 1 files:v1-p1 index=2");
    assert!(out.contains("!select 0 app:d"), "{out}");
}

#[test]
fn two_views_on_two_devices() {
    let mut t = Test::new("two-devices");
    let out = t.open("file-browser", "device=phone");
    assert!(out.contains("panes=content"), "{out}");
    let path = t.folder.display().to_string();
    let out = t.send(&format!(
        "?expand 1 app:g kind=file-browser path=\"{path}\""
    ));
    assert!(out.contains("panes=both"), "{out}");
    // Handed over
    let out = t.send(&format!(
        "?expand 2 app:g kind=file-browser path=\"{path}\" device=phone"
    ));
    assert!(out.contains("panes=content"), "{out}");
}

#[test]
fn choosing_several_with_a_finger() {
    let mut t = Test::new("several");
    dialog(&mut t, "mode=open multiple device=phone");
    let out = t.send("!select 0 files:v1-p1 selected=2 current=2 !open 0 files:v1-p1 index=2");
    assert!(!out.contains("!select 0 app:d"), "{out}");
    let out = t.send("!select 1 files:v1-p1 selected=3 current=3");
    assert!(out.contains(".select v1-p1 selected=2-3"), "{out}");
    let out = t.send("!press 1 files:v1-foot-accept");
    assert!(out.contains("n2.txt") && out.contains("n10.txt"), "{out}");
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn drags_of_others_are_not_ours() {
    let mut t = editable("own-drags");
    let path = PathBuf::from(t.path("n2.txt"));
    t.files
        .work
        .drags
        .insert("drag1".into(), vec![path.clone()]);
    let over = "files:v1-root drag=photos:drag1 types=\"image/png\" action=copy";
    t.send(&format!("!dragover 0 {over} target=files:v1-p1"));
    let out = t.send("!drop 0 files:v1-root drag=photos:drag1 action=copy");
    has(&out, "?paste ");
    assert!(path.exists() && t.files.work.drags.contains_key("drag1"));
}

#[test]
fn what_is_hidden_is_not_selected() {
    let mut t = Test::new("unseen");
    std::fs::write(t.folder.join(".a"), "").unwrap();
    t.open("file-view", "editable show-hidden");
    let Some(Object::View(view)) = t.files.objects.get_mut("app:f") else {
        panic!("no view");
    };
    let hidden = t.folder.join(".a");
    assert!(view.panes[0].rows.iter().any(|r| r.entry.path == hidden));
    view.selected = vec![hidden];
    t.send("!keydown 0 files:v1-root key=h mod-ctrl seat=c:s");
    let Some(Object::View(view)) = t.files.objects.get("app:f") else {
        panic!("no view");
    };
    assert!(view.selected().is_empty());
}

#[test]
fn undoing_twice_at_once() {
    let mut t = editable("undo-twice");
    let (a, b, c) = (
        t.folder.join("u1"),
        t.folder.join("u2"),
        t.folder.join("u3"),
    );
    std::fs::write(&c, "x").unwrap();
    t.files.work.undo = vec![
        Job::Rename(vec![(b.clone(), a.clone())]),
        Job::Rename(vec![(c, b)]),
    ];
    t.files.act("app:f", crate::view::Act::Undo, "c:s");
    t.files.act("app:f", crate::view::Act::Undo, "c:s");
    let start = std::time::Instant::now();
    while t.files.work.redo.len() < 2 && start.elapsed().as_secs() < 5 {
        let input = t.inputs.recv_timeout(std::time::Duration::from_secs(5));
        t.files.update(input.unwrap());
    }
    assert!(a.exists());
    // One that fails can be done later.
    t.files.work.undo = vec![Job::Rename(vec![(t.folder.join("no"), a)])];
    t.files.act("app:f", crate::view::Act::Undo, "c:s");
    while !t.files.work.running.is_empty() {
        t.files.update(t.inputs.recv().unwrap());
    }
    assert_eq!(t.files.work.undo.len(), 1);
}

#[test]
fn a_folder_that_is_made_again() {
    let mut t = Test::new("again");
    let folder = t.folder.join("a");
    t.send(&format!(
        "?expand 0 app:f kind=file-view path=\"{}\"",
        folder.display()
    ));
    t.wait_for("This folder is empty");
    std::fs::remove_dir(&folder).unwrap();
    t.wait_for("doesn’t exist");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("new.txt"), "").unwrap();
    t.wait_for("new.txt");
    // It is watched again, too.
    std::fs::write(folder.join("newer.txt"), "").unwrap();
    t.wait_for("newer.txt");
}
