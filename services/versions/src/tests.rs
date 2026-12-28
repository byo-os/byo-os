use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use tools::{Call, Tool};

const LAST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FIRST: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// What Git would say about a small repository. Nothing is started.
struct Fake {
    root: PathBuf,
    status: Mutex<String>,
    trouble: Option<Trouble>,
}

impl Run for Fake {
    fn run(&self, call: &Call) -> Result<Vec<u8>, Trouble> {
        assert_eq!((call.tool, &call.root), (Tool::Git, &self.root));
        if let Some(trouble) = &self.trouble {
            return Err(trouble.clone());
        }
        let args: Vec<_> = call.args.iter().map(|a| a.to_string_lossy()).collect();
        let has = |name: &str| args.iter().any(|a| a == name);
        let said = match () {
            () if has("rev-parse") => format!("{}\n", self.root.display()),
            () if has("config") => String::new(),
            () if has("status") => self.status.lock().unwrap().clone(),
            () if has("for-each-ref") => "main\nother\n".to_owned(),
            () if has("log") => format!(
                "\0\0{LAST}\0Ana\01700000200\0Say more\0\0\nM\0a.txt\0\
                 \0\0{FIRST}\0Ben\01700000100\0Begin\0\nA\0a.txt\0"
            ),
            () if has(&format!("{LAST}:a.txt")) => "one\ntwo\n".to_owned(),
            () if has("HEAD:a.txt") => "one\ntwo\n".to_owned(),
            () if has(&format!("{FIRST}:a.txt")) => "one\n".to_owned(),
            () => panic!("{args:?}"),
        };
        Ok(said.into_bytes())
    }
}

struct Test {
    versions: Versions,
    jobs: Rc<RefCell<VecDeque<Job>>>,
    fake: Fake,
    take: Box<dyn Fn() -> String>,
    root: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Test {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("byo-versions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["proj/.git/refs/heads", "proj/src", "plain"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        std::fs::write(root.join("proj/.git/HEAD"), "ref: refs/heads/main").unwrap();
        std::fs::write(root.join("proj/a.txt"), "one\ntwo\nthree\n").unwrap();
        let (out, take) = test_out();
        let jobs: Rc<RefCell<VecDeque<Job>>> = Rc::default();
        let queue = jobs.clone();
        let copies = Copies::at(root.join("copies"));
        let start = move |job| queue.borrow_mut().push_back(job);
        let status = "# branch.oid x\0# branch.head main\0# branch.ab +1 -0\0\
                      1 .M N... 1 1 1 a b a.txt\0? src/new.rs\0";
        Self {
            versions: Versions::new(out, start, |_| (), None, copies),
            jobs,
            fake: Fake {
                root: root.join("proj"),
                status: Mutex::new(status.to_owned()),
                trouble: None,
            },
            take: Box::new(take),
            root,
        }
    }

    fn path(&self, name: &str) -> String {
        self.root.join(name).display().to_string()
    }

    /// Do all that there is to do, and return what was written.
    fn settle(&mut self) -> String {
        // It is due soon after something has changed.
        let now = Instant::now() + CALM * 2;
        self.versions.tick(now);
        loop {
            let job = self.jobs.borrow_mut().pop_front();
            let Some(job) = job else { break };
            let done = job(&self.fake);
            self.versions.update(Input::Done(done), now);
            self.versions.tick(now);
        }
        (self.take)()
    }

    fn send(&mut self, commands: &str) -> String {
        let commands = parse(commands).unwrap();
        let commands = Input::Commands(commands);
        self.versions.update(commands, Instant::now());
        self.settle()
    }
}

#[test]
fn states_of_a_folder() {
    let mut t = Test::new("states");
    let path = t.path("proj");
    let out = t.send(&format!(
        "+version-viewer files:v1 path=\"{path}\" ?file-states 3 versions:all path=\"{path}\""
    ));
    assert!(out.contains("+repository r1"), "{out}");
    assert!(
        out.contains("branch=main changes=2 ahead=1 behind=0"),
        "{out}"
    );
    let answer = r#".file-states 3 repository=r1 names="a.txt\nsrc" states="modified\nchanged""#;
    assert!(out.contains(answer), "{out}");

    // Nothing new isn't said.
    t.versions
        .changed(&t.root.join("proj/a.txt"), Instant::now());
    assert_eq!(t.settle(), "");
    *t.fake.status.lock().unwrap() = "# branch.oid x\0# branch.head other\0".to_owned();
    t.versions
        .changed(&t.root.join("proj/.git/HEAD"), Instant::now());
    let out = t.settle();
    assert!(out.contains("version=2"), "{out}");
    assert!(out.contains("branch=other changes=0"), "{out}");
}

#[test]
fn other_folders() {
    let mut t = Test::new("other");
    let path = t.path("plain");
    let out = t.send(&format!("?file-states 0 versions:all path=\"{path}\""));
    assert_eq!(out.matches(".file-states 0").count(), 1, "{out}");
    assert!(!out.contains("repository"), "{out}");
    let out = t.send("?file-states 1 versions:all");
    assert!(out.contains("error=failed"), "{out}");
}

#[test]
fn folders_that_nobody_trusts() {
    let mut t = Test::new("trust");
    t.fake.trouble = Some(Trouble::Untrusted);
    let path = t.path("proj/src");
    let out = t.send(&format!(
        "+version-viewer files:v1 path=\"{path}\" ?changes 0 versions:all path=\"{path}\""
    ));
    assert!(out.contains("state=untrusted"), "{out}");
    assert!(out.contains(".changes 0 error=untrusted"), "{out}");
}

#[test]
fn a_file() {
    let mut t = Test::new("file");
    let path = t.path("proj/a.txt");
    let out = t.send(&format!("?history 0 versions:all path=\"{path}\""));
    assert!(
        out.contains(&format!(r#"count=2 ids="{LAST}\n{FIRST}""#)),
        "{out}"
    );
    assert!(out.contains(r#"titles="Say more\nBegin""#), "{out}");

    let out = t.send(&format!("?diff 1 versions:all path=\"{path}\""));
    assert!(out.contains("added=1 removed=0"), "{out}");
    assert!(
        out.contains(r"@@ -1,2 +1,3 @@\n one\n two\n+three\n"),
        "{out}"
    );
    let out = t.send(&format!("?diff 2 versions:all path=\"{path}\" id={FIRST}"));
    assert!(out.contains(r"@@ -0,0 +1,1 @@\n+one\n"), "{out}");

    let out = t.send(&format!(
        "?version 3 versions:all path=\"{path}\" id={FIRST}"
    ));
    let start = out.find("file=").unwrap() + "file=".len();
    let copy = out[start..].trim_start_matches('"');
    let copy = copy
        .split(['"', '\u{1b}', '\n', ' '])
        .next()
        .unwrap()
        .trim();
    assert_eq!(std::fs::read(copy).unwrap(), b"one\n");
    assert!(copy.ends_with("/a.txt"));

    let out = t.send(&format!(
        "?version 4 versions:all path=\"{path}\" id=\"--all\""
    ));
    assert!(out.contains("error=nowhere"), "{out}");
}

#[test]
fn branches() {
    let mut t = Test::new("branches");
    let path = t.path("proj");
    let out = t.send(&format!("?branches 0 versions:all path=\"{path}\""));
    assert!(out.contains(r#"names="main\nother""#), "{out}");
}

#[test]
fn the_window() {
    let mut t = Test::new("window");
    let path = t.path("proj/a.txt");
    let out = t.send(&format!(".show versions:all path=\"{path}\""));
    assert!(out.contains("+app-window w"), "{out}");
    assert!(out.contains("count=3 selected=0"), "{out}");
    let out = t.send("!range 0 versions:list first=0 last=2");
    assert!(
        out.contains("Current Version") && out.contains("Say more"),
        "{out}"
    );

    // The one before the last, and what it changed
    let out = t.send("!select 0 versions:list selected=2 current=2");
    assert!(out.contains("+file-preview"), "{out}");
    let out = t.send("!change 0 versions:mode value=changes");
    assert!(out.contains("+ one"), "{out}");

    // Something would be lost.
    let out = t.send("!press 0 versions:do-restore");
    assert!(out.contains("+alert sure"), "{out}");
    assert!(out.contains("danger=replace"), "{out}");
    t.send("!press 1 versions:sure button=cancel");
    let content = || std::fs::read_to_string(&path).unwrap();
    assert_eq!(content(), "one\ntwo\nthree\n");
    t.send("!press 2 versions:do-restore");
    t.send("!press 3 versions:sure button=replace");
    assert_eq!(content(), "one\n");

    let out = t.send("!press 4 versions:do-copy");
    let day = copies::day(1_700_000_100, Zoned::now().time_zone());
    assert!(out.contains(&format!("Saved as “a ({day}).txt”")), "{out}");
    let copy = t.path(&format!("proj/a ({day}).txt"));
    assert_eq!(std::fs::read(copy).unwrap(), b"one\n");
    let out = t.send("!close 0 versions:w");
    assert!(out.contains("-app-window w"), "{out}");
}

#[test]
fn a_file_that_changes_while_the_window_is_open() {
    let mut t = Test::new("changes");
    let path = t.path("proj/a.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let out = t.send(&format!(".show versions:all path=\"{path}\""));
    assert!(out.contains("count=2 selected=0"), "{out}");
    t.send("!range 0 versions:list first=0 last=1");
    t.send("!select 0 versions:list selected=1 current=1");
    std::fs::write(&path, "new\n").unwrap();
    let out = t.send("!press 0 versions:do-restore");
    assert!(out.contains("stays in the version history"), "{out}");
    let out = t.send("!press 1 versions:sure button=replace");
    // It would have been lost. Now one sees that it is there.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
    assert!(out.contains("has changed in the meantime"), "{out}");
    assert!(out.contains("count=3"), "{out}");
}

#[test]
fn changes_in_a_folder() {
    let mut t = Test::new("folder");
    let path = t.path("proj");
    let out = t.send(&format!(".show versions:all path=\"{path}\""));
    assert!(out.contains("count=2 selected=0"), "{out}");
    let out = t.send("!press 0 versions:do-versions");
    assert!(out.contains("count=3 selected=0"), "{out}");
    assert!(out.contains("do-back"), "{out}");
    let out = t.send("!press 1 versions:do-back");
    assert!(out.contains("count=2 selected=0"), "{out}");
}
