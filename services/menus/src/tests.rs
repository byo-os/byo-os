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
    has(&out, "+menu-item window-to-0 label=One type=radio checked");
    // It wasn't made for us, so it has its own Edit, or none.
    assert!(
        !out.contains("+menu bar") && !out.contains("+menu edit"),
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
    // So do those of dialogs, such as one for choosing a file.
    let out = t.send("@window-info w:2 ~active +window-info w:3 window=files:d parent=n:d active");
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

const APP: &str = "+application apps:x name=X app-id=org.byo.X native
    +window-info w:1 window=app-x:main title=One app-id=org.byo.X active";

/// The line of an item
#[track_caller]
fn item<'a>(out: &'a str, id: &str) -> &'a str {
    let start = format!("+menu-item {id}");
    let mut lines = out.lines().map(str::trim);
    let found = lines.find(|l| l.strip_prefix(&*start).is_some_and(|r| r.starts_with(' ')));
    found.unwrap_or_else(|| panic!("no {id} in {out}"))
}

#[test]
fn edit_is_for_what_has_the_focus() {
    let mut t = start("edit");
    let out = t.send(&format!("{APP} +characters characters:characters"));
    has(
        &out,
        "+menu edit window=app-x:main standard=edit label=Edit",
    );
    // Nobody can do any of it.
    has(item(&out, "edit-paste"), "shortcut=Ctrl+V disabled");
    assert!(!out.contains("edit-find "), "{out}");
    let field = "for=app-x:name names='copy paste' disabled='undo cut' seat=c:s";
    let out = t.send(&format!("+app-actions text:actions0 {field}"));
    assert!(!item(&out, "edit-paste").contains("disabled"), "{out}");
    has(item(&out, "edit-cut"), "disabled");
    has(
        &t.send("!activate 0 edit-paste seat=c:s"),
        "!activate-action 0 text:actions0 name=paste seat=c:s",
    );
    // That is what someone else has copied.
    let out = t.send("!activate 1 edit-paste seat=c:other");
    assert!(!out.contains("activate-action"), "{out}");
    let out = t.send("!activate 2 edit-characters seat=c:s");
    has(&out, ".pick characters:characters seat=c:s");

    // The field of a palette in front of it
    let out = t.send("+app-actions text:actions1 for=commands:query names=cut seat=c:s over");
    assert!(!out.contains("+menu"), "{out}");
    // Another app can't have what someone chooses.
    let out = t.send("+app-actions app-y:a for=app-x:name names=cut seat=c:s");
    assert!(!out.contains("+menu"), "{out}");
    // Neither can a window that isn't active.
    let out = t.send(
        "+window-info w:2 window=app-y:main title=Y app-id=org.byo.Y
            +app-actions text:actions2 for=app-y:name names=cut seat=c:s",
    );
    assert!(!out.contains("+menu"), "{out}");
}

#[test]
fn apps_add_to_edit() {
    let mut t = start("add");
    let bar = "+menu app-x:bar window=main {
        +menu-item app-x:file label=File
        +menu-item app-x:edit label=Edit standard=edit {
            +menu-item app-x:undo label=\"Undo moving\" shortcut=Ctrl+Z standard=undo
            +menu-item app-x:copy label=\"Copy color\" standard=copy disabled
            +menu-item app-x:find label=Find shortcut=Ctrl+F standard=find
            +menu-item app-x:mix label=Mix
        }
    }";
    let out = t.send(&format!("{APP} {bar}"));
    has(
        item(&out, "edit-undo"),
        "label=\"Undo moving\" shortcut=Ctrl+Z",
    );
    has(item(&out, "edit-copy"), "label=\"Copy color\" disabled");
    has(item(&out, "edit-find"), "label=Find shortcut=Ctrl+F");
    has(&out, "+menu-item edit-more type=items from=app-x:edit");
    has(
        &t.send("!activate 0 edit-undo seat=c:s"),
        "!activate 0 app-x:undo seat=c:s",
    );
    // The field has more to undo than the app.
    let out = t.send("+app-actions text:a for=app-x:f names=undo disabled=copy seat=c:s");
    has(item(&out, "edit-undo"), "label=Undo shortcut=Ctrl+Z");
    has(item(&out, "edit-copy"), "disabled");
    // An app that draws by itself says it for its window.
    let out = t.send("-app-actions text:a +app-actions app-x:a window=main names=paste");
    assert!(!item(&out, "edit-paste").contains("disabled"), "{out}");
    let out = t.send("!activate 1 edit-paste seat=c:s");
    has(&out, "app-x:a name=paste seat=c:s");

    // One that has an Edit without all this keeps it.
    let out = t.send("@menu-item app-x:edit ~standard");
    has(&out, "-menu edit");
}

#[test]
fn windows_of_a_phone_have_one_place() {
    let mut t = start("phone");
    let out = t.send(&format!("{APP} +appearance s:look"));
    has(&out, "+menu-item window-max ");
    let out = t.send("@appearance s:look device=phone");
    has(&out, "+menu-item window-close ");
    assert!(!out.contains("+menu-item window-max"), "{out}");
}

#[test]
fn windows_go_from_a_phone_to_its_monitor_and_back() {
    let mut t = start("docked");
    let out = t.send(&format!(
        "{APP} +appearance s:look
         +screen c:big name=Monitor main +screen c:phone name=Phone device=phone
         +space w:s1 number=1 name=\"Desktop 1\" screen=c:big shown
         +space w:s2 number=2 name=Phone screen=c:phone shown
         @window-info w:1 screen=c:phone device=phone space=2"
    ));
    has(&out, "+menu-item window-close ");
    assert!(!out.contains("+menu-item window-max"), "{out}");
    assert!(!out.contains("window-space"), "{out}");
    assert!(!out.contains("window-screen-phone"), "{out}");
    has(item(&out, "window-screen-big"), "label=\"Move to Monitor\"");
    let out = t.send("!activate 0 window-screen-big seat=c:s");
    has(&out, ".to-screen app-x:main to=c:big seat=c:s");
    // Now it is on the monitor.
    let out = t.send("@window-info w:1 screen=c:big ~device space=1");
    has(&out, "+menu-item window-max ");
    has(item(&out, "window-screen-phone"), "label=\"Move to Phone\"");
    assert!(!out.contains("window-screen-big"), "{out}");
    has(item(&out, "window-space-1"), "checked");
    assert!(!out.contains("window-space-2"), "{out}");
}

#[test]
fn window_knows_spaces_and_tabs() {
    let mut t = start("window");
    let out = t.send(&format!(
        "{APP}
        @window-info w:1 space=1 order=20 mode=left
        +window-info w:2 window=app-x:two title=Two app-id=org.byo.X space=2 order=30
        +window-info w:3 window=app-x:three title=Three app-id=org.byo.X space=1 order=10
        +window-info w:4 window=app-x:four title=Four app-id=org.byo.X space=1 minimized
        +space w:s2 number=2 name=\"Desktop 2\" order=1
        +space w:s1 number=1 name=\"Desktop 1\" order=0 current
        +space w:s3 number=3 name=Full order=2 window=app-z:main"
    ));
    has(item(&out, "window-to-0"), "label=One type=radio checked");
    has(item(&out, "window-to-1"), "label=\"Two (Desktop 2)\"");
    has(item(&out, "window-to-3"), "label=\"Four (minimized)\"");
    has(item(&out, "window-space-1"), "checked");
    assert!(!out.contains("window-space-3"), "{out}");
    assert!(!item(&out, "window-restore").contains("disabled"), "{out}");
    let out = t.send("!activate 0 window-front seat=c:s");
    let sent = [".activate app-x:three", ".activate app-x:main"].map(|m| out.find(m).unwrap());
    assert!(sent[0] < sent[1], "{out}");
    assert!(
        !out.contains("app-x:two") && !out.contains("app-x:four"),
        "{out}"
    );
    let out = t.send("!activate 1 window-space-2 seat=c:s");
    has(&out, ".to-space app-x:main to=2 seat=c:s");
    assert!(!out.contains("window-screen"), "{out}");
    let out = t.send(
        "+screen c:dp-1 name=Left main +screen c:dp-2 name=Right
         @window-info w:1 screen=c:dp-1",
    );
    has(item(&out, "window-screen-dp-2"), "label=\"Move to Right\"");
    assert!(!out.contains("window-screen-dp-1"), "{out}");
    let out = t.send("!activate 3 window-screen-dp-2 seat=c:s");
    has(&out, ".to-screen app-x:main to=c:dp-2 seat=c:s");
    t.send("@window-info w:1 ~screen -screen c:dp-1 -screen c:dp-2");
    has(&t.send("!activate 2 window-fill"), ".maximize app-x:main");

    // There are several windows, so the tabs have to say where they are.
    let tabs = "+app-actions controls:t for=app-x:tabs names='next-tab detach-tab'";
    let out = t.send(tabs);
    assert!(!out.contains("next-tab"), "{out}");
    let out = t.send(&format!("{tabs} disabled=merge-windows window=app-x:main"));
    has(item(&out, "window-next-tab"), "shortcut=Control+Tab");
    has(item(&out, "window-merge-windows"), "disabled");
    has(
        &t.send("!activate 3 window-detach-tab seat=c:s"),
        "!activate-action 0 controls:t name=detach-tab seat=c:s",
    );
}

#[test]
fn settings_of_ours() {
    let mut t = start("settings");
    let action = "+action apps:p_s name=settings label=\"Settings…\"";
    let window = "+window-info w:1 window=p:main title=One app-id=org.byo.Paint active";
    let out = t.send(&format!(
        "+application apps:p name=Paint app-id=org.byo.Paint native {{ {action} }} {window}"
    ));
    has(
        &out,
        "+menu-item app-start-0 label=Settings… shortcut=\"Ctrl+,\" standard=settings",
    );

    // Others may have another key for that.
    let mut t = start("settings-of-others");
    let out = t.send(&format!(
        "+application apps:p name=Paint app-id=org.byo.Paint {{ {action} }} {window}"
    ));
    has(
        &out,
        "+menu-item app-start-0 label=Settings… standard=settings",
    );
    assert!(!out.contains("shortcut=\"Ctrl+,\""), "{out}");
}

#[test]
fn the_desktop_has_some() {
    let mut t = start("desktop");
    t.send(
        "+space w:s number=1 name=One current
        +menu desktop:bar window=all desktop { +menu-item desktop:go label=Go }
        +window-info w:1 window=p:main title=One app-id=org.x.Paint space=1 active
        +app-actions files:a for=desktop:files names=paste seat=c:s",
    );
    let out = t.send("@window-info w:1 ~active");
    has(&out, "-menu app");
    has(
        &out,
        "+menu edit window=desktop:all standard=edit label=Edit",
    );
    has(&out, "+menu window window=desktop:all standard=window");
    has(&out, "+menu-item window-to-0 label=One type=radio\n");
    let out = t.send("!activate 0 edit-paste seat=c:s");
    has(&out, "!activate-action 0 files:a name=paste");
    let out = t.send("!activate 1 window-to-0 seat=c:s");
    has(&out, ".activate p:main");
}

#[test]
fn our_apps_have_help() {
    let mut t = start("help");
    let out = t.send(APP);
    assert!(!out.contains("+menu help"), "nobody can show it: {out}");
    let out = t.send("+application apps:byo-help name=Help app-id=org.byo.Help native");
    has(
        &out,
        "+menu help window=app-x:main standard=help label=Help",
    );
    has(&out, "+menu-item help-app label=\"X Help\"");
    has(
        &t.send("!activate 0 help-app seat=c:s"),
        "?launch 0 apps:byo-help url=help:org.byo.X seat=c:s",
    );
    // What the app has there itself
    let bar = "+menu app-x:bar window=main {
        +menu-item app-x:help label=Help standard=help { +menu-item app-x:how label=Rules } }";
    let out = t.send(bar);
    has(&out, "+menu-item help-more type=items from=app-x:help");
    // One that knows nothing about this keeps its own.
    let out = t.send("@menu-item app-x:help ~standard");
    has(&out, "-menu help");
}

#[test]
fn names_of_programs_without_an_app() {
    assert_eq!(crate::words("TaskManager"), "Task Manager");
    assert_eq!(crate::words("speech"), "Speech");
    let mut t = start("services");
    let out = t.send("+window-info w:1 window=s:setup title=Speech app-id=byo-speech active");
    has(&out, "label=Speech");
}

#[test]
fn windows_of_the_platform_go_where_it_wants() {
    let mut t = start("alone");
    t.send("+native-widgets c:w types='button window'");
    let out = t.send("+window-info w:1 window=p:main title=One app-id=org.x.Paint active");
    has(&out, "label=\"Quit Paint\" shortcut=Ctrl+Q");
    has(&out, "+menu-item window-min label=Minimize");
    has(
        &out,
        "+menu-item window-full label=\"Full Screen\" type=checkbox shortcut=F11",
    );
    for id in ["app-hide", "window-fill", "window-tile", "window-space"] {
        assert!(!out.contains(id), "{id} in {out}");
    }
}
