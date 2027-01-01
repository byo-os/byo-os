use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    messages: mpsc::Receiver<Message>,
}

const SYMBOLS: &str = r"arrow.left\t\t0\ndoc.on.doc\t\t0\nstar\t\t0";
const THEME: &str = r"edit-copy\tactions\t0 1\ngo-previous\tactions\t1";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, messages) = mpsc::channel();
        let mut app = App::new(out, sender);
        app.open();
        let take = Box::new(take);
        Self {
            app,
            take,
            messages,
        }
    }

    /// With some icons, and as large as it is at first
    fn with_icons() -> Self {
        let mut t = Self::new();
        t.send("!resize 0 body width=1080 height=700");
        let out = t.send("+icons icons:all version=1 theme=Nudge");
        t.answer(&out, "set=sf", &format!("themes=Nudge text=\"{SYMBOLS}\""));
        t.answer(&out, "set=md", r#"themes="" text="""#);
        t.answer(&out, "set=fluent", r#"themes="" text="""#);
        let theme = format!("themes=\"Nudge\\nAdwaita\" text=\"{THEME}\"");
        t.answer(&out, "set=fd", &theme);
        t.answer(
            &out,
            "set=mime",
            r#"themes=Nudge text="image/png\timage\t0""#,
        );
        t.answer(&out, "set=app", r#"themes="" text="gimp\t\t""#);
        t.send("!range 0 rows first=0 last=40 !range 0 grid first=0 last=90");
        t
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        assert!(self.app.message(Message::Commands(commands)), "{text}");
        (self.take)()
    }

    /// Answer the request in `out` that has `part` in it.
    #[track_caller]
    fn answer(&mut self, out: &str, part: &str, answer: &str) -> String {
        let asked = out.lines().find(|l| l.starts_with('?') && l.contains(part));
        let mut words = asked.expect(out).split(' ');
        let kind = words.next().unwrap().trim_start_matches('?').to_owned();
        let seq = words.next().unwrap().to_owned();
        self.send(&format!(".{kind} {seq} {answer}"))
    }

    fn shown(&self) -> Vec<String> {
        let shown = self.app.shown.iter();
        let shown = shown.filter_map(|at| self.app.catalog.get(*at));
        shown.map(Icon::full).collect()
    }

    /// Choose a line at the side by what it says.
    fn row(&mut self, label: &str) -> String {
        let mut rows = self.app.catalog.rows().iter();
        let at = rows.position(|r| r.label == label).expect(label);
        self.send(&format!("!select 0 rows selected={at}"))
    }

    fn select(&mut self, full: &str) -> String {
        let at = self.shown().iter().position(|n| n == full).expect(full);
        self.send(&format!("!select 0 grid selected={at}"))
    }
}

#[track_caller]
fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part} isn't in {out}");
    }
}

#[test]
fn icons_are_shown_in_groups() {
    let mut t = Test::with_icons();
    assert_eq!(t.shown(), ["sf:arrow.left", "sf:doc.on.doc", "sf:star"]);
    let out = t.row("All Icons");
    assert_eq!(t.shown().len(), 7);
    has_all(&out, &["name=fd:edit-copy", "name=app:gimp", "count=7"]);
    t.row("Not in Nudge");
    assert_eq!(t.shown(), ["fd:go-previous"]);
    let out = t.select("fd:go-previous");
    has_all(&out, &["?icon ", "name=fd:go-previous", "Not in “Nudge”"]);
    let about = "name=fd:go-previous file=/i/Adwaita/48x48/actions/go-previous.png \
                 found=go-previous theme=Adwaita \
                 files=\"48 Adwaita\\t/i/Adwaita/48x48/actions/go-previous.png\"";
    let out = t.answer(&out, "?icon", about);
    has_all(&out, &["/i/Adwaita/48x48", "content=48", "+button do-show"]);
}

#[test]
fn searching_and_going_elsewhere() {
    let mut t = Test::with_icons();
    t.row("All Icons");
    let out = t.send("!input 0 find-0 value=copy");
    assert_eq!(t.shown()[0], "fd:edit-copy");
    has_all(&out, &[".reveal grid index=0"]);
    t.select("fd:edit-copy");
    t.send("!input 1 find-0 value=edit");
    let at = t.app.icon().map(|i| t.app.catalog.equivalents(i)).unwrap();
    let at = at.iter().position(|(n, _)| n == "sf:doc.on.doc").unwrap();
    t.row("Icon Theme");
    let out = t.send(&format!("!press 0 to-{at}"));
    assert_eq!(t.app.chosen.as_deref(), Some("sf:doc.on.doc"));
    has_all(&out, &["+text-field find-1", ".select grid selected=1"]);
    assert_eq!(t.shown().len(), 3, "all symbols");

    let out = t.send("!input 2 find-1 value=nonsense");
    has_all(&out, &["No results", "-grid-view grid"]);
    let out = t.send("!keydown 0 body key=Escape");
    has_all(&out, &["+grid-view grid", "+text-field find-2"]);
}

#[test]
fn copying() {
    let mut t = Test::with_icons();
    t.select("sf:doc.on.doc");
    let out = t.send("!keydown 0 body key=c mod-meta seat=c:s");
    has_all(&out, &["+clipboard copied-", "seat=c:s", "label=Copied"]);
    let id = t.app.copied.as_ref().unwrap().id.clone();
    let out = t.send(&format!("?paste 0 {id} type=text/plain"));
    has_all(&out, &[".paste 0 type=", "text=sf:doc.on.doc"]);

    let out = t.send("!keydown 1 body key=C mod-meta mod-shift seat=c:s");
    assert!(out.contains(&format!("-clipboard {id}")), "{out}");
    let Some(Content::Text(line)) = t.app.copied.as_ref().map(|c| &c.content) else {
        panic!("it is a text");
    };
    assert_eq!(
        line,
        "+icon doc-on-doc name=\"sf:doc.on.doc fd:edit-copy\" size=22"
    );
    assert!(parse(line).is_ok());

    let out = t.send("!keydown 2 body key=c code=KeyC mod-meta mod-alt seat=c:s");
    has_all(&out, &["?picture ", "size=128"]);
    let out = t.answer(&out, "?picture", "type=image/png data=\"iVBORw0KGgo=\"");
    has_all(&out, &["types=image/png", "name=doc.on.doc.png"]);
    let id = t.app.copied.as_ref().unwrap().id.clone();
    let out = t.send(&format!(
        "?paste 1 {id} type=image/* ?paste 2 {id} type=text/plain"
    ));
    has_all(
        &out,
        &["data=\"iVBORw0KGgo=\"", ".paste 2 error=no-such-type"],
    );
    let out = t.send("+clipboard other:c seat=c:s types=text/plain");
    assert!(out.contains(&format!("-clipboard {id}")), "{out}");
}

#[test]
fn saving_a_picture() {
    let mut t = Test::with_icons();
    t.select("sf:star");
    t.send("!change 0 picture-size value=512 !change 1 picture-accent checked=true");
    let out = t.send("!press 0 do-save");
    has_all(&out, &["+file-dialog save", "name=star.png"]);
    let path = std::env::temp_dir().join(format!("byo-icon-{}.png", std::process::id()));
    let out = t.send(&format!("!select 0 save paths=\"{}\"", path.display()));
    has_all(&out, &["-file-dialog save", "name=sf:star size=512 accent"]);
    t.answer(&out, "?picture", "type=image/png data=\"iVBORw0KGgo=\"");
    assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
    std::fs::remove_file(path).unwrap();
    let out = t.send("!press 1 tb-share seat=c:s");
    has_all(&out, &["name=sf:star size=512 accent"]);
    let out = t.answer(&out, "?picture", "type=image/png data=\"iVBORw0KGgo=\"");
    has_all(
        &out,
        &[
            "+share share parent=w paths=",
            "name=star.png type=image/png seat=c:s",
        ],
    );
    has_all(&t.send("!done 0 share"), &["-share share"]);
}

#[test]
fn there_is_space_for_some_of_it() {
    let mut t = Test::with_icons();
    let seen =
        |t: &Test| [Place::Side, Place::Grid, Place::Details].map(|place| t.app.is_seen(place));
    assert_eq!(seen(&t), [true; 3]);
    t.send("!press 0 tb-details");
    assert_eq!(seen(&t), [true, true, false]);
    t.send("!resize 1 body width=800 height=500");
    assert_eq!(seen(&t), [true, true, false]);
    t.select("sf:star");
    let at = t.app.at().unwrap();
    t.send(&format!("!open 0 grid index={at}"));
    assert_eq!(seen(&t), [true, false, true]);
    t.send("!resize 2 body width=400 height=500");
    assert_eq!(seen(&t), [false, false, true]);
    t.send("!press 1 tb-back");
    assert_eq!(seen(&t), [false, true, false]);
    t.send("!press 2 tb-back");
    assert_eq!(seen(&t), [true, false, false]);
    t.row("Icon Theme");
    assert_eq!(seen(&t), [false, true, false]);
}

#[test]
fn what_the_daemon_says_can_be_missing() {
    let mut t = Test::new();
    let out = t.send("!resize 0 body width=1080 height=700");
    assert!(!out.contains("+grid-view"));
    // One that knows no lists yet
    let out = t.send("+icons icons:all version=1 theme=Nudge");
    for set in [
        "set=sf",
        "set=md",
        "set=fluent",
        "set=fd",
        "set=mime",
        "set=app",
    ] {
        t.answer(&out, set, "error=unhandled");
    }
    assert_eq!(t.app.choice, Choice::all());
    // A list that can't be opened here is asked for in another way.
    let out = t.send("@icons icons:all version=2 theme=Other");
    let out = t.answer(&out, "set=sf", "count=1 themes=Nudge path=/none/of/this");
    has_all(&out, &["set=sf inline"]);
    let out = t.answer(&out, "set=sf", r#"themes=Nudge text="star\t\t0""#);
    has_all(&out, &["+grid-view grid"]);
    // An answer about what there was before means nothing.
    let old = t.send("@icons icons:all version=3");
    t.send("@icons icons:all version=4");
    t.answer(&old, "set=sf", "themes=\"\" text=\"\"");
    assert_eq!(t.shown(), ["sf:star"]);
}

#[test]
fn a_folder_with_pictures() {
    let root = std::env::temp_dir().join(format!("byo-icon-browser-app-{}", std::process::id()));
    std::fs::create_dir_all(root.join("small")).unwrap();
    for name in ["a.svg", "small/b.png"] {
        std::fs::write(root.join(name), "").unwrap();
    }
    let mut t = Test::with_icons();
    t.send(&format!("!open 0 main paths=\"{}\"", root.display()));
    let found = t.messages.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(t.app.message(found));
    let out = (t.take)();
    has_all(&out, &["+thumbnail i-0-pic", "label=small", "2 icons"]);
    let path = root.join("a.svg").to_string_lossy().into_owned();
    let out = t.select(&path);
    assert!(!out.contains("?icon"), "{out}");
    assert!(t.app.can("copy-name") && !t.app.can("copy-line") && !t.app.can("save"));
    assert_eq!(t.app.file(), Some(&*path));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ids() {
    assert_eq!(id_for("arrow.left"), "arrow-left");
    assert_eq!(id_for("1.circle"), "icon-1-circle");
    assert_eq!(id_for("image/svg+xml"), "image-svg-xml");
    assert_eq!(id_for("日本"), "icon");
}
