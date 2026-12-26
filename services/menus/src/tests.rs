use super::*;
use byo::parser::parse;

struct Test<F> {
    menus: Menus,
    take: F,
    now: Instant,
}

const DEFINED: &str = r#"
app-id = ["org.x.Notes"]
replace = true
app = [{ label = "Settings", action = "app.preferences" }]
[[menu]]
label = "File"
items = [
  { label = "New", shortcut = "Ctrl+N" },
  { label = "Save", action = "win.save", shortcut = "Ctrl+S" },
  { separator = true },
  { label = "Share", command = "share 'it'" },
  { label = "Other", action = "win.gone" },
]
"#;

fn start(name: &str) -> Test<impl Fn() -> String> {
    let folder = std::env::temp_dir().join(format!("byo-menus-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.toml"), DEFINED).unwrap();
    let (out, take) = byo_kit::out::test_out();
    let menus = Menus::new(out, vec![folder.clone()]);
    std::fs::remove_dir_all(folder).unwrap();
    Test {
        menus,
        take,
        now: Instant::now(),
    }
}

impl<F: Fn() -> String> Test<F> {
    fn send(&mut self, commands: &str) -> String {
        let commands = Input::Commands(parse(commands).unwrap());
        self.menus.update(commands, self.now);
        self.menus.draw();
        (self.take)()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn every_app_has_some() {
    let mut t = start("every");
    t.send(
        "+application apps:p name=Paint app-id=org.x.Paint {
            +action apps:p_new name=new label=\"New window\" }",
    );
    let out = t.send("+window-info w:1 window=p:main title=One app-id=org.x.Paint active");
    has(&out, "+menu app window=p:main standard=app label=Paint");
    has(&out, "+menu window window=p:main standard=window");
    assert!(
        !out.contains("+menu bar") && !out.contains("window-to-0"),
        "{out}"
    );
    let out = t.send("!activate 0 app-start-0");
    has(&out, "?launch 0 apps:p action=new");
    has(
        &t.send("!activate 1 window-min seat=c:s"),
        ".minimize p:main seat=c:s",
    );
    // Another window of it
    has(
        &t.send("!activate 1 window-tile-left-third seat=c:s"),
        ".tile p:main to=left-third seat=c:s",
    );
    let out = t.send("+window-info w:2 window=p:two title=Two app-id=org.x.Paint");
    assert!(!out.contains("+menu app "), "it is the same: {out}");
    has(&out, "+menu-item window-to-1 label=Two type=radio");
    let out = t.send("!activate 2 app-quit");
    has(&out, "?quit 1 apps:p");
    let out = t.send("+key-bindings s:k style=mac");
    has(&out, "label=\"Quit Paint\" shortcut=Super+Q");
    let out = t.send("@window-info w:1 ~active");
    has(&out, "-menu app");
}

#[test]
fn those_that_someone_has_written() {
    let mut t = start("defined");
    let window = "+window-info w:1 window=n:main title=N app-id=org.x.Notes active";
    let out = t.send(window);
    has(&out, "+menu bar window=n:main priority=1");
    has(&out, "+menu-item bar-0 label=File");
    has(&out, "+menu-item bar-0-1 label=Save shortcut=Ctrl+S");
    // Nobody can do that.
    has(&out, "+menu-item bar-0-4 label=Other disabled");
    has(&out, "+menu-item app-own-0 label=Settings disabled");

    // A shortcut comes once the menu is closed.
    let out = t.send("!activate 0 bar-0-0 seat=c:s");
    assert!(!out.contains("keydown"), "{out}");
    assert_eq!(t.menus.press(t.now), Some(t.now + PAUSE));
    assert_eq!(t.menus.press(t.now + PAUSE), None);
    let out = (t.take)();
    has(&out, "+keyboard keys-0 seat=c:s");
    has(&out, ".keydown keys-0 key=n code=KeyN mod-ctrl");
    has(&out, ".keyup keys-0 key=Control code=ControlLeft");

    let out = t.send("!activate 1 bar-0-3");
    has(
        &out,
        "?start 0 orchestrator:session command=\"sh -c 'share '\\\\''it'\\\\'''\"",
    );

    // Nobody knows what this one does, but there is a key.
    t.send("+app-actions d:a window=n:main names=app.quit");
    t.send("!activate 4 bar-0-1");
    assert_eq!(t.menus.pressed.len(), 1);
    t.menus.pressed.clear();
    let out = t.send("+app-actions d:a window=n:main names=app.quit disabled=win.save");
    has(&out, "label=Save shortcut=Ctrl+S disabled");

    // The app says what it can do.
    let out = t.send(
        "+app-actions d:a app-id=org.x.Notes names=\"app.preferences win.save app.quit\" checked=win.save",
    );
    has(&out, "label=Save shortcut=Ctrl+S checked");
    has(
        &t.send("!activate 2 bar-0-1"),
        "!activate-action 1 d:a name=win.save",
    );
    has(&t.send("!activate 3 app-quit"), "name=app.quit");
    // Dialogs have the same.
    let out = t.send("@window-info w:1 ~active +window-info w:2 window=n:d parent=n:main active");
    assert!(!out.contains("+menu"), "{out}");
}

#[test]
fn our_apps_have_a_window_about_them() {
    let mut t = start("about");
    let window = "+window-info w:1 window=v:main title=V app-id=org.byo.Viewer active";
    let viewer = "+application apps:byo-viewer name=Viewer app-id=org.byo.Viewer native";
    let out = t.send(&format!("{viewer} {window}"));
    assert!(!out.contains("app-about"), "nobody can show it: {out}");
    let out = t.send("+application apps:byo-licenses name=Licenses app-id=org.byo.Licenses native");
    has(&out, "+menu-item app-about label=\"About Viewer\"");
    let first = out.find("+menu-item").unwrap();
    assert!(out[first..].starts_with("+menu-item app-about "), "{out}");
    has(
        &t.send("!activate 0 app-about seat=c:s"),
        "?launch 0 apps:byo-licenses url=about:org.byo.Viewer seat=c:s",
    );

    // One that has such an action itself keeps it, and doesn't need another.
    let out = t.send(&format!(
        "{viewer} {{ +action apps:byo-viewer_about name=about label=\"About This Computer\" }}"
    ));
    has(&out, "label=\"About This Computer\"");
    assert!(!out.contains("app-about "), "{out}");

    // One that wasn't made for us
    let out = t.send(
        "+application apps:gimp name=GIMP app-id=gimp
            @window-info w:1 app-id=gimp",
    );
    has(&out, "label=GIMP");
    assert!(!out.contains("app-about "), "{out}");
}
