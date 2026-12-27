use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>);

const DOCK: &str = r##"own='size = 64\nedge = { side = "left" }\n' base='size = 48\nhides = true\ncolor = "#3b82f6"\n' global=''"##;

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
        t.send("!range 0 tree first=0 last=80");
        t.node("dock");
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
        self.send(&format!("!range 0 {list} first=0 last=80"))
    }

    /// Answer the request in `out` that has `part` in it.
    fn answer(&mut self, out: &str, kind: &str, part: &str, answer: &str) -> String {
        let mut asked = out.split('\n').filter(|l| l.starts_with(kind));
        let asked = asked.find(|l| l.contains(part)).expect(out);
        let seq = asked.split(' ').nth(1).unwrap();
        self.send(&format!(".{} {seq} {answer}", &kind[1..]))
    }

    fn node_at(&self, name: &str) -> usize {
        let at = self.0.nodes.iter().position(|n| n.name == name);
        at.expect(name)
    }

    /// Select a folder in the tree.
    fn node(&mut self, name: &str) -> String {
        let at = self.node_at(name);
        self.send(&format!("!select 0 tree selected={at}"))
    }

    fn line_at(&self, name: &str) -> usize {
        let at = self.0.lines.iter().position(|l| l.name == name);
        at.expect(name)
    }

    /// Select a line of the table.
    fn select(&mut self, name: &str) -> String {
        let (list, at) = (self.0.list_id(), self.line_at(name));
        self.send(&format!("!select 0 {list} selected={at}"))
    }

    /// Double-click it.
    fn enter(&mut self, name: &str) -> String {
        self.select(name);
        let (list, at) = (self.0.list_id(), self.line_at(name));
        self.send(&format!("!open 0 {list} index={at} seat=c:s"))
    }

    fn field(&self, kind: &str) -> String {
        let sheet = self.0.sheet.as_ref().unwrap();
        format!("{kind}-{}", sheet.field.as_ref().unwrap().number)
    }

    fn key(&mut self, props: &str) -> String {
        self.send(&format!("!keydown 0 body {props} seat=c:s"))
    }

    fn address(&self) -> String {
        self.0.address()
    }
}

fn key(path: &[&str]) -> Option<Place> {
    let path: Path = path.iter().map(|p| (*p).to_owned()).collect();
    Some(Place::key("dock", &path))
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
    let out = t.send("!range 0 tree first=0 last=80");
    // Known ones are there before anything answers.
    has_all(
        &out,
        &["content=Computer", "content=toolbars", "content=appearance"],
    );
    let out = t.send("!change 0 warned value=false unset");
    has_all(
        &out,
        &[
            "+alert question",
            "Changing settings here can cause problems",
        ],
    );
    let out = t.send("!press 0 question button=ok");
    has_all(
        &out,
        &[".set warned value=true type=bool", "-alert question"],
    );

    let mut t = Test::new();
    let color = "background-color=\"#3b82f6\"";
    t.0.go(Place::Domain("dock".into()));
    t.0.refresh();
    let out = t.range();
    let parts = [
        "content=edge",
        "content=\"1 key\"",
        "content=ab",
        "content=01",
    ];
    has_all(&out, &parts[..2]);
    has_all(&out, &[parts[3], color, "content=Yes", "content=64"]);
    has_all(
        &out,
        &["content=Color", "content=Number", "content=Boolean"],
    );
    let out = t.select("size");
    has_all(
        &out,
        &["TOML integer · Default: 48", "label=\"Restore Default\""],
    );
    // Its table is a folder.
    let out = t.enter("edge");
    has_all(&out, &["value=\"Computer › dock › edge\""]);
    has_all(&t.range(), &["content=side", "content=left", parts[2]]);
    let out = t.send("!activate 0 menu-up");
    has_all(&out, &["value=\"Computer › dock\""]);
    assert_eq!(t.0.selected, key(&["edge"]));
}

#[test]
fn the_tree() {
    let mut t = Test::new();
    let at = t.node_at("dock");
    let out = t.send(&format!("!pointerdown 0 tw-{at} button=0"));
    has_all(&out, &["content=edge", "fd:folder-open"]);
    t.key("key=ArrowRight target=tree");
    assert_eq!(t.address(), "Computer › dock › edge");
    // A folder that has what is shown is closed.
    t.send(&format!("!open 0 tree index={at}"));
    assert_eq!(t.address(), "Computer › dock");
    t.key("key=ArrowLeft target=tree");
    assert_eq!(t.address(), "Computer");
    let out = t.range();
    has_all(&out, &["Window frames and buttons", "content=Domain"]);
    t.key("key=ArrowLeft target=tree");
    assert_eq!(t.0.nodes.len(), 1);
}

#[test]
fn addresses() {
    let mut t = Test::new();
    let field = format!("address-{}", t.0.address_field);
    let out = t.send(&format!("!change 0 {field} value=dock.nothing entered"));
    has_all(&out, &["“dock.nothing” doesn’t exist"]);
    let out = t.send(&format!("!input 0 {field} value=dock.edge.s"));
    has_all(&out, &["-text lost"]);
    let out = t.send(&format!(
        "!change 1 {field} value=dock.edge.side entered seat=c:s"
    ));
    has_all(&out, &["value=\"Computer › dock › edge\"", ".focus rows-"]);
    assert_eq!(t.0.selected, key(&["edge", "side"]));
    t.send("!activate 0 menu-copy-path seat=c:s");
    let id = t.0.copied.as_ref().unwrap().id.clone();
    let out = t.send(&format!("?paste 0 {id} type=\"text/plain\""));
    has_all(&out, &["text=dock.edge.side"]);
}

#[test]
fn changing_and_undoing() {
    let mut t = Test::new();
    let out = t.enter("size");
    has_all(&out, &["Edit number", "value=64", "Hexadecimal"]);
    let field = t.field("edit");
    let out = t.send(&format!("!input 0 {field} value=many"));
    has_all(
        &out,
        &["+state draft domain=dock key=size kind=number text=many"],
    );
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["isn’t a number"]);
    assert!(!out.contains("?edit"), "{out}");
    let out = t.send(&format!("!change 0 {field} value=80 entered"));
    has_all(
        &out,
        &["?edit", "domain=dock key=size value=80", "-state draft"],
    );
    let done = r"before='size = 64\n' after='size = 80\n'";
    t.answer(&out, "?edit", "size", done);

    let out = t.key("key=z mod-ctrl");
    has_all(&out, &["text=\"size = 64", "was=\"size = 80"]);
    // Someone else has changed something, so only the key is changed.
    let out = t.answer(&out, "?edit", "was=", "error=changed");
    has_all(&out, &["domain=dock key=size value=64"]);
    let out = t.send("!activate 0 menu-redo");
    has_all(&out, &["text=\"size = 80"]);

    // There is nothing to ask for if it is yes or no.
    let out = t.enter("hides");
    has_all(&out, &["key=hides value=false", "content=No"]);
    assert!(t.0.sheet.is_none());

    t.select("size");
    let out = t.send("!press 0 do-reset");
    has_all(&out, &["?edit", "domain=dock key=size"]);
    assert!(!out.contains("key=size value"), "{out}");
    let out = t.answer(&out, "?edit", "key=size", "error=no");
    has_all(&out, &["wasn’t changed", "?read"]);
}

#[test]
fn numbers_and_other_types() {
    let mut t = Test::new();
    t.select("size");
    t.key("key=F4");
    let out = t.send(&format!("!change 0 {} value=hex", t.field("base")));
    has_all(&out, &["value=0x40"]);
    // It is the same number.
    let out = t.send("!press 0 do-ok");
    assert!(!out.contains("?edit"), "{out}");
    t.enter("size");
    let out = t.send(&format!("!change 0 {} value=list", t.field("kind")));
    has_all(&out, &["Edit list", "multiline", "value=64"]);
    let out = t.send(&format!("!input 0 {} value=\"1\\n2\"", t.field("edit")));
    has_all(&out, &["kind=list"]);
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["key=size value=\"[1, 2]\"", "-app-window sheet"]);
}

#[test]
fn names_and_new_keys() {
    let mut t = Test::new();
    t.select("size");
    let out = t.key("key=F2");
    has_all(&out, &["Rename “size”"]);
    let out = t.send("!press 0 question button=ok text=edge");
    has_all(&out, &["A key with this name already exists"]);
    let out = t.send("!press 1 question button=ok text=width");
    has_all(&out, &["key=size to=width", "-alert question"]);
    assert_eq!(t.0.selected, key(&["width"]));

    t.enter("edge");
    let out = t.send("!activate 0 menu-new-switch");
    has_all(&out, &["New boolean", "In dock › edge"]);
    t.send("!input 0 sheet-name value=\"a b\"");
    t.send(&format!("!change 0 {} checked=true", t.field("edit")));
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["key='edge.\"a b\"' value=true"]);
    assert_eq!(t.0.selected, key(&["edge", "a b"]));

    // The table that is shown gets another name.
    t.0.selected = None;
    t.key("key=F2");
    let out = t.send("!press 2 question button=ok text=border");
    has_all(&out, &["key=edge to=border"]);
    assert_eq!(t.address(), "Computer › dock › border");
    let out = t.send("!press 0 do-reset");
    has_all(&out, &["key=border"]);
    assert_eq!(t.address(), "Computer › dock");
}

#[test]
fn others_change_it() {
    let mut t = Test::new();
    let change = "@settings-domain settings:domain-1 version=1";
    let out = t.send(change);
    let new = DOCK.replace("64", "65");
    let out = t.answer(&out, "?read", "domain=dock", &new);
    has_all(&out, &["content=65"]);
    // What someone types stays.
    t.enter("size");
    let field = t.field("edit");
    t.send(&format!("!input 0 {field} value=7"));
    let out = t.send(&change.replace("=1", "=2"));
    let out = t.answer(&out, "?read", "domain=dock", DOCK);
    assert!(!out.contains("+text-field edit"), "{out}");
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["key=size value=7"]);

    let out = t.send("@settings-domain settings:domain-1 version=3 mistake=\"line 2\\nwrong\"");
    has_all(&out, &["This file contains an error", "line 2: wrong"]);

    // The folder that is shown is gone.
    t.enter("edge");
    let out = t.send("@settings-domain settings:domain-1 version=4");
    t.answer(&out, "?read", "domain=dock", "own='' base='' global=''");
    assert_eq!(t.address(), "Computer › dock");
}

#[test]
fn after_a_crash() {
    let mut t = Test::empty();
    t.send("+state draft domain=dock key=edge.side kind=text text=righ");
    let out = t.send(
        "+settings settings:all
         +settings-domain settings:domain-1 name=dock version=0 path=\"/s/dock.toml\" own",
    );
    let out = t.answer(&out, "?read", "domain=dock", DOCK);
    has_all(&out, &["value=righ", "+state draft"]);
    let field = t.field("edit");
    let out = t.send(&format!("!change 0 {field} value=right entered"));
    has_all(&out, &[r#"key=edge.side value='"right"'"#]);
}

#[test]
fn searching() {
    let mut t = Test::new();
    t.send("!input 0 find-0 value=left");
    let out = t.range();
    has_all(&out, &["content=side", "content=\"dock › edge\""]);
    let list = t.0.list_id();
    let out = t.send(&format!("!open 0 {list} index=0 seat=c:s"));
    has_all(&out, &["+text-field find-1", ".focus rows-"]);
    assert_eq!(t.0.selected, key(&["edge", "side"]));
    assert!(t.0.at().is_some());

    // The next ones, and then the first again
    t.send("!input 0 find-1 value=dock");
    let mut found = Vec::new();
    for _ in 0..t.0.hits.len() + 1 {
        t.key("key=F3");
        found.push(t.0.selected.clone().unwrap());
    }
    assert!(found.len() > 2 && found[0] != found[1]);
    assert_eq!(found.first(), found.last());
    t.key("key=F3 mod-shift");
    assert_eq!(t.0.selected.as_ref(), found.iter().nth_back(1));
}

#[test]
fn copying_and_files() {
    let mut t = Test::new();
    t.select("edge");
    let out = t.key("key=c mod-ctrl mod-shift");
    has_all(&out, &["+clipboard copied-"]);
    let id = t.0.copied.as_ref().unwrap().id.clone();
    let out = t.send(&format!("?paste 0 {id} type=\"text/plain\""));
    has_all(&out, &["byo-settings write dock edge -toml"]);
    let out = t.send("+clipboard x:c seat=c:s types=text/plain");
    has_all(&out, &["-clipboard copied-"]);

    let out = t.send("+opener apps:opener !activate 0 menu-file");
    has_all(&out, &["?open", "apps:opener paths=\"/s/dock.toml\""]);
    let out = t.answer(&out, "?open", "dock", "error=no-app");
    has_all(&out, &["No app is installed"]);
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
    has_all(&out, &["couldn’t be imported"]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn menus_make_sense() {
    let app = Test::empty().0;
    let all = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
    let all: Vec<_> = all.chain(&draw::NEW).filter(|i| i.0 != "-").collect();
    for (i, (name, _, keys)) in all.iter().enumerate() {
        let others = &all[i + 1..];
        assert!(others.iter().all(|o| o.0 != *name), "{name}");
        let is_free = keys.is_empty() || others.iter().all(|o| o.2 != *keys);
        assert!(is_free, "{keys}");
    }
    // Without the daemon, nothing can be changed.
    assert!(!app.can("new-text") && !app.can("change") && !app.can("rename"));
}
