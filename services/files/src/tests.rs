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
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Test {
    pub(super) fn new(name: &str) -> Self {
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
        }
    }

    pub(super) fn path(&self, name: &str) -> String {
        self.folder.join(name).display().to_string()
    }

    pub(super) fn send(&mut self, commands: &str) -> String {
        self.files.update(Input::Commands(parse(commands).unwrap()));
        (self.take)()
    }

    /// Until something with that in it was written, as folders are read in the background.
    #[track_caller]
    pub(super) fn wait_for(&mut self, part: &str) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        let mut all = (self.take)();
        while !all.contains(part) {
            let left = end.saturating_duration_since(Instant::now());
            let input = self.inputs.recv_timeout(left);
            self.files
                .update(input.unwrap_or_else(|_| panic!("no {part:?} in {all}")));
            all += &(self.take)();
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
    t.wait_for("This folder doesn't exist");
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
        "mode=open parent=main filters=\"Pictures:*.png;Text:*.txt\"",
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
    // Nothing should get into the real one.
    let trash = std::env::temp_dir().join(format!("byo-files-data-{}", std::process::id()));
    // SAFETY: all tests set it to the same.
    unsafe { std::env::set_var("XDG_DATA_HOME", trash) };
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
    assert!(out.contains("+button v1-say-yes"), "{out}");
    let out = t.send("!press 0 files:v1-say-no");
    assert!(out.contains("-view v1-status"), "{out}");
    assert!(t.folder.join("n2.txt").exists());
    t.send("!keydown 3 files:v1-root key=Delete mod-shift");
    t.send("!press 1 files:v1-say-yes");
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
fn menus() {
    let mut t = editable("menu");
    t.send("+opener apps:opener +application apps:vi name=Vi icon=\"$img(3)\"");
    let press = "!pointerdown 0 files:v1-root button=2 client-x=5 client-y=6 seat=c:s";
    let out = t.send(&format!("{press} target=files:v1-p1-r2-n"));
    assert!(out.contains("+popup v1-menu x=5 y=6 seat=c:s"), "{out}");
    assert!(out.contains("+menu-item v1-do-rename"), "{out}");
    let delete = "+menu-item v1-do-delete label=\"Delete for good…\"";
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
    assert!(out.contains("value=\"New folder\""), "{out}");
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

#[test]
fn stacks_on_the_desktop() {
    let mut t = Test::new("stacks");
    let out = t.open("file-view", "multiple editable desktop stacks view=grid");
    // Two folders, and all texts in one
    assert!(out.contains("count=3"), "{out}");
    assert!(
        out.contains("Documents (2)") && out.contains("text-shadow"),
        "{out}"
    );
    let out = t.send("!select 0 files:v1-p1 selected=2-2 current=2 seat=c:s");
    assert!(
        out.contains("n2.txt") && out.contains("n10.txt"),
        "all in it: {out}"
    );
    let out = t.send("!open 0 files:v1-p1 index=2 seat=c:s");
    assert!(
        out.contains("count=5") && out.contains("content=n2.txt"),
        "{out}"
    );
    let out = t.send("!select 1 files:v1-p1 selected=2-2 current=2 seat=c:s");
    assert!(!out.contains("n2.txt"), "only what is below it: {out}");
    let out = t.send("!open 1 files:v1-p1 index=2 seat=c:s");
    assert!(
        out.contains("count=3") && out.contains("Documents (2)"),
        "{out}"
    );
    // Folders open elsewhere.
    let out = t.send("!open 2 files:v1-p1 index=0 seat=c:s");
    assert!(out.contains("!open 0 app:f path="), "{out}");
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
    let out = t.wait_for("Type what");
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
    assert!(t.folder.join("New folder").is_dir());
    let out = t.send("!keydown 3 files:v1-root key=Escape seat=c:s");
    assert!(out.contains("-view v1-find"), "{out}");
    t.wait_for("n2.txt");
}
