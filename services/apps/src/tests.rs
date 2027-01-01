use std::io::Write;
use std::path::Path;

use byo::parser::parse;

use super::*;

fn app(id: &str, content: &str) -> Option<App> {
    let content = format!("[Desktop Entry]\nType=Application\n{content}");
    let languages = ["pt_BR".to_owned(), "pt".to_owned()];
    App::parse(id, Path::new("/x.desktop"), &content, &languages, &DESKTOPS)
}

fn commands(exec: &str, items: &[&str]) -> Vec<Vec<String>> {
    let app = app("a", &format!("Name=A b\nIcon=i\nExec={exec}")).unwrap();
    let items: Vec<String> = items.iter().map(|i| (*i).to_owned()).collect();
    app.commands(None, &items).unwrap()
}

#[test]
fn files_of_apps() {
    let app = app(
        "org.a.B",
        "Name=Files\nName[pt]=Arquivos\nExec=b %U\nKeywords=x;y;\nMimeType=text/plain;a/b;\n\
         Actions=new;gone;\nNoDisplay=true\n# Name=No\n\
         [Desktop Action new]\nName=New window\nExec=b --new\n[Other]\nName=No",
    );
    let app = app.unwrap();
    assert_eq!(
        (app.name.as_str(), app.keywords.as_str()),
        ("Arquivos", "x y")
    );
    assert_eq!(app.types, ["text/plain", "a/b"]);
    assert!(app.is_hidden && !app.needs_terminal);
    assert_eq!(app.actions.len(), 1);
    assert_eq!(app.commands(Some("new"), &[]).unwrap(), [["b", "--new"]]);
    assert_eq!(app.commands(Some("gone"), &[]), None);
}

#[test]
fn some_are_not_for_us() {
    assert!(app("a", "Exec=a\nOnlyShowIn=GNOME;BYO;").is_some());
    assert!(app("a", "Exec=a\nOnlyShowIn=GNOME;").is_none());
    assert!(app("a", "Exec=a\nNotShowIn=BYO").is_none());
    assert!(app("a", "Exec=a\nHidden=true").is_none());
    assert!(app("a", "Exec=a\nTryExec=/no/such/program").is_none());
    assert!(app("a", "Name=a").is_none());
}

#[test]
fn commands_with_files() {
    assert_eq!(commands("a --x %f -y", &[]), [["a", "--x", "-y"]]);
    assert_eq!(
        commands("a %f", &["/x y", "/z"]),
        [["a", "/x y"], ["a", "/z"]]
    );
    assert_eq!(
        commands("a %F", &["/x", "file:///y%20z"]),
        [["a", "/x", "/y z"]]
    );
    assert_eq!(
        commands("a %U", &["/ç d", "http://x/?a=%20"]),
        [["a", "file:///%C3%A7%20d", "http://x/?a=%20"]]
    );
    assert_eq!(
        commands("a %i %c 100%%", &[]),
        [["a", "--icon", "i", "A b", "100%"]]
    );
    assert_eq!(
        commands(r#"sh -c "a \\"b c\\"""#, &[]),
        [["sh", "-c", "a \"b c\""]]
    );
}

#[test]
fn the_best_app_for_something() {
    let folder = std::env::temp_dir().join(format!("byo-apps-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = |name: &str, content: &str| {
        std::fs::write(folder.join(name), content).unwrap();
        folder.join(name)
    };
    let own = file(
        "own",
        "[Default Applications]\na/b=c.desktop;\n[Removed Associations]\na/b=b.desktop\n",
    );
    let shared = file(
        "shared",
        "[Default Applications]\na/b=b.desktop\n[Added Associations]\na/b=d.desktop\n",
    );
    let defaults = Defaults::read(&[own, folder.join("gone"), shared]);
    std::fs::remove_dir_all(&folder).unwrap();
    let apps = ["a", "b", "c", "d", "e"].map(|id| {
        let kind = if id == "e" { "general/x" } else { "a/b" };
        app(id, &format!("Exec=x\nMimeType={kind}")).unwrap()
    });
    let kinds = ["a/b".to_owned(), "general/x".to_owned()];
    let found: Vec<_> = defaults
        .apps(&kinds, &apps)
        .iter()
        .map(|a| a.id.clone())
        .collect();
    assert_eq!(found, ["c", "d", "a", "e"]);
}

/// Whatever more than one of our apps can open has one that does it, and not the first one of the alphabet.
#[test]
fn our_apps_agree_on_what_opens_what() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    let mut apps = Vec::new();
    for one in std::fs::read_dir(folder).unwrap().flatten() {
        for file in std::fs::read_dir(one.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "desktop") {
                let id = path.file_stem().unwrap().to_string_lossy().into_owned();
                let content = std::fs::read_to_string(&path).unwrap();
                let line = |l: &&str| l.starts_with("MimeType=") || l.starts_with("Exec=");
                let lines: Vec<&str> = content.lines().filter(line).collect();
                apps.extend(app(&id, &lines.join("\n")));
            }
        }
    }
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    let defaults = Defaults::read(&[]);
    let first = |kind: &str| {
        let found = defaults.apps(&[kind.to_owned()], &apps);
        found.first().map(|a| a.id.clone()).unwrap_or_default()
    };
    assert_eq!(first(FOLDER), "byo-explorer");
    assert_eq!(first("image/png"), "byo-viewer");
    assert_eq!(first("video/mp4"), "byo-player");
    let kinds = apps.iter().flat_map(|a| a.types.iter());
    for kind in kinds {
        let can = apps.iter().filter(|a| a.types.contains(kind)).count();
        let list = include_str!("mimeapps.list");
        let is_said = list.lines().any(|l| l.starts_with(&format!("{kind}=")));
        assert!(can < 2 || is_said, "{kind} needs a line in mimeapps.list");
    }
}

#[test]
fn new_defaults() {
    use defaults::with_default as with;
    assert_eq!(
        with("", "a/b", "x"),
        "[Default Applications]\na/b=x.desktop\n"
    );
    let old = "[Added Associations]\na/b=y\n[Default Applications]\nc/d=z\na/b=y\n[E]\n";
    assert_eq!(
        with(old, "a/b", "x"),
        old.replacen("\na/b=y\n[E", "\na/b=x.desktop\n[E", 1)
    );
}

#[test]
fn what_something_is() {
    assert_eq!(kinds_of("https://a.b/c.png"), ["x-scheme-handler/https"]);
    assert_eq!(kinds_of("mailto:a@b"), ["x-scheme-handler/mailto"]);
    assert_eq!(kinds_of("/tmp"), [FOLDER]);
    assert_eq!(kinds_of("file:///tmp"), [FOLDER]);
    let kinds = kinds_of("/no/such/file.rs");
    assert!(kinds.contains(&"text/plain".to_owned()), "{kinds:?}");
}

#[derive(Clone, Default)]
struct Written(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Written {
    fn take(&self) -> String {
        String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
    }
}

#[test]
fn starting_apps() {
    let written = Written::default();
    let mut apps = Apps::new(SharedOut::new(written.clone()));
    let b = app("org.a.B", "Name=B\nExec=b %f\nMimeType=x-scheme-handler/x\nIcon=/no\nX-BYO-Icon-Background=#112233\nActions=n\n[Desktop Action n]\nExec=b -n").unwrap();
    let found = BTreeMap::from([(object_id(&b.id), b)]);
    apps.show(found.clone());
    let out = written.take();
    assert!(out.contains("+application org_a_B name=B"), "{out}");
    assert!(out.contains("+action org_a_B_n"), "{out}");
    assert!(out.contains("icon=app:org_a_B"), "{out}");
    // Only `byo-icons` gets that.
    let own = "+app-icon app-icon-org_a_B for=org_a_B name=\"/no\" background=\"#112233\"";
    assert!(out.contains(own), "{out}");
    // Nothing has changed.
    apps.show(found);
    assert!(!written.take().contains("application"));

    let mut send = |payload: &str| {
        apps.commands(parse(payload).unwrap(), Instant::now());
        written.take()
    };
    let out = send("?launch 4 org_a_B paths=\"/x\n/y z\"");
    assert!(
        out.contains("?start 0 orchestrator:session name=org_a_B command=\"b /x\" foreign"),
        "{out}"
    );
    assert!(out.contains("?start 1"), "{out}");
    let out = send(".start 0 process=orchestrator:app-b");
    assert!(!out.contains(".launch"), "not all are there: {out}");
    let out = send(".start 1 process=orchestrator:app-b-2");
    assert!(
        out.contains(".launch 4 process=orchestrator:app-b-2 app=apps:org_a_B"),
        "{out}"
    );

    let out = send("?open 0 opener url=x:y");
    assert!(out.contains("command=\"b x:y\""), "{out}");
    assert!(send(".start 2 error=not-allowed").contains(".open 0 error=not-allowed"));
    assert!(send("?open 1 opener url=z:y").contains(".open 1 error=no-app"));
    let out = send("?apps 0 opener type=x-scheme-handler/x");
    assert!(out.contains("apps=apps:org_a_B"), "{out}");
    assert!(send("?launch 5 gone").contains(".launch 5 error=not-found"));
}

/// Not a program, but something that is among the apps
#[test]
fn entries_that_send_a_message() {
    let entry = |message: &str| app("w", &format!("Name=W\nX-BYO-Window-Manager={message}"));
    assert!(entry("").is_none() && entry("x y").is_none() && entry("Close").is_none());
    let written = Written::default();
    let mut apps = Apps::new(SharedOut::new(written.clone()));
    apps.show(BTreeMap::from([(
        "w".to_owned(),
        entry("show-windows").unwrap(),
    )]));
    let mut send = |payload: &str| {
        apps.commands(parse(payload).unwrap(), Instant::now());
        written.take()
    };
    assert!(send("?launch 0 w").contains(".launch 0 error=unhandled"));
    let out = send("+window-manager windows:manager ?launch 1 w seat=c:s");
    assert!(
        out.contains(".show-windows windows:manager seat=c:s"),
        "{out}"
    );
    assert!(out.contains(".launch 1 app=apps:w"), "{out}");
    assert!(
        !out.contains("?start") && !out.contains("starting"),
        "{out}"
    );
}

struct Test {
    apps: Apps,
    written: Written,
    now: Instant,
}

impl Test {
    fn new() -> Self {
        let written = Written::default();
        let mut apps = Apps::new(SharedOut::new(written.clone()));
        let actions = "Actions=new;about;\n[Desktop Action new]\nExec=x new\n\
                       [Desktop Action about]\nExec=x about";
        let all = [
            (
                "org.a.Own",
                format!(
                    "Exec=own %F\nX-BYO-Protocol=true\nX-BYO-Background=5\nX-BYO-Share=image/*;text/plain\n{actions}"
                ),
            ),
            ("org.a.Other", format!("Exec=other %F\n{actions}")),
            ("org.a.Bus", "Exec=bus %U\nDBusActivatable=true".to_owned()),
        ];
        let all = all.map(|(id, content)| (object_id(id), app(id, &content).unwrap()));
        apps.show(all.into());
        written.take();
        Self {
            apps,
            written,
            now: Instant::now(),
        }
    }

    fn send(&mut self, payload: &str) -> String {
        self.apps.commands(parse(payload).unwrap(), self.now);
        self.written.take()
    }

    fn wait(&mut self, seconds: f64) -> String {
        self.now += Duration::from_secs_f64(seconds);
        self.apps.refresh(self.now);
        self.written.take()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn has_no(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn only_the_window_daemon_knows_where_files_are_opened_from() {
    let mut t = Test::new();
    t.send(
        "+window-manager windows:manager +process orchestrator:app-own
            +app app-own:main app-id=org.a.Own",
    );
    let out = t.send("?launch 0 org_a_Own paths=\"/a b\" from=\"1 2 64 64\"");
    has(
        &out,
        ".opens windows:manager app=apps:org_a_Own paths=\"/a b\" from=\"1 2 64 64\"",
    );
    let open = &out[out.find("!open").expect("it is told")..];
    has_no(open, "from=");
    has_no(&t.send("?launch 1 org_a_Own paths=/c"), ".opens");
    // Without files, any window of the app is meant.
    has(
        &t.send("?launch 2 org_a_Own from=\"1 2 64 64\""),
        ".opens windows:manager app=apps:org_a_Own from=\"1 2 64 64\"",
    );
}

/// The token in what was written, after `start`
#[track_caller]
fn token_after<'a>(out: &'a str, start: &str) -> &'a str {
    let at = out
        .find(start)
        .unwrap_or_else(|| panic!("no {start:?} in {out}"));
    let rest = &out[at..];
    let rest = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let at = rest.find("token=").expect("it has one") + "token=".len();
    let token = &rest[at..at + 16];
    assert!(byo_kit::opening::is_token(token), "{rest}");
    token
}

#[test]
fn apps_get_the_token_that_the_window_daemon_knows() {
    let from = "from=\"1 2 64 64\"";
    let mut t = Test::new();
    t.send("+window-manager windows:manager");
    // Ours have a name of their own for it.
    let out = t.send(&format!("?launch 0 org_a_Own {from}"));
    let token = token_after(&out, ".opens windows:manager");
    has(&out, &format!(" env=\"BYO_TOKEN={token}\""));
    has_no(&t.send("?launch 1 org_a_Own new"), "BYO_TOKEN");
    let out = t.send(&format!("?launch 2 org_a_Other {from}"));
    let token = token_after(&out, ".opens windows:manager");
    let env = format!(" env=\"XDG_ACTIVATION_TOKEN={token} DESKTOP_STARTUP_ID={token}\"");
    has(&out, &env);

    // One that runs is told.
    let mut t = Test::new();
    t.send(
        "+window-manager windows:manager +process orchestrator:app-own
            +app app-own:main app-id=org.a.Own
            +window-info w:1 window=app-own:1 app-id=org.a.Own order=1",
    );
    let out = t.send(&format!("?launch 0 org_a_Own paths=/a {from}"));
    let first = token_after(&out, ".opens windows:manager").to_owned();
    assert_eq!(token_after(&out, "!open 0"), first);
    let out = t.send(&format!("?launch 1 org_a_Own {from}"));
    let second = token_after(&out, ".opens windows:manager").to_owned();
    assert_eq!(token_after(&out, "!activate 0"), second);
    assert_ne!(first, second);
    // Its window comes to the front instead.
    let out = t.send("!ack activate 0 handled=false");
    has(&out, &format!(".activate app-own:1 token={second}"));
    has_no(&t.send("?launch 2 org_a_Own"), "token=");
}

#[test]
fn windows_open_on_the_screen_that_was_asked_for() {
    let mut t = Test::new();
    t.send(
        "+window-manager windows:manager +process orchestrator:app-own
            +app app-own:main app-id=org.a.Own
            +screen c:p main device=phone +screen c:d +screen c:e",
    );
    // Also without an icon
    let out = t.send("?launch 0 org_a_Own screen=c:d");
    has(&out, ".opens windows:manager app=apps:org_a_Own screen=c:d");
    has(&out, "!activate");
    t.send("+window-info w:1 window=app-own:1 app-id=org.a.Own order=1 screen=c:p device=phone");
    // It can only have one, so that comes along, whether the phone is the main one or not.
    let out = t.send("?launch 1 org_a_Own screen=c:d seat=c:s");
    has(&out, ".to-screen app-own:1 to=c:d seat=c:s");
    has(&out, ".launch 1");
    has_no(&out, "!activate");
    has_no(&t.send("?launch 2 org_a_Own screen=c:p"), ".to-screen");
    // Something else is for the app itself.
    let out = t.send("?launch 3 org_a_Own paths=/c screen=c:d");
    has(&out, "!open");
    has_no(&out, ".to-screen");
    // Several monitors are the same kind of thing.
    t.send("+window-info w:1 window=app-own:1 app-id=org.a.Own order=1 screen=c:e");
    has_no(&t.send("?launch 4 org_a_Own screen=c:d"), ".to-screen");
    has(
        &t.send("?launch 5 org_a_Own screen=c:p"),
        ".to-screen app-own:1 to=c:p",
    );
}

#[test]
fn an_app_with_several_windows_gets_another_one() {
    let mut t = Test::new();
    let content = "Exec=many\nX-BYO-Protocol=true\nActions=new;\n\
                   [Desktop Action new]\nName=New Window\nExec=many new";
    let many = app("org.a.Many", content).unwrap();
    t.apps.show([(object_id("org.a.Many"), many)].into());
    t.send(
        "+window-manager windows:manager +process orchestrator:app-many
            +app app-many:main app-id=org.a.Many +screen c:p device=phone +screen c:d main
            +window-info w:1 window=app-many:1 app-id=org.a.Many order=1 screen=c:p device=phone",
    );
    let out = t.send("?launch 0 org_a_Many screen=c:d");
    has(
        &out,
        ".opens windows:manager app=apps:org_a_Many screen=c:d",
    );
    has(&out, "!action 0 app-many:main name=new");
    has_no(&out, ".to-screen");
}

#[test]
fn our_apps_run_only_once() {
    let mut t = Test::new();
    has(&t.send("?launch 0 org_a_Own"), "?start 0");
    // Before the first one is there, and while it starts
    has_no(&t.send("?launch 1 org_a_Own action=about"), "?start");
    let out = t.send("+process orchestrator:app-own .start 0 process=orchestrator:app-own");
    has(&out, ".launch 0 process=orchestrator:app-own");
    has(&out, "@application org_a_Own ~running starting");
    has_no(&t.send("?open 2 opener type=x"), "?start");
    has_no(&t.send("?launch 3 org_a_Own paths=\"/a b\n/c\""), "?start");
    let out = t.send("+app app-own:main app-id=org.a.Own");
    has(&out, "!action 0 app-own:main name=about");
    has(&out, "!open 0 app-own:main paths=\"/a b\\n/c\"");
    has(&out, "running ~starting");
    has(
        &t.send("!ack action 0 handled=true"),
        ".launch 1 process=orchestrator:app-own",
    );

    // It opens a window by itself if it has none, or else the one in front is shown.
    has(
        &t.send("?launch 4 org_a_Own seat=c:s"),
        "!activate 0 app-own:main seat=c:s",
    );
    has(
        &t.send("!ack activate 0 handled=false"),
        ".launch 4 error=unhandled",
    );
    t.send(
        "+window-info w:1 window=app-own:1 app-id=org.a.Own order=2
            +window-info w:2 window=app-own:2 app-id=org.a.Own order=1",
    );
    t.send("?launch 5 org_a_Own seat=c:s");
    has(
        &t.send("!ack activate 1 handled=false"),
        ".activate app-own:1 seat=c:s",
    );
    has(
        &t.send("?launch 6 org_a_Own new"),
        "!action 1 app-own:main name=new",
    );
    // Without windows, it still runs.
    has_no(&t.send("-window-info w:1 -window-info w:2"), "running");
    has(&t.send("?quit 0 org_a_Own"), "!quit 0 app-own:main");
    // It ends while it is asked for something.
    t.send("?launch 7 org_a_Own action=about");
    let out = t.send("-app app-own:main -process orchestrator:app-own !ack action 2 handled=false");
    has(&out, "command=\"x about\"");
    has(&out, "@application org_a_Own ~running");
}

#[test]
fn badges_of_apps() {
    let mut t = Test::new();
    t.send("+process orchestrator:app-own +app app-own:main app-id=org.a.Own");
    let out = t.send("@app app-own:main badge=3");
    has(&out, "@application org_a_Own");
    has(&out, "badge=3");
    // Only for itself
    has_no(&out, "org_a_Other");
    has(&t.send("@app app-own:main badge=123456789"), "badge=999");
    // Nobody shows words that an app has made up.
    has_no(&t.send("@app app-own:main badge=\"Pay now\""), "Pay");
    has(&t.send("@app app-own:main badge=0"), "~badge");
    t.send("@app app-own:main badge=5");
    has(&t.send("-app app-own:main"), "~badge");
}

#[test]
fn badges_of_closed_apps() {
    let mut t = Test::new();
    let out = t.send("+app-badge mail:badge for=org.a.Other count=0");
    has(&out, "@application org_a_Other");
    has(&out, " counts");
    has_no(&out, " badge");
    has(&t.send("@app-badge mail:badge count=4"), " badge=4");
    // The largest counts, if several know something.
    has(
        &t.send("+app-badge x:badge for=org.a.Other count=12"),
        " badge=12",
    );
    has(&t.send("-app-badge x:badge"), " badge=4");
    t.send("+app-badge x:badge for=org.a.Nobody count=12");

    // What an app that runs says itself comes first.
    t.send("+process orchestrator:app-own +app-badge x:own for=org.a.Own count=2");
    let out = t.send("+app app-own:main app-id=org.a.Own badge=7");
    has(&out, " badge=7");
    has(&t.send("-app app-own:main"), " badge=2");
    t.send("-app-badge x:own");

    // Some know that it is still true after they end.
    t.send("+app app-own:main app-id=org.a.Own badge=5 badge-stays");
    has_no(&t.send("-app app-own:main"), "badge");
    // It doesn't say anything yet when it starts again.
    has_no(&t.send("+app app-own:main app-id=org.a.Own"), "badge");
    has(&t.send("@app app-own:main badge=0 badge-stays"), "~badge");
    has_no(&t.send("-app app-own:main"), "badge");
}

#[test]
fn people_can_turn_badges_off() {
    let mut t = Test::new();
    t.send("+app-badge mail:badge for=org.a.Other count=3 +app-badge x:own for=org.a.Own count=2");
    let out = t.send("!change 0 set-without-badge value=\"org_a_Other\\norg_a_Else\" type=list");
    has(&out, "@application org_a_Other ~running ~starting ~badge");
    has_no(&out, "org_a_Own");
    has(&t.send("!change 1 set-badges value=false"), "~badge");
    // They still are in the settings.
    has_no(&t.send("@app-badge mail:badge count=4"), "counts");
    let out = t
        .send("!change 2 set-badges value=true unset !change 3 set-without-badge value=\"\" unset");
    has(&out, " badge=4");
    has(&out, " badge=2");
}

#[test]
fn websites_open_something_only_if_nothing_else_does() {
    let all = [
        ("web", true, true),
        ("other", false, false),
        ("own", true, false),
    ];
    let apps = all.map(|(id, is_native, is_web)| {
        let content =
            format!("Exec=x\nMimeType=a/b\nX-BYO-Protocol={is_native}\nX-BYO-Web={is_web}");
        app(id, &content).unwrap()
    });
    let found = Defaults::default().apps(&["a/b".to_owned()], &apps);
    let found: Vec<&str> = found.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(found, ["own", "other", "web"]);
}

#[test]
fn sharing_with_apps() {
    let mut t = Test::new();
    assert_eq!(
        t.apps.shown["org_a_Own"].app.shares,
        ["image/*", "text/plain"]
    );
    // It doesn't run yet, so it gets that once it is there.
    let out = t.send("?share 0 org_a_Own text=Hi to=a@b.org seat=c:s other=x");
    has(&out, "?start 0");
    has(&out, "command=own");
    has_no(&out, ".share 0");
    let out = t.send("+process orchestrator:app-own .start 0 process=orchestrator:app-own");
    has_no(&out, "!share");
    let out = t.send("+app app-own:main app-id=org.a.Own");
    has(&out, "!share 0 app-own:main text=Hi to=a@b.org seat=c:s");
    has(&t.send("!ack share 0 handled=true"), ".share 0 process=");
    let out = t.send("?share 1 org_a_Own paths=\"/a.png\n/b.png\" title=Two");
    has(&out, "paths=\"/a.png\\n/b.png\" title=Two");
    has(
        &t.send("!ack share 1 handled=false"),
        ".share 1 error=unhandled",
    );
    has(&t.send("?share 2 org_a_Own"), "error=invalid");
    has(&t.send("?share 3 org_a_Other text=x"), "error=invalid");
    // Nobody else gets there with something that any app may ask.
    has_no(&t.send("?launch 4 org_a_Own text=x"), "!share");
    // It isn't started again for that if it ends or never takes events.
    t.send("?share 5 org_a_Own text=x");
    let out = t.send("-app app-own:main -process orchestrator:app-own !ack share 2 handled=false");
    has(&out, ".share 5 error=unhandled");
    has_no(&out, "?start");
}

#[test]
fn our_apps_without_an_object() {
    let mut t = Test::new();
    t.send("?launch 0 org_a_Own");
    t.send("+process orchestrator:app-own .start 0 process=orchestrator:app-own ?launch 1 org_a_Own action=new");
    // Now it is clear that it won't have one.
    let out = t.send("+window-info w:1 window=app-own:1 order=1");
    has(&out, "command=\"x new\"");
    has(&out, "running ~starting");
}

#[test]
fn others_may_run_more_than_once() {
    let mut t = Test::new();
    t.send("?launch 0 org_a_Other");
    let out = t.send(
        "+process orchestrator:app-x .start 0 process=orchestrator:app-x ?launch 1 org_a_Other",
    );
    has(&out, ".launch 1");
    has_no(&out, "?start");
    let window = "+window-info w:1 window=wayland:w1 app-id=other order=1 pid=77";
    has(&t.send(window), "running ~starting");
    // It is there.
    let out = t.send("?launch 2 org_a_Other seat=c:s");
    has(&out, ".activate wayland:w1 seat=c:s");
    has_no(&out, "?start");
    // The new one tells the old one, and ends.
    has(&t.send("?launch 3 org_a_Other paths=/a"), "?start 1");
    t.send("+process orchestrator:app-x-2 .start 1 process=orchestrator:app-x-2");
    has_no(&t.send("-process orchestrator:app-x-2"), ".activate");
    has(&t.wait(0.5), ".activate wayland:w1");
    // The new one has a window.
    has(&t.send("?launch 4 org_a_Other new"), "?start 2");
    t.send("+process orchestrator:app-x-2 .start 2 process=orchestrator:app-x-2");
    t.send("+window-info w:2 window=wayland:w2 app-id=other order=2 pid=78");
    has_no(&t.wait(20.0), ".activate");

    let out = t.send("?quit 0 org_a_Other");
    has(&out, ".close wayland:w1");
    has(&out, ".close wayland:w2");
    t.send("-window-info w:1 -window-info w:2 -process orchestrator:app-x-2");
    has_no(&t.wait(1.0), "?end");
    has(
        &t.wait(3.0),
        "?end 3 orchestrator:session process=orchestrator:app-x",
    );
    has(&t.send("-process orchestrator:app-x"), "~running");

    // One that is opened again right away isn't meant.
    t.send("+window-info w:1 window=wayland:w1 app-id=other order=1");
    t.send("?quit 5 org_a_Other");
    t.send("-window-info w:1");
    t.wait(1.0);
    has(&t.send("?launch 6 org_a_Other"), "?start 4 ");
    t.send(".start 4 process=orchestrator:app-new +process orchestrator:app-new");
    has_no(&t.wait(3.0), "?end");
    t.send("-process orchestrator:app-new");

    t.send("+window-info w:1 window=wayland:w1 app-id=other order=1 pid=77");
    has(
        &t.send("?quit 1 org_a_Other force"),
        "command=\"kill -9 77\"",
    );
    // Something that isn't installed
    t.send("+window-info w:3 window=wayland:w3 app-id=z.exe order=3");
    let out = t.send("?quit 2 opener window=wayland:w3");
    has(&out, ".close wayland:w3");
    has_no(&out, ".close wayland:w1");
}

#[test]
fn some_can_be_told_on_dbus() {
    let mut t = Test::new();
    t.send("+app-bus dbus:apps +window-info w:1 window=wayland:w1 app-id=org.a.Bus order=1");
    let out = t.send("?launch 0 org_a_Bus paths=\"/a b\"");
    has(
        &out,
        "?tell-app 0 dbus:apps name=org.a.Bus urls=file:///a%20b",
    );
    has(&t.send(".tell-app 0"), ".launch 0 app=apps:org_a_Bus");
    has(&t.wait(0.5), ".activate wayland:w1");
    t.send("?launch 1 org_a_Bus paths=/c");
    has(&t.send(".tell-app 1 error=not-running"), "?start 2");
}

#[test]
fn programs_that_need_a_terminal() {
    let mut t = Test::new();
    let terminal = "Exec=term %F\nX-BYO-Protocol=true\nStartupWMClass=org.byo.Terminal";
    let all = [
        ("byo-terminal", terminal),
        ("top", "Exec=top 'a b'\nTerminal=true"),
    ];
    let all = all.map(|(id, content)| (object_id(id), app(id, content).unwrap()));
    t.apps.show(all.into());
    t.written.take();
    let out = t.send("?launch 0 top");
    has(&out, "name=byo-terminal command=\"term -e top 'a b'\"");
    has_no(&out, "foreign");
    let out = t.send("+process orchestrator:app-t .start 0 process=orchestrator:app-t");
    has(
        &out,
        ".launch 0 process=orchestrator:app-t app=apps:byo-terminal",
    );
    // It is only told if it runs already.
    t.send("+app app-t:main app-id=org.byo.Terminal");
    let out = t.send("?launch 1 top");
    has(&out, "!run 0 app-t:main command=\"top 'a b'\"");
    has_no(&out, "?start");
    has(&t.send("!ack run 0 handled=true"), ".launch 1 app=apps:top");
    t.send("?launch 2 top");
    has(
        &t.send("!ack run 1 handled=false"),
        ".launch 2 error=failed",
    );
}

#[test]
fn windows_that_do_not_say_whose_they_are() {
    let mut t = Test::new();
    let diary = "Exec=diary\nX-BYO-Protocol=true";
    t.apps
        .show([(object_id("org.a.Diary"), app("org.a.Diary", diary).unwrap())].into());
    t.written.take();
    t.send("?launch 0 org_a_Diary");
    t.send(
        "+process orchestrator:app-org_a_Diary pid=1 .start 0 process=orchestrator:app-org_a_Diary",
    );
    let out = t.send("+window-info w:0 window=app-org_a_Diary:w title=Diary order=0");
    has(&out, "windows=app-org_a_Diary:w");
}

#[test]
fn consoles() {
    let mut t = Test::new();
    let terminal = "Exec=term %F\nX-BYO-Protocol=true\nStartupWMClass=org.byo.Terminal";
    let all = [
        ("byo-terminal", terminal),
        ("wine", "Name=Wine\nExec=wine x"),
    ];
    let all = all.map(|(id, content)| (object_id(id), app(id, content).unwrap()));
    t.apps.show(all.into());
    t.written.take();
    has(&t.send("?console 0 wine"), ".console 0 error=no-console");
    t.send("?launch 0 wine");
    // Our own process stands for the one that has the window.
    let pid = std::process::id();
    let out = t.send(&format!(
        "+process orchestrator:app-wine console pid={pid} .start 0 process=orchestrator:app-wine"
    ));
    has(&out, "@application wine ~running starting console");
    let out = t.send(&format!(
        "+window-info w:0 window=wayland:0 app-id=x.exe pid={pid} order=0"
    ));
    has(&out, "windows=wayland:0");
    let out = t.send("?console 1 wine");
    has(
        &out,
        "command=\"term --console orchestrator:app-wine apps:wine Wine\"",
    );
    t.send("+process orchestrator:app-t pid=1 .start 1 process=orchestrator:app-t");
    t.send("+app app-t:main app-id=org.byo.Terminal");
    t.send("+process orchestrator:app-wine-2 console pid=1");
    t.send(&format!(
        "+window-info w:1 window=wayland:1 app-id=wine pid={pid} order=1"
    ));
    let out = t.send("?console 2 opener window=wayland:1");
    has(
        &out,
        "!console 0 app-t:main process=orchestrator:app-wine app=apps:wine name=Wine",
    );
    has(
        &t.send("!ack console 0 handled=true"),
        ".console 2 app=apps:wine",
    );
    has(&t.send("-process orchestrator:app-wine"), "~console");
}

#[test]
fn crashes() {
    let mut t = Test::new();
    let terminal = "Exec=term %F\nX-BYO-Protocol=true\nStartupWMClass=org.byo.Terminal";
    let all = [
        ("byo-terminal", terminal),
        ("wine", "Name=Wine\nExec=wine x"),
    ];
    let all = all.map(|(id, content)| (object_id(id), app(id, content).unwrap()));
    t.apps.show(all.into());
    t.send("+app app-t:main app-id=org.byo.Terminal");
    let run = |t: &mut Test, seq: u64, has_window: bool| {
        t.send(&format!(
            "+process orchestrator:app-wine console .start {seq} process=orchestrator:app-wine"
        ));
        if has_window {
            t.send("+window-info w:0 window=wayland:0 app-id=wine order=0");
            t.send("-window-info w:0");
        }
    };
    t.send("?launch 0 wine");
    run(&mut t, 0, true);
    // Only the orchestrator knows.
    has_no(
        &t.send("+crash x:crash1 process=orchestrator:app-wine signal=11 reason=x"),
        "+notification",
    );
    let out = t.send(
        "+crash orchestrator:crash1 process=orchestrator:app-wine signal=11 \
         reason=\"signal: 11 (SIGSEGV)\" -process orchestrator:app-wine",
    );
    has(&out, "+notification crash1 app=Wine");
    has(&out, "“Wine” quit unexpectedly");
    has_no(&out, "SIGSEGV");
    let out = t.send("!activate 0 crash1-details");
    has(
        &out,
        "!console 0 app-t:main process=orchestrator:crash1 app=apps:wine name=Wine",
    );
    has(&out, "-notification crash1");
    has(&out, "!ack activate 0 handled=true");
    // Nobody has asked for this one.
    has_no(&t.send("!ack console 0 handled=true"), ".");

    // It says nothing if a program that worked has another exit status.
    t.send("?launch 1 wine");
    run(&mut t, 1, true);
    let ended = |n: u64| {
        format!(
            "+crash orchestrator:crash{n} process=orchestrator:app-wine code=1 \
             reason=\"exit status: 1\" -process orchestrator:app-wine"
        )
    };
    has_no(&t.send(&ended(2)), "+notification");
    t.send("?launch 2 wine");
    run(&mut t, 2, false);
    has(&t.send(&ended(3)), "“Wine” couldn’t be opened");
    let out = t.send("!activate 1 crash3-reopen");
    has(&out, "?start 3");
    has(&out, "-notification crash3");
    run(&mut t, 3, false);
    has(&t.send(&ended(4)), "+notification crash4");
    has(
        &t.send("-crash orchestrator:crash4"),
        "-notification crash4",
    );
}

#[test]
fn reports_about_crashes() {
    let mut t = Test::new();
    let ours = |name: &str| format!("Name={name}\nExec={name} %u\nX-BYO-Protocol=true");
    let all = [
        ("byo-notes", ours("Notes")),
        ("byo-feedback", ours("Feedback")),
    ];
    let all = all.map(|(id, content)| (object_id(id), app(id, &content).unwrap()));
    t.apps.show(all.into());
    t.send("+app app-f:main app-id=byo-feedback");
    t.send("?launch 0 byo-notes");
    let process = "orchestrator:app-byo-notes";
    t.send(&format!("+process {process} .start 0 process={process}"));
    let out = t.send(&format!(
        "+crash orchestrator:crash1 process={process} code=101 reason=x -process {process}"
    ));
    has(&out, "+action crash1-report");
    has(&out, "+action crash1-reopen");
    has_no(&out, "crash1-details");
    let out = t.send("!activate 0 crash1");
    has(&out, "!open 0 app-f:main");
    has(&out, "byo-feedback:crash1?app=byo-notes");
    has(&out, "-notification crash1");

    // A part of the desktop is only told about once, if it crashes again and again.
    let service = |n: u32, more: &str| {
        format!(
            "+crash orchestrator:crash{n} process=orchestrator:text code=101 reason=x service {more}"
        )
    };
    let out = t.send(&service(2, "restarts"));
    has(&out, "The service “text” was restarted.");
    has(&out, "+action crash2-report");
    has_no(&t.send(&service(3, "restarts")), "+notification");
    has(&t.send("!activate 1 crash2-report"), "byo-feedback:crash2");
    // We have only heard of this one now, as we weren't there.
    let old = service(4, "time=1000").replace(":text", ":files");
    has_no(&t.send(&old), "+notification");
}

#[test]
fn panels_are_not_apps_that_run() {
    let mut t = Test::new();
    let out = t.send("+window-info w:1 window=other:1 app-id=org.a.Own order=1 unlisted");
    has_no(&out, "running");
    let out = t.send("+window-info w:2 window=other:2 app-id=org.a.Own order=2");
    has(&out, "running");
}

/// The accent colors of our apps can be read, on a button as well as on what is behind everything.
#[test]
fn accent_colors_of_our_apps() {
    let app = |line: &str| app("a", &format!("Exec=a\n{line}")).unwrap().accent;
    assert_eq!(app("X-BYO-Accent=#b4570b"), "#b4570b");
    assert_eq!([app("X-BYO-Accent=url(x)"), app("Name=B")], ["", ""]);
    let light = |color: &str| {
        let part = |i: usize| f64::from(u8::from_str_radix(&color[i..i + 2], 16).unwrap()) / 255.0;
        let linear = |c: f64| match c <= 0.040_45 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * linear(part(1)) + 0.7152 * linear(part(3)) + 0.0722 * linear(part(5)) + 0.05
    };
    let mut count = 0;
    let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    for folder in std::fs::read_dir(apps).unwrap().flatten() {
        for entry in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let Some(color) = text.lines().find_map(|l| l.strip_prefix("X-BYO-Accent=")) else {
                continue;
            };
            let light = light(color);
            assert!(
                1.05 / light >= 3.0,
                "white on {color} of {:?}",
                entry.path()
            );
            assert!(
                light / 0.0593 >= 3.0,
                "{color} of {:?} on dark",
                entry.path()
            );
            count += 1;
        }
    }
    assert!(count > 20, "{count}");
}

#[test]
fn apps_do_something_in_the_background() {
    let mut t = Test::new();
    has(&t.send("?wake 0 org_a_Other"), ".wake 0 error=invalid");
    let out = t.send("?wake 1 org_a_Own seconds=60");
    has(
        &out,
        "name=org_a_Own command=\"own --background\" background",
    );
    has(&t.send("?wake 2 org_a_Own"), ".wake 2 error=running");
    let start = seq(&out, "?start ");
    let out = t.send(&format!(
        "+process orchestrator:app-own .start {start} process=orchestrator:app-own"
    ));
    has_no(&out, " running");
    // It says how much is new, but nobody uses it.
    let out = t.send("+app app-own:main app-id=org.a.Own badge=3 badge-stays");
    has(&out, "badge=3");
    has_no(&out, " running");
    has(
        &t.send("-app app-own:main -process orchestrator:app-own"),
        ".wake 1",
    );

    // Its time is over, unless there is something that people can see.
    let out = t.send("?wake 3 org_a_Own seconds=60");
    let start = seq(&out, "?start ");
    t.send(&format!(
        "+process orchestrator:app-own .start {start} process=orchestrator:app-own +task app-own:t title=x"
    ));
    has_no(&t.wait(61.0), "?end");
    has(&t.send("-task app-own:t"), "process=orchestrator:app-own");
    has(
        &t.send("-process orchestrator:app-own"),
        ".wake 3 error=timeout",
    );
}

#[test]
fn someone_opens_an_app_that_is_in_the_background() {
    let mut t = Test::new();
    let out = t.send("?wake 1 org_a_Own");
    let start = seq(&out, "?start ");
    t.send(&format!(
        "+process orchestrator:app-own .start {start} process=orchestrator:app-own +app app-own:main app-id=org.a.Own"
    ));
    let out = t.send("?launch 5 org_a_Own");
    has(&out, "?end ");
    has_no(&out, "?start");
    has_no(&out, "!activate");
    let out = t.send("-app app-own:main -process orchestrator:app-own");
    has(&out, ".wake 1 error=opened");
    has(&out, "command=own");
    has_no(&out, "--background");

    // The same while it isn't there yet
    let mut t = Test::new();
    let out = t.send("?wake 1 org_a_Own");
    let start = seq(&out, "?start ");
    has_no(&t.send("?launch 5 org_a_Own"), "?start");
    let out = t.send(&format!(
        "+process orchestrator:app-own .start {start} process=orchestrator:app-own"
    ));
    has(&out, "?end ");
    has(&t.send("-process orchestrator:app-own"), "?start ");
}

/// The number of a request in what was sent
fn seq(out: &str, request: &str) -> String {
    let (_, rest) = out.split_once(request).expect(request);
    rest.split(' ').next().unwrap().to_owned()
}
