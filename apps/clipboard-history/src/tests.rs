use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>);

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.clock = 1000;
        app.open();
        let mut t = Self(app, Box::new(take));
        t.send("!resize 0 body width=840 height=540");
        t.send("!range 0 list first=0 last=20");
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            assert!(self.0.command(command));
        }
        (self.1)()
    }

    /// Send something, and answer the request of that kind that comes then.
    fn answer(&mut self, text: &str, kind: &str, answer: &str) -> (String, String) {
        let asked = self.send(text);
        let start = format!("?{kind} ");
        let seq = asked.split(&start).nth(1).expect(&asked);
        let seq = seq.split(' ').next().unwrap().to_owned();
        let out = self.send(&format!(".{kind} {seq} {answer}"));
        (asked, out)
    }

    fn filled() -> Self {
        let mut t = Self::new();
        let rows = [
            Row {
                id: 4,
                title: "bold".into(),
                app: "Notes".into(),
                time: 880,
                is_pinned: true,
                is_rich: true,
                ..Row::default()
            },
            Row {
                id: 7,
                kind: Kind::Picture,
                title: "Picture, 2 × 1".into(),
                time: 990,
                ..Row::default()
            },
        ];
        let mut answer = Vec::new();
        byo::emitter::write_props(&mut answer, &Row::write_all(&rows)[..]).unwrap();
        let answer = String::from_utf8(answer).unwrap();
        let history = "+clipboard-history clipboard:history version=3 count=2";
        let (asked, out) = t.answer(history, "entries", &answer);
        has(&asked, "clipboard:history");
        has(&out, "@list-view list count=2");
        has(&out, "content=\"Notes · 2 minutes ago\"");
        t
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn looking_and_copying() {
    let mut t = Test::filled();
    let (asked, out) = t.answer(
        "!select 0 list selected=0",
        "entry",
        "id=4 text=\"bold\\nb\"",
    );
    has(&asked, "id=4");
    has(&asked, "With styles");
    has(&out, "content=\"bold\\nb\"");
    let out = t.send("!press 0 do-copy seat=c:s");
    has(&out, ".copy clipboard:history id=4 seat=c:s");
    lacks(&out, "plain");
    let out = t.send("!keydown 0 body key=C mod-ctrl mod-shift target=list seat=c:s");
    has(&out, "id=4 seat=c:s plain");
    has(
        &t.send("!press 1 do-pin"),
        ".pin clipboard:history id=4 off",
    );
    has(
        &t.send("!keydown 1 body key=Delete target=list"),
        ".remove clipboard:history id=4",
    );
    // It is about the text in the field.
    let out = t.send("!keydown 2 body key=c mod-ctrl target=x:f");
    has(&out, "handled=false");
    // The next one is chosen when it is gone.
    let rest = "count=1 ids=7 kinds=picture titles=P apps=\"\" icons=\"\" times=990 sizes=1";
    let change = "+clipboard-history clipboard:history version=4 count=1";
    let (_, out) = t.answer(change, "entries", rest);
    has(&out, "?entry");
    assert_eq!(t.0.chosen, Some(7));
}

#[test]
fn pictures() {
    let mut t = Test::filled();
    let picture = icons::Picture {
        width: 2,
        height: 1,
        rgba: vec![255; 8],
    };
    let data = byo_kit::out::base64(&picture.to_png().unwrap());
    let answer = format!("id=7 text=\"\" width=2 height=1 picture=\"{data}\"");
    let (_, out) = t.answer("!select 0 list selected=1", "entry", &answer);
    has(&out, "a=t,i=1");
    has(&out, "width=2 height=1");
    has(&out, "2 × 1");
    // It is deleted if nobody sees it.
    has(&t.send("!select 1 list selected=\"\""), "a=d,d=I,i=1");
}

#[test]
fn finding() {
    let mut t = Test::filled();
    has(&t.send("!input 0 find value=\"a b\""), "text=\"a b\"");
    let (asked, out) = t.answer("!change 0 kind value=link", "entries", "count=0 ids=\"\"");
    has(&asked, "kind=link");
    has(&out, "fits this");
    has(
        &t.send("-clipboard-history clipboard:history"),
        "byo-clipboard doesn’t run",
    );
}

#[test]
fn settings_and_questions() {
    let mut t = Test::filled();
    t.send("!change 0 preference-count value=300 type=number");
    let out = t.send("!action 0 main name=settings");
    has(&out, "title=\"Clipboard Settings\"");
    has(&out, "300=300");
    let out = t.send("!change 1 preference-in-save checked=true");
    has(&out, ".set preference-save value=true");
    assert!(t.0.settings.is_saved);
    has(
        &t.send("!change 2 preference-in-days value=0"),
        ".set preference-days value=0",
    );
    has(
        &t.send("!keydown 0 preferences-body key=Escape"),
        "-app-window preferences",
    );
    has(&t.send("!activate 0 menu-pause"), ".set paused value=true");
    assert!(t.0.settings.is_paused);
    let out = t.send("!activate 0 menu-clear-all");
    has(&out, "can’t be undone");
    has(
        &t.send("!press 0 sure button=clear"),
        ".clear clipboard:history all",
    );
}

#[test]
fn sharing() {
    let mut t = Test::filled();
    let file = std::env::temp_dir().join(format!("byo-shared-clip-{}", std::process::id()));
    std::fs::write(&file, "bold\nb").unwrap();
    let whole = |kind: &str| format!("type={kind} path=\"{}\"", file.display());
    lacks(&t.send("!press 0 do-share"), "?entry");
    t.send("!select 0 list selected=0");
    let out = t.send("!pointerdown 0 list-box button=2 target=item-0 client-x=5 client-y=6");
    has(&out, "+popup popup x=5 y=6");
    has(&out, "+menu-item pop-share label=Share…");
    let (asked, out) = t.answer(
        "!activate 0 pop-share seat=c:s",
        "entry",
        &whole("text/plain"),
    );
    has(&asked, "id=4 whole");
    has(&out, "+share share parent=w text=\"bold\\nb\" seat=c:s");
    has(&t.send("!done 0 share"), "-share share");
    t.send("!select 1 list selected=1");
    let (_, out) = t.answer("!press 1 do-share", "entry", &whole("image/jpeg"));
    has(&out, "name=Picture.jpg type=image/jpeg");
    std::fs::remove_file(&file).unwrap();
}
