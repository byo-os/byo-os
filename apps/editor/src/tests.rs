use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    editor: Editor,
    inputs: Receiver<Input>,
    out: Box<dyn Fn() -> String>,
    folder: PathBuf,
    goes_on: bool,
}

impl Test {
    fn new(name: &str) -> Self {
        let name = format!("byo-editor-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        drop(std::fs::remove_dir_all(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        // What a path is called can be different from where it is.
        let folder = folder.canonicalize().unwrap();
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        Self {
            editor: Editor::new(out, sender, folder.join("drafts")),
            inputs,
            out: Box::new(take),
            folder,
            goes_on: true,
        }
    }

    /// Returns what it says, once everything is done.
    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.goes_on = self.editor.take(Input::Commands(commands));
        self.wait()
    }

    fn wait(&mut self) -> String {
        while !self.editor.works.is_empty() {
            let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
            self.goes_on = self.editor.take(input);
        }
        (self.out)()
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.folder.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn open(&mut self, path: &Path) -> String {
        self.editor.open(vec![path.to_owned()]);
        self.wait()
    }

    fn read(&self, name: &str) -> String {
        String::from_utf8(std::fs::read(self.folder.join(name)).unwrap()).unwrap()
    }

    fn drafts(&self) -> usize {
        doc::read_drafts(&self.editor.drafts).len()
    }

    fn only(&self) -> u64 {
        assert_eq!(self.editor.tabs.len(), 1);
        *self.editor.tabs.keys().next().unwrap()
    }

    /// The window of a tab
    fn window(&self, n: u64) -> u64 {
        self.editor.tabs[&n].window
    }

    /// A window with that many tabs, and nothing in them
    fn window_of(&mut self, count: usize) -> (u64, Vec<u64>) {
        let n = self.editor.create(false);
        let w = self.window(n);
        for _ in 1..count {
            self.send(&format!("!new 0 tabs{w} seat=c:s"));
        }
        (w, self.editor.windows[&w].tabs.clone())
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.folder));
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn a_file_is_changed_and_saved() {
    let mut t = Test::new("save");
    let path = t.file("a.txt", "one\r\ntwo");
    let out = t.open(&path);
    let n = t.only();
    has(&out, &format!("+text-field text{n}-0 value=\"one\\ntwo\""));
    has(&out, "title=a.txt");
    has(&out, "text-class=\"font-mono text-[14px]\"");
    has(&out, "CRLF");
    has(&out, ".set set-recent");
    has_not(&out, "+toolbar");

    let out = t.send(&format!("!input 0 text{n}-0 value=\"one\\ntwo!\" seat=c:s"));
    has(&out, "title=\"a.txt — Edited\"");
    has(&out, "!ack input 0 handled=true");
    has_not(&out, "text-field");
    t.editor.tick(Instant::now());
    assert_eq!(t.drafts(), 1);
    // Undoing everything is as good as saving it.
    let out = t.send(&format!("!input 1 text{n}-0 value=\"one\\ntwo\" seat=c:s"));
    has(&out, "title=a.txt");
    t.editor.tick(Instant::now());
    assert_eq!(t.drafts(), 0);

    t.send(&format!(
        "!input 2 text{n}-0 value=\"one\\nthree\" seat=c:s"
    ));
    let out = t.send(&format!("!keydown 0 body{n} key=s mod-meta seat=c:s"));
    has(&out, "title=a.txt");
    assert_eq!(t.read("a.txt"), "one\r\nthree");
    assert!(t.goes_on);
    let w = t.window(n);
    let out = t.send(&format!("!close 0 w{w}"));
    has(&out, &format!("-app-window w{w}"));
    assert!(!t.goes_on);
}

#[test]
fn closing_asks_first() {
    let mut t = Test::new("close");
    let n = t.editor.create(false);
    t.send(&format!("!input 0 text{n}-0 value=text seat=c:s"));
    t.editor.tick(Instant::now());
    let w = t.window(n);
    let out = t.send(&format!("!close 0 w{w}"));
    has(&out, &format!("+alert ask{n}-1"));
    has(&out, "Save changes to “Untitled”?");
    let out = t.send(&format!("!press 9 ask{n}-1 button=cancel seat=c:s"));
    has(&out, &format!("-alert ask{n}-1"));
    has(&out, &format!(".focus text{n}-0 seat=c:s"));

    // It has no name yet.
    t.send(&format!("!close 1 w{w}"));
    let out = t.send(&format!("!press 0 ask{n}-2 button=save seat=c:s"));
    has(&out, &format!("+file-dialog to{n}"));
    has(&out, "name=Untitled.txt");
    let path = t.folder.join("new.txt");
    let select = format!("!select 0 to{n} paths=\"{}\"", path.display());
    let out = t.send(&select);
    has(&out, &format!("-app-window w{w}"));
    assert_eq!(t.read("new.txt"), "text");
    assert_eq!(t.drafts(), 0);
    assert!(!t.goes_on);
}

#[test]
fn quitting_asks_for_each() {
    let mut t = Test::new("quit");
    let a = t.editor.create(false);
    let b = t.editor.create(false);
    let c = t.editor.create(false);
    t.send(&format!(
        "!input 0 text{a}-0 value=a !input 1 text{c}-0 value=c"
    ));
    let out = t.send("!quit 0 main");
    has(&out, &format!("+alert ask{a}-1"));
    has_not(&out, &format!("+alert ask{c}"));
    let out = t.send(&format!("!press 0 ask{a}-1 button=discard"));
    has(&out, &format!("+alert ask{c}-1"));
    // Nothing is closed then, whatever was said before.
    let out = t.send(&format!("!press 1 ask{c}-1 button=cancel"));
    has_not(&out, "-app-window w");
    assert!(t.goes_on && t.editor.closing == Closing::Nothing);
    assert_eq!(t.editor.tabs.keys().copied().collect::<Vec<_>>(), [a, b, c]);
    t.send(&format!(
        "!quit 1 main !press 2 ask{a}-2 button=discard !press 3 ask{c}-2 button=discard"
    ));
    assert!(!t.goes_on);
}

#[test]
fn a_window_has_tabs() {
    let mut t = Test::new("tabs");
    let (w, tabs) = t.window_of(3);
    let [a, b, c] = tabs[..] else {
        panic!("three tabs");
    };
    let out = t.send(&format!("!input 0 text{a}-0 value=x"));
    // The title is that of the other one.
    has(&out, &format!("@tab tab{w}-{a} label=Untitled"));
    has(&out, "edited");
    has_not(&out, "@app-window");
    let out = t.send(&format!("!select 0 tab{w}-{a} seat=c:s"));
    has(&out, &format!("active=tab{w}-{a}"));
    has(&out, "title=\"Untitled — Edited\"");
    has(&out, &format!("-menu-item title{c}-File"));
    has(&out, &format!("+menu-item do{a}-save-m"));
    has(&out, &format!(".focus text{a}-0 seat=c:s"));
    let out = t.send(&format!("!input 1 text{a}-0 value=\"\""));
    has(&out, "~edited");
    let out = t.send(&format!("!move 0 tab{w}-{a} index=2"));
    has(&out, &format!("order=\"tab{w}-{b} tab{w}-{c} tab{w}-{a}\""));
    // The last one is closed, so that before it is shown.
    let out = t.send(&format!("!keydown 0 frame{w} key=w mod-meta seat=c:s"));
    has(&out, &format!("-tab tab{w}-{a}"));
    has(&out, &format!("active=tab{w}-{c}"));
    t.send(&format!("!close 0 tab{w}-{b}"));
    assert_eq!(t.editor.windows[&w].tabs, [c]);
    let out = t.send(&format!("!close 1 tab{w}-{c}"));
    has(&out, &format!("-app-window w{w}"));
    assert!(!t.goes_on);
}

#[test]
fn tabs_go_to_other_windows() {
    let mut t = Test::new("detach");
    let (w, tabs) = t.window_of(2);
    let [a, b] = tabs[..] else {
        panic!("two tabs");
    };
    t.send(&format!("!input 0 text{a}-0 value=x"));
    let out = t.send(&format!("!detach 0 tab{w}-{a} x=300 y=220 seat=c:s"));
    let new = t.window(a);
    assert_ne!(new, w);
    has(&out, "x=200 y=200");
    has(&out, &format!("+tab tab{new}-{a} label=Untitled"));
    // The text itself isn't made again, so one can still undo.
    has(&out, &format!("+view body{a}"));
    has_not(&out, "+text-field");
    let place = |part: String| out.find(&part).unwrap();
    assert!(place(format!("+view body{a}")) < place(format!("-tab tab{w}-{a}")));
    let window = t.editor.windows.keys().copied().collect::<Vec<_>>();
    assert_eq!(window, [w, new]);
    // The only one of a window stays there.
    has_not(&t.send(&format!("!detach 1 tab{w}-{b}")), "+app-window");

    // As with “Merge all windows”
    let out = t.send(&format!(
        "!attach 0 tabs{w} tab=byo-editor:tab{new}-{a} index=0"
    ));
    has(&out, &format!("-app-window w{new}"));
    has(&out, &format!("order=\"tab{w}-{a} tab{w}-{b}\""));
    assert_eq!(t.editor.windows.len(), 1);
    // Those with a question stay where that is.
    t.send(&format!("!close 0 tab{w}-{a}"));
    has_not(&t.send(&format!("!detach 2 tab{w}-{a}")), "+app-window");
}

#[test]
fn closing_a_window_asks_for_each_tab() {
    let mut t = Test::new("window");
    let (w, tabs) = t.window_of(3);
    let [a, b, c] = tabs[..] else {
        panic!("three tabs");
    };
    let other = t.editor.create(false);
    t.send(&format!(
        "!input 0 text{a}-0 value=a !input 1 text{c}-0 value=c !input 2 text{other}-0 value=o"
    ));
    t.send(&format!("!select 0 tab{w}-{b}"));
    let out = t.send(&format!("!close 0 w{w}"));
    has(&out, &format!("+alert ask{a}-1"));
    // One sees what it is about.
    has(&out, &format!("active=tab{w}-{a}"));
    let out = t.send(&format!("!press 0 ask{a}-1 button=discard"));
    has(&out, &format!("+alert ask{c}-1"));
    t.send(&format!("!press 1 ask{c}-1 button=cancel"));
    assert_eq!(t.editor.windows[&w].tabs, [a, b, c]);
    // What was typed isn't lost after all.
    let out = t.send(&format!("!close 1 tab{w}-{a}"));
    has(&out, &format!("+alert ask{a}-2"));
    t.send(&format!("!press 2 ask{a}-2 button=discard !close 2 w{w}"));
    let out = t.send(&format!("!press 3 ask{c}-2 button=discard"));
    has(&out, &format!("-app-window w{w}"));
    assert_eq!(t.only(), other);
}

#[test]
fn files_in_tabs() {
    let mut t = Test::new("in-tabs");
    let (a, b) = (t.file("a.txt", "a"), t.file("b.txt", "b"));
    t.open(&a);
    let first = t.only();
    t.open(&b);
    assert_eq!(t.editor.windows.len(), 2);
    let w = t.window(first);
    let c = t.file("c.txt", "c");
    t.send(&format!(
        "!change 0 preference-open-in-tabs value=true !activate 0 w{w}"
    ));
    let out = t.open(&c);
    has(&out, "+tab tab");
    has_not(&out, "+app-window");
    assert_eq!(t.editor.windows[&w].tabs.len(), 2);
    // One that is open is shown where it is.
    let out = t.open(&a);
    has(&out, &format!("active=tab{w}-{first}"));
    has(&out, &format!(".activate w{w}"));
    // A new one that is empty isn't of any use then.
    t.send(&format!("!keydown 0 body{first} key=t mod-ctrl"));
    let d = t.file("d.txt", "d");
    t.open(&d);
    assert_eq!(t.editor.windows[&w].tabs.len(), 3);
}

#[test]
fn others_change_a_file_of_another_tab() {
    let mut t = Test::new("behind");
    let path = t.file("a.txt", "old");
    t.open(&path);
    let n = t.only();
    let w = t.window(n);
    t.send(&format!("!new 0 tabs{w}"));
    t.file("a.txt", "newer");
    t.editor.tick(Instant::now());
    has_not(&t.wait(), "+app-window");
    let out = t.send(&format!("!select 0 tab{w}-{n}"));
    has(&out, "value=newer");
}

#[test]
fn what_was_not_saved_comes_back() {
    let mut t = Test::new("drafts");
    let path = t.file("a.txt", "old");
    t.open(&path);
    let n = t.only();
    t.send(&format!("!input 0 text{n}-0 value=new"));
    t.editor.write_drafts();
    // As after a crash
    let (out, take) = test_out();
    let (sender, inputs) = mpsc::channel();
    t.editor = Editor::new(out, sender, t.folder.join("drafts"));
    t.inputs = inputs;
    t.out = Box::new(take);
    t.editor.restore();
    let n = t.only();
    let out = t.wait();
    has(&out, "value=new");
    has(&out, "title=\"a.txt — Edited\"");
    t.editor.tick(Instant::now());
    has_not(&t.wait(), "ask");
    t.send(&format!("!activate 0 do{n}-save-m"));
    assert_eq!(t.read("a.txt"), "new");
    assert_eq!(t.drafts(), 0);
}

#[test]
fn others_change_the_file() {
    let mut t = Test::new("others");
    let path = t.file("a.txt", "old");
    t.open(&path);
    let n = t.only();
    // Nothing was changed here, so it only follows.
    t.send(&format!(
        "!selection 0 text{n}-0 from=3 to=3 caret=3 seat=gpu:s"
    ));
    t.send(&format!("!focus 0 text{n}-0 seat=gpu:s"));
    t.file("a.txt", "older");
    t.editor.tick(Instant::now());
    let out = t.wait();
    has_not(&out, "+alert");
    has_not(&out, "+text-field");
    has(
        &out,
        &format!(".replace text{n}-0 ranges=2-3 text=der seat=gpu:s"),
    );
    has(&out, &format!(".select text{n}-0 from=5 to=5 seat=gpu:s"));
    t.send(&format!("!input 0 text{n}-0 value=older"));
    assert!(!t.editor.tabs[&n].document.is_changed());

    t.send(&format!("!input 1 text{n}-0 value=mine"));
    t.file("a.txt", "newer");
    t.editor.tick(Instant::now());
    let out = t.wait();
    has(&out, "“a.txt” was changed by another app");
    let out = t.send(&format!("!press 0 ask{n}-1 button=load"));
    has(&out, &format!("-text-field text{n}-0"));
    has(&out, &format!("+text-field text{n}-1 value=newer"));
    // An event for the old one
    has(
        &t.send(&format!("!input 0 text{n}-0 value=x")),
        "handled=false",
    );

    t.send(&format!("!input 1 text{n}-1 value=mine"));
    t.file("a.txt", "theirs");
    let out = t.send(&format!("!activate 0 do{n}-save-m"));
    has(&out, "Do you want to replace it with your version?");
    assert_eq!(t.read("a.txt"), "theirs");
    t.send(&format!("!press 1 ask{n}-2 button=yes"));
    assert_eq!(t.read("a.txt"), "mine");

    std::fs::remove_file(&path).unwrap();
    t.editor.tick(Instant::now());
    has(&t.wait(), "The file no longer exists");
    t.send(&format!("!activate 1 do{n}-save-m"));
    assert_eq!(t.read("a.txt"), "mine");
}

#[test]
fn typing_while_the_file_is_loaded_again() {
    let mut t = Test::new("typing");
    let path = t.file("a.txt", "old");
    t.open(&path);
    let n = t.only();
    t.file("a.txt", "newer");
    t.editor.reload(n);
    let out = t.send(&format!("!input 0 text{n}-0 value=mine"));
    has(&out, "to the saved version?");
    has_not(&out, "-text-field");
}

#[test]
fn what_can_not_be_saved() {
    let mut t = Test::new("lost");
    let rtf = "{\\rtf1 a{\\pict 00}\\qc b}";
    let path = t.file("a.rtf", rtf);
    let out = t.open(&path);
    let n = t.only();
    has(&out, "value=ab");
    has(&out, "+toolbar");
    t.send(&format!("!input 0 text{n}-0 value=abc spans=\"0-1 bold\""));
    let out = t.send(&format!("!activate 0 do{n}-save-m"));
    has(&out, "alignment and pictures");
    assert_eq!(t.read("a.rtf"), rtf);
    t.send(&format!("!press 0 ask{n}-1 button=yes"));
    has(&t.read("a.rtf"), "{\\b a}bc");
    // There is nothing more to lose.
    t.send(&format!("!input 1 text{n}-0 value=abcd"));
    let out = t.send(&format!("!activate 1 do{n}-save-m"));
    has_not(&out, "+alert ask");
    has(&t.read("a.rtf"), "abcd");

    let path = t.file("b.txt", b"caf\xe9");
    let out = t.open(&path);
    has(&out, "Windows-1252");
    let n = t.editor.front;
    t.send(&format!("!input 0 text{n}-0 value=café日"));
    let out = t.send(&format!("!activate 0 do{n}-save-m"));
    has(&out, "“日” can’t be saved in this file");
    t.send(&format!("!press 0 ask{n}-1 button=yes"));
    assert_eq!(t.read("b.txt"), "café日");

    let path = t.file("c.bin", b"\0\x01\x02");
    has(&t.open(&path), "“c.bin” couldn’t be opened");
}

#[test]
fn styles_and_kinds() {
    let mut t = Test::new("styles");
    let n = t.editor.create(true);
    let out = t.send(&format!(
        "!format 0 text{n}-0 bold paragraph=heading-1 seat=c:s"
    ));
    has(&out, "label=\"Heading 1\"");
    has(&out, "label=Bold selected");
    let out = t.send(&format!("!press 0 do{n}-italic seat=c:s"));
    has(&out, &format!(".format text{n}-0 style=italic seat=c:s"));
    let out = t.send(&format!("!press 1 para{n} seat=c:s"));
    has(&out, &format!("+popup styles{n} at=para{n}"));
    let out = t.send(&format!(
        "!activate 0 do{n}-heading-1-p seat=c:s !close 0 styles{n}"
    ));
    has_not(&out, ".format");
    has(&out, &format!("-popup styles{n}"));
    let out = t.send(&format!("!activate 1 do{n}-code-block-p seat=c:s"));
    has(&out, "paragraph=code");

    let out = t.send(&format!("!activate 2 do{n}-link-m seat=c:s"));
    has(&out, &format!("+alert ask{n}-1"));
    let typed = format!("!press 9 ask{n}-1 button=yes text=byo.org seat=c:s");
    let out = t.send(&typed);
    has(&out, &format!(".format text{n}-0 link="));
    has(&out, "https://byo.org");

    t.send(&format!(
        "!input 1 text{n}-0 value=\"a\\nb\" spans=\"0-1 bold\" paragraphs=\"\""
    ));
    let out = t.send(&format!(
        "!keydown 1 body{n} key=T mod-ctrl mod-shift seat=c:s"
    ));
    has(&out, "Convert to plain text?");
    let out = t.send(&format!("!press 2 ask{n}-2 button=yes"));
    has(&out, &format!("-toolbar bar{n}"));
    has(&out, &format!("+text-field text{n}-1 value=\"a\\nb\""));
    // Nothing to format there
    has(
        &t.send(&format!("!keydown 2 body{n} key=b mod-ctrl")),
        "handled=false",
    );
}

#[test]
fn finding_and_replacing() {
    let mut t = Test::new("find");
    let path = t.file("a.txt", "One two\none two");
    t.open(&path);
    let n = t.only();
    let out = t.send(&format!("!keydown 0 body{n} key=f mod-meta seat=c:s"));
    has(&out, &format!("+text-field find{n}"));
    has(&out, &format!(".focus find{n} seat=c:s"));
    let out = t.send(&format!("!input 0 find{n} value=one seat=c:s"));
    has(&out, &format!(".select text{n}-0 from=0 to=3 seat=c:s"));
    has(&out, &format!(".mark text{n}-0 ranges=\"0-3, 8-11\""));
    has(&out, "1 of 2");
    let out = t.send(&format!("!keydown 1 over{n} key=Enter seat=c:s"));
    has(&out, "from=8 to=11");
    has(&out, "2 of 2");
    let out = t.send(&format!("!keydown 2 over{n} key=Enter seat=c:s"));
    has(&out, "from=0 to=3");
    let out = t.send(&format!("!change 0 case{n} checked=true seat=c:s"));
    has(&out, "1 of 1");
    t.send(&format!("!change 1 case{n} checked=false seat=c:s"));

    let out = t.send(&format!("!activate 0 do{n}-replace-m seat=c:s"));
    has(&out, &format!("+text-field with{n}"));
    t.send(&format!("!input 1 with{n} value=1 seat=c:s"));
    t.send(&format!(
        "!selection 0 text{n}-0 from=0 to=3 caret=3 seat=c:s"
    ));
    let out = t.send(&format!("!press 0 do{n}-replace-one seat=c:s"));
    has(
        &out,
        &format!(".replace text{n}-0 ranges=0-3 text=1 seat=c:s"),
    );
    let out = t.send(&format!(
        "!selection 1 text{n}-0 from=1 to=1 caret=1 seat=c:s \
         !input 2 text{n}-0 value=\"1 two\\none two\" seat=c:s"
    ));
    has(&out, "from=6 to=9");
    t.send(&format!("!input 3 find{n} value=two seat=c:s"));
    let out = t.send(&format!("!press 1 do{n}-replace-all seat=c:s"));
    has(&out, "ranges=\"2-5, 10-13\"");
    let out = t.send(&format!("!keydown 3 over{n} key=Escape seat=c:s"));
    has(&out, &format!("-view row{n}-find"));
    has(&out, "ranges=\"\"");
    has(&out, &format!(".focus text{n}-0 seat=c:s"));
}

#[test]
fn where_one_is() {
    let mut t = Test::new("place");
    let path = t.file("a.txt", "one\ntwo words\nthree");
    has(&t.open(&path), "3 lines");
    let n = t.only();
    let out = t.send(&format!(
        "!selection 0 text{n}-0 from=4 to=13 caret=13 seat=c:s"
    ));
    has(&out, "Line 2, column 10");
    has(&out, "2 words and 9 characters selected");
    t.send(&format!("!keydown 0 body{n} key=l mod-ctrl seat=c:s"));
    let out = t.send(&format!("!press 0 ask{n}-1 button=yes text=3 seat=c:s"));
    has(&out, &format!(".select text{n}-0 from=14 to=19 seat=c:s"));
}

#[test]
fn large_files_can_be_read() {
    let mut t = Test::new("large");
    let path = t.file("a.log", "a line\n".repeat(20_000));
    let out = t.open(&path);
    let n = t.only();
    has(&out, &format!("+list-view lines{n}-0 count=20001"));
    has(&out, "Read-Only");
    assert!(out.len() < 100_000, "{}", out.len());
    let out = t.send(&format!("!range 0 lines{n}-0 first=100 last=120"));
    has(&out, &format!("+list-item row{n}-0-100 index=100"));
    has_not(&out, "index=121");
    t.send(&format!("!keydown 0 body{n} key=f mod-ctrl seat=c:s"));
    let out = t.send(&format!("!input 0 find{n} value=line seat=c:s"));
    has(&out, "1 of 20,000");
    let out = t.send(&format!("!press 0 do{n}-find-next seat=c:s"));
    has(&out, &format!(".select lines{n}-0 selected=1"));
    let w = t.window(n);
    t.send(&format!("!close 0 w{w}"));
    assert!(!t.goes_on);
}

#[test]
fn files_are_dropped() {
    let mut t = Test::new("drop");
    let path = t.file("a b.txt", "x");
    let n = t.editor.create(false);
    t.wait();
    let out = t.send(&format!("!dragover 0 body{n} types=\"text/plain\""));
    has(&out, "!ack dragover 0 handled=false");
    let types = "types=\"text/uri-list,text/plain\" actions=\"copy,move\"";
    let out = t.send(&format!("!dragover 1 body{n} {types}"));
    has(&out, "!ack dragover 1 handled=true action=copy");
    let out = t.send(&format!("!drop 0 body{n} drag=files:d1 {types}"));
    has(&out, "files:d1 type=text/uri-list");
    let seq = *t.editor.pasting.keys().next().unwrap();
    let list = uri::of_paths(&[&path]).trim_end().to_owned();
    let out = t.send(&format!(".paste {seq} type=text/uri-list text=\"{list}\""));
    has(&out, ".dropped files:d1 action=copy");
    has(&out, "title=\"a b.txt\"");
    // The window was empty.
    assert_eq!(t.only(), n);
}

#[test]
fn settings() {
    let mut t = Test::new("settings");
    let n = t.editor.create(false);
    t.wait();
    let out = t.send(
        "!change 0 preference-wrap value=false !change 1 set-recent value=\"/a/x.txt\\n/b/x.txt\"",
    );
    has(&out, &format!("@text-field text{n}-0 wrap=off"));
    has(&out, "label=\"x.txt — a\"");
    let out = t.send(&format!("!activate 0 do{n}-larger-m"));
    has(&out, ".set preference-font-size value=15");
    has(&out, "text-[15px]");
    let out = t.send(&format!("!activate 1 do{n}-forget-m"));
    has(&out, ".set set-recent value=\"\"");
}

#[test]
fn a_window_for_settings() {
    let mut t = Test::new("preferences");
    let n = t.editor.create(false);
    let w = t.window(n);
    t.wait();
    let out = t.send(&format!("!keydown 0 body{n} key=\",\" mod-ctrl seat=c:s"));
    has(&out, "+app-window preferences");
    has(&out, "title=\"Text Editor Settings\"");
    has(
        &out,
        "+font-well preference-in-font-family family=monospace size=14",
    );
    let out = t.send("!change 0 preference-in-font-family family=monospace size=20");
    has(&out, ".set preference-font-size value=20");
    has(&out, "text-[20px]");
    // The menu changes the same.
    let out = t.send(&format!("!activate 0 do{n}-wrap-m"));
    has(&out, ".set preference-wrap value=false");
    has(&out, "wrap=off");
    let out = t.send("!close 0 preferences");
    has(&out, "-app-window preferences");

    // It goes with the last window.
    t.send("!action 0 main name=settings !action 1 main name=new");
    let other = *t.editor.windows.keys().next_back().unwrap();
    has_not(
        &t.send(&format!("!close 0 w{other}")),
        "-app-window preferences",
    );
    let out = t.send(&format!("!close 0 w{w}"));
    has(&out, "-app-window preferences");
    assert!(!t.goes_on);

    // Without a window, it is there for as long as it is open.
    let mut t = Test::new("only-preferences");
    has_not(&t.send("!action 0 main name=settings"), "parent=");
    assert!(t.goes_on);
    t.send("!close 0 preferences");
    assert!(!t.goes_on);
}

#[test]
fn fonts() {
    let mut t = Test::new("fonts");
    let n = t.editor.create(false);
    let w = t.window(n);
    t.wait();
    let out = t.send(&format!("!activate 0 do{n}-fonts-m"));
    has(&out, &format!("+font-dialog fonts{n} title="));
    has(&out, &format!("parent=w{w}"));
    has(&out, "family=monospace size=14");
    let out = t.send(&format!("!change 0 fonts{n} family=\"Fira Code\" size=16"));
    has(&out, ".set preference-font-family value=\"Fira Code\"");
    has(&out, ".set preference-font-size value=16");
    has(&out, "font-family='\"Fira Code\"'");
    // The menu goes back to that of the system.
    let out = t.send(&format!("!activate 1 do{n}-mono-m"));
    has(&out, ".set preference-font-family value=monospace");
    has(
        &out,
        "text-class=\"font-mono text-[16px]\" font-family=\"\"",
    );
    let out = t.send(&format!("!close 0 fonts{n}"));
    has(&out, &format!("-font-dialog fonts{n}"));

    // A document has its own.
    let n = t.editor.create(true);
    t.wait();
    t.send(&format!("!input 0 text{n}-0 value=One seat=c:s"));
    let out = t.send(&format!("!activate 2 do{n}-fonts-m"));
    has(&out, "family=Helvetica");
    let out = t.send(&format!("!change 1 fonts{n} family=Inter"));
    has(&out, "font-family='\"Inter\"'");
    has_not(&out, ".set");
    let Kind::Rich(base) = &t.editor.tabs[&n].document.kind else {
        panic!("it is rich");
    };
    assert_eq!(base.font, "Inter");
    assert!(t.editor.tabs[&n].document.is_changed());
    t.send(&format!("!change 2 fonts{n} family=monospace"));
    let bytes = t.editor.tabs[&n].document.bytes().unwrap();
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("\\f0\\fnil\\fcharset0 Courier New;")
    );
}

#[test]
fn small_things() {
    assert_eq!(copy_name("a.tar.gz"), "a.tar copy.gz");
    assert_eq!(copy_name(".profile"), ".profile copy");
    assert_eq!(whole_address(" byo.org/a "), "https://byo.org/a");
    assert_eq!(whole_address("a@byo.org"), "mailto:a@byo.org");
    assert_eq!(whole_address("http://x"), "http://x");
    assert_eq!(whole_address(""), "");
    let mut names: Vec<_> = MENUS.iter().flat_map(|(_, items)| *items).collect();
    names.retain(|(_, _, keys)| !keys.is_empty());
    let count = names.len();
    names.sort_by_key(|(_, _, keys)| *keys);
    names.dedup_by_key(|(_, _, keys)| *keys);
    assert_eq!(names.len(), count, "each key is for one thing");
}

#[test]
fn sharing() {
    let mut t = Test::new("sharing");
    let n = t.editor.create(false);
    t.wait();
    // The window was empty.
    t.send("!share 0 main text=\"One\\nTwo\" title=\"A/b\"");
    assert_eq!(t.only(), n);
    let document = &t.editor.tabs[&n].document;
    assert_eq!(
        (document.name.as_str(), document.content.text.as_str()),
        ("A b", "One\nTwo")
    );
    assert!(document.is_changed());
    let out = t.send(&format!("!activate 0 do{n}-share-m"));
    let w = t.window(n);
    has(
        &out,
        &format!("+share share{n} parent=w{w} title=\"A b\" text="),
    );
    has(
        &t.send(&format!("!done 0 share{n}")),
        &format!("-share share{n}"),
    );
    let out = t.send(&format!("!press 0 do{n}-share"));
    has(&out, &format!("+share share{n} parent=w{w}"));
    t.send(&format!("!close 0 share{n}"));
    // What is in a file stays one.
    let path = t.file("c.txt", "Three");
    let out = t.send(&format!("!share 1 main paths=\"{}\"", path.display()));
    has(&out, "title=c.txt");
    let n = t.editor.front;
    let out = t.send(&format!("!activate 1 do{n}-share-m"));
    let w = t.window(n);
    has(&out, &format!("+share share{n} parent=w{w} paths="));
    has(&t.send("!share 2 main title=x"), "handled=false");
}

/// A field says first where the caret is, and then what was typed.
#[test]
fn the_column_is_that_of_the_new_text() {
    let mut t = Test::new("column");
    let path = t.file("a.txt", "");
    t.open(&path);
    let n = t.only();
    t.send(&format!(
        "!selection 0 text{n}-0 from=5 to=5 caret=5 seat=gpu:s"
    ));
    let out = t.send(&format!("!input 0 text{n}-0 value=Hello"));
    has(&out, "Line 1, column 6");
}

#[test]
fn directions() {
    let mut t = Test::new("directions");
    let n = t.editor.create(true);
    t.wait();
    t.send(&format!("!input 0 text{n}-0 value=One seat=c:s"));
    let out = t.send(&format!("!activate 0 do{n}-writing-vertical-rl-m"));
    has(&out, &format!("@text-field text{n}-0 "));
    has(&out, "class=writing-vertical-rl");
    // It is part of the file, which isn't saved yet.
    let document = &t.editor.tabs[&n].document;
    assert!(document.is_changed());
    let bytes = String::from_utf8(document.bytes().unwrap()).unwrap();
    assert!(bytes.contains("\\stextflow1"), "{bytes}");
    // That of plain text isn't.
    let n = t.editor.create(false);
    t.wait();
    t.send(&format!("!activate 1 do{n}-writing-horizontal-m"));
    assert!(!t.editor.tabs[&n].document.is_changed());
    let out = t.send("!change 0 preference-writing value=vertical-lr");
    has_not(&out, "class=writing-vertical-lr");
    let out = t.send(&format!("!activate 2 do{n}-writing-auto-m"));
    has(&out, "class=writing-vertical-lr");
}
