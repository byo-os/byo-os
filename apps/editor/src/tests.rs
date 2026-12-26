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
        assert_eq!(self.editor.windows.len(), 1);
        *self.editor.windows.keys().next().unwrap()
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
    let out = t.send(&format!("!close 0 w{n}"));
    has(&out, &format!("-app-window w{n}"));
    assert!(!t.goes_on);
}

#[test]
fn closing_asks_first() {
    let mut t = Test::new("close");
    let n = t.editor.create(false);
    t.send(&format!("!input 0 text{n}-0 value=text seat=c:s"));
    t.editor.tick(Instant::now());
    let out = t.send(&format!("!close 0 w{n}"));
    has(&out, &format!("+app-window ask{n}-1"));
    has(&out, "Save the changes to “Untitled”?");
    let out = t.send(&format!("!keydown 0 askbody{n}-1 key=Escape seat=c:s"));
    has(&out, &format!("-app-window ask{n}-1"));
    has(&out, &format!(".focus text{n}-0 seat=c:s"));

    // It has no name yet.
    t.send(&format!("!close 1 w{n}"));
    let out = t.send(&format!("!press 0 answer{n}-2-save seat=c:s"));
    has(&out, &format!("+file-dialog to{n}"));
    has(&out, "name=Untitled.txt");
    let path = t.folder.join("new.txt");
    let select = format!("!select 0 to{n} paths=\"{}\"", path.display());
    let out = t.send(&select);
    has(&out, &format!("-app-window w{n}"));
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
    has(&out, &format!("-app-window w{b}"));
    has(&out, &format!("+app-window ask{a}-1"));
    has_not(&out, &format!("+app-window ask{c}"));
    let out = t.send(&format!("!press 0 answer{a}-1-discard"));
    has(&out, &format!("+app-window ask{c}-1"));
    t.send(&format!("!press 1 answer{c}-1-cancel"));
    assert!(t.goes_on && !t.editor.is_quitting);
    t.send(&format!("!quit 1 main !press 2 answer{c}-2-discard"));
    assert!(!t.goes_on);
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
    t.file("a.txt", "newer");
    t.editor.tick(Instant::now());
    let out = t.wait();
    has(&out, "“a.txt” is another one now");
    let out = t.send(&format!("!press 0 answer{n}-1-load"));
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
    has(&out, "Do you want to replace that?");
    assert_eq!(t.read("a.txt"), "theirs");
    t.send(&format!("!press 1 answer{n}-2-yes"));
    assert_eq!(t.read("a.txt"), "mine");

    std::fs::remove_file(&path).unwrap();
    t.editor.tick(Instant::now());
    has(&t.wait(), "The file was removed");
    t.send(&format!("!activate 1 do{n}-save-m"));
    assert_eq!(t.read("a.txt"), "mine");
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
    has(&out, "alignment, pictures");
    assert_eq!(t.read("a.rtf"), rtf);
    t.send(&format!("!press 0 answer{n}-1-yes"));
    has(&t.read("a.rtf"), "{\\b a}bc");
    // There is nothing more to lose.
    t.send(&format!("!input 1 text{n}-0 value=abcd"));
    let out = t.send(&format!("!activate 1 do{n}-save-m"));
    has_not(&out, "+app-window ask");
    has(&t.read("a.rtf"), "abcd");

    let path = t.file("b.txt", b"caf\xe9");
    let out = t.open(&path);
    has(&out, "Windows-1252");
    let n = t.editor.front;
    t.send(&format!("!input 0 text{n}-0 value=café日"));
    let out = t.send(&format!("!activate 0 do{n}-save-m"));
    has(&out, "“日” can’t be saved in this file");
    t.send(&format!("!press 0 answer{n}-1-yes"));
    assert_eq!(t.read("b.txt"), "café日");

    let path = t.file("c.bin", b"\0\x01\x02");
    has(&t.open(&path), "“c.bin” can’t be opened");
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
    has(&out, &format!("+text-field typed{n}-1"));
    let typed =
        format!("!input 0 typed{n}-1 value=byo.org !keydown 0 askbody{n}-1 key=Enter seat=c:s");
    let out = t.send(&typed);
    has(&out, &format!(".format text{n}-0 link="));
    has(&out, "https://byo.org");

    t.send(&format!(
        "!input 1 text{n}-0 value=\"a\\nb\" spans=\"0-1 bold\" paragraphs=\"\""
    ));
    let out = t.send(&format!(
        "!keydown 1 body{n} key=T mod-ctrl mod-shift seat=c:s"
    ));
    has(&out, "Make plain text?");
    let out = t.send(&format!("!press 2 answer{n}-2-yes"));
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
    let out = t.send(&format!(
        "!input 0 typed{n}-1 value=3 !press 0 answer{n}-1-yes seat=c:s"
    ));
    has(&out, &format!(".select text{n}-0 from=14 to=19 seat=c:s"));
}

#[test]
fn large_files_can_be_read() {
    let mut t = Test::new("large");
    let path = t.file("a.log", "a line\n".repeat(20_000));
    let out = t.open(&path);
    let n = t.only();
    has(&out, &format!("+list-view lines{n}-0 count=20001"));
    has(&out, "Read only");
    assert!(out.len() < 100_000, "{}", out.len());
    let out = t.send(&format!("!range 0 lines{n}-0 first=100 last=120"));
    has(&out, &format!("+list-item row{n}-0-100 index=100"));
    has_not(&out, "index=121");
    t.send(&format!("!keydown 0 body{n} key=f mod-ctrl seat=c:s"));
    let out = t.send(&format!("!input 0 find{n} value=line seat=c:s"));
    has(&out, "1 of 20000");
    let out = t.send(&format!("!press 0 do{n}-find-next seat=c:s"));
    has(&out, &format!(".select lines{n}-0 selected=1"));
    t.send(&format!("!close 0 w{n}"));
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
    let out =
        t.send("!change 0 set-wrap value=false !change 1 set-recent value=\"/a/x.txt\\n/b/x.txt\"");
    has(&out, &format!("@text-field text{n}-0 wrap=off"));
    has(&out, "label=\"x.txt — a\"");
    let out = t.send(&format!("!activate 0 do{n}-larger-m"));
    has(&out, ".set set-font-size value=15 type=number");
    has(&out, "text-[15px]");
    let out = t.send(&format!("!activate 1 do{n}-forget-m"));
    has(&out, ".set set-recent value=\"\"");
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
    let document = &t.editor.windows[&n].document;
    assert_eq!(
        (document.name.as_str(), document.content.text.as_str()),
        ("A b", "One\nTwo")
    );
    assert!(document.is_changed());
    let out = t.send(&format!("!activate 0 do{n}-share-m"));
    has(
        &out,
        &format!("+share share{n} parent=w{n} title=\"A b\" text="),
    );
    has(
        &t.send(&format!("!done 0 share{n}")),
        &format!("-share share{n}"),
    );
    // What is in a file stays one.
    let path = t.file("c.txt", "Three");
    let out = t.send(&format!("!share 1 main paths=\"{}\"", path.display()));
    has(&out, "title=c.txt");
    let n = t.editor.front;
    let out = t.send(&format!("!activate 1 do{n}-share-m"));
    has(&out, &format!("+share share{n} parent=w{n} paths="));
    has(&t.send("!share 2 main title=x"), "handled=false");
}
