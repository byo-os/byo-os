use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>);

const DOCK: &str = r#"own='size = 64\nedge = { side = "left" }\n' base='size = 48\n' global=''"#;

impl Test {
    /// With a domain that has a file
    fn new() -> Self {
        let mut t = Self::empty();
        let out = t.send(
            "+settings settings:all
             +settings-domain settings:domain-1 name=dock version=0 path=\"/s/dock.toml\" own",
        );
        t.answer(&out, "?read", "domain=dock", DOCK);
        t.send("!change 0 warned value=true");
        t.send("!range 0 domains first=0 last=30");
        let at = t.0.shown_domains().iter().position(|n| n == "dock");
        t.send(&format!("!select 0 domains selected={}", at.unwrap()));
        t.range();
        t
    }

    fn empty() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open();
        take();
        Self(app, Box::new(take))
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.0.commands(parse(text).unwrap()), "{text}");
        (self.1)()
    }

    fn range(&mut self) -> String {
        let list = self.0.list_id();
        self.send(&format!("!range 0 {list} first=0 last=50"))
    }

    /// Answer the request in `out` that has `part` in it.
    fn answer(&mut self, out: &str, kind: &str, part: &str, answer: &str) -> String {
        let mut asked = out.split('\n').filter(|l| l.starts_with(kind));
        let asked = asked.find(|l| l.contains(part)).expect(out);
        let seq = asked.split(' ').nth(1).unwrap();
        self.send(&format!(".{} {seq} {answer}", &kind[1..]))
    }

    /// Select a line of the list.
    fn select(&mut self, name: &str) -> String {
        let at = self.0.rows.iter().position(|r| show_path(&r.path) == name);
        let list = self.0.list_id();
        self.send(&format!("!select 0 {list} selected={}", at.expect(name)))
    }

    fn field(&self) -> String {
        format!("value-{}", self.0.editor.as_ref().unwrap().number)
    }
}

#[track_caller]
fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part} isn't in {out}");
    }
}

#[test]
fn everything_is_shown() {
    let mut t = Test::empty();
    let out = t.send("!range 0 domains first=0 last=30");
    // Known ones are there before anything answers.
    has_all(&out, &["content=toolbars", "content=appearance"]);
    let out = t.send("!change 0 warned value=false unset");
    has_all(&out, &["+app-window sheet", "Wrong values can break"]);
    let out = t.send("!press 0 do-ok");
    has_all(
        &out,
        &[".set warned value=true type=bool", "-app-window sheet"],
    );

    let mut t = Test::new();
    t.0.choose("dock");
    t.0.refresh();
    let out = t.range();
    has_all(&out, &["content=edge", "content=\"1 key\"", "content=64"]);
    let out = t.select("size");
    has_all(&out, &["Default: 48", "label=\"Use default\"", "value=64"]);
    let out = t.send("!pointerdown 0 tw-0 button=0");
    has_all(&out, &["content=side", "content=left"]);
}

#[test]
fn changing_and_undoing() {
    let mut t = Test::new();
    t.select("size");
    let field = t.field();
    let out = t.send(&format!("!input 0 {field} value=many"));
    has_all(&out, &["+state draft domain=dock key=size text=many"]);
    // It isn't lost if someone wants to see something else.
    let list = t.0.list_id();
    let out = t.send(&format!("!select 1 {list} selected=0"));
    has_all(
        &out,
        &["isn’t a number", &format!(".select {list} selected=1")],
    );
    assert!(!out.contains("?edit"), "{out}");
    let out = t.send(&format!("!change 0 {field} value=80 entered"));
    has_all(
        &out,
        &["?edit", "domain=dock key=size value=80", "-state draft"],
    );
    let done = r"before='size = 64\n' after='size = 80\n'";
    t.answer(&out, "?edit", "size", done);

    let out = t.send("!keydown 0 body key=z mod-ctrl");
    has_all(&out, &["text=\"size = 64", "was=\"size = 80"]);
    // Someone else has changed something, so only the key is changed.
    let out = t.answer(&out, "?edit", "was=", "error=changed");
    has_all(&out, &["domain=dock key=size value=64"]);
    let out = t.send("!activate 0 menu-redo");
    has_all(&out, &["text=\"size = 80"]);

    let out = t.send("!press 0 do-reset");
    has_all(&out, &["?edit", "domain=dock key=size"]);
    assert!(!out.contains("key=size value"), "{out}");
    let out = t.answer(&out, "?edit", "key=size", "error=no");
    has_all(&out, &["wasn’t changed", "?read"]);
}

#[test]
fn other_types_and_names() {
    let mut t = Test::new();
    t.select("size");
    let kind = t.field().replace("value", "kind");
    let out = t.send(&format!("!change 0 {kind} value=list"));
    has_all(&out, &["key=size value=[64]", "multiline", "label=Save"]);
    let out = t.send("!activate 0 menu-rename");
    has_all(&out, &["Rename “size”"]);
    let out = t.send("!change 0 sheet-name value=edge entered");
    has_all(&out, &["There is a key with this name"]);
    let out = t.send("!change 1 sheet-name value=width entered");
    has_all(&out, &["key=size to=width", "-app-window sheet"]);
    assert_eq!(t.0.selected, Some(("dock".into(), vec!["width".into()])));

    // New keys go into the table that is selected.
    t.select("edge");
    let out = t.send("!press 0 tb-new");
    has_all(&out, &["New key in “dock › edge”"]);
    t.send("!change 0 sheet-kind value=switch !input 0 sheet-name value=\"a b\"");
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["key='edge.\"a b\"' value=false", "+switch value-"]);
    let field = t.field();
    let out = t.send(&format!("!change 1 {field} checked=true"));
    has_all(&out, &["value=true", "checked=true"]);
}

#[test]
fn others_change_it() {
    let mut t = Test::new();
    t.select("size");
    let change = "@settings-domain settings:domain-1 version=1";
    let out = t.send(change);
    let new = DOCK.replace("64", "65");
    let out = t.answer(&out, "?read", "domain=dock", &new);
    has_all(&out, &["value=65"]);
    // What someone types stays.
    let field = t.field();
    t.send(&format!("!input 0 {field} value=7"));
    let out = t.send(&change.replace("=1", "=2"));
    let out = t.answer(&out, "?read", "domain=dock", DOCK);
    assert!(!out.contains("+text-field value"), "{out}");
    assert_eq!(t.0.editor.as_ref().unwrap().draft.as_deref(), Some("7"));

    let out = t.send("@settings-domain settings:domain-1 version=3 mistake=\"line 2\\nwrong\"");
    has_all(&out, &["The file has a mistake", "line 2: wrong"]);
}

#[test]
fn after_a_crash() {
    let mut t = Test::empty();
    t.send("+state draft domain=dock key=edge.side text=righ");
    let out = t.send(
        "+settings settings:all
         +settings-domain settings:domain-1 name=dock version=0 path=\"/s/dock.toml\" own",
    );
    let out = t.answer(&out, "?read", "domain=dock", DOCK);
    has_all(&out, &["value=righ", "+state draft"]);
    let field = t.field();
    let out = t.send(&format!("!change 0 {field} value=right"));
    has_all(&out, &[r#"key=edge.side value='"right"'"#]);
}

#[test]
fn searching() {
    let mut t = Test::new();
    t.send("!input 0 find-0 value=left");
    let out = t.range();
    has_all(&out, &["content=\"edge › side\"", "content=dock"]);
    let list = t.0.list_id();
    let out = t.send(&format!("!open 0 {list} index=0 seat=c:s"));
    has_all(&out, &["+text-field find-1", ".focus rows-"]);
    let path = vec!["edge".to_owned(), "side".to_owned()];
    assert_eq!(t.0.selected, Some(("dock".into(), path)));
    assert!(t.0.at().is_some());
}

#[test]
fn copying_and_files() {
    let mut t = Test::new();
    t.select("edge");
    let out = t.send("!keydown 0 body key=c mod-ctrl mod-shift seat=c:s");
    has_all(&out, &["+clipboard copied-"]);
    let out = t.send("?paste 0 copied-1 type=\"text/plain\"");
    has_all(&out, &["byo-settings write dock edge -toml"]);
    let out = t.send("+clipboard x:c seat=c:s types=text/plain");
    has_all(&out, &["-clipboard copied-"]);

    let out = t.send("+opener apps:opener !press 0 tb-edit");
    has_all(&out, &["?open", "apps:opener paths=\"/s/dock.toml\""]);
    let out = t.answer(&out, "?open", "dock", "error=no-app");
    has_all(&out, &["There is no app"]);
    let out = t.send("+application apps:files app-id=org.byo.Explorer !activate 0 menu-show");
    has_all(&out, &["?launch", "apps:files paths=\"/s/dock.toml\""]);

    let folder = std::env::temp_dir().join(format!("byo-config-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("dock.toml");
    let paths = format!("paths=\"{}\"", file.display());
    let out = t.send("!activate 0 menu-export");
    has_all(
        &out,
        &["+file-dialog export", "name=dock.toml", "mode=save"],
    );
    t.send(&format!("!select 0 export {paths}"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("size = 64\n"), "{text}");

    std::fs::write(&file, "size = 1\nnew = 2\n").unwrap();
    let out = t.send(&format!("!select 0 import {paths}"));
    has_all(&out, &["value=dock", "label=Replace", "label=Add"]);
    let out = t.send("!press 0 do-add");
    has_all(&out, &["text='size = 1", "new = 2", "was='size = 64"]);
    std::fs::write(&file, "size = ").unwrap();
    let out = t.send(&format!("!select 1 import {paths}"));
    has_all(&out, &["can’t be imported"]);
    std::fs::remove_dir_all(folder).unwrap();
}
