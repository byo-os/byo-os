use std::path::Path;
use std::sync::mpsc;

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
    let (inputs, received) = mpsc::channel();
    let mut apps = Apps {
        out: SharedOut::new(written.clone()),
        inputs,
        shown: BTreeMap::new(),
        defaults: Defaults::default(),
        waiting: HashMap::new(),
        starts: HashMap::new(),
        next: 0,
        languages: Vec::new(),
    };
    let b = app("org.a.B", "Name=B\nExec=b %f\nMimeType=x-scheme-handler/x\nIcon=/no\nActions=n\n[Desktop Action n]\nExec=b -n").unwrap();
    let found = BTreeMap::from([(object_id(&b.id), b)]);
    apps.show(found.clone());
    let out = written.take();
    assert!(out.contains("+application org_a_B name=B"), "{out}");
    assert!(out.contains("+action org_a_B_n"), "{out}");
    let Ok(Input::Icon(id, name, picture)) = received.recv() else {
        panic!("no icon");
    };
    apps.add_icon(&id, &name, picture);
    assert!(written.take().contains("@application org_a_B icon=$img(1)"));
    // Nothing has changed.
    apps.show(found);
    assert!(!written.take().contains("application"));

    let mut send = |payload: &str| {
        for command in parse(payload).unwrap() {
            apps.command(command);
        }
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
