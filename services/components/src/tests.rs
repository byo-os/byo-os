use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use byo_kit::out::test_out;

use super::*;

/// Only writes down what there would be to do.
#[derive(Clone, Default)]
struct Nobody(Rc<RefCell<Vec<String>>>);

impl Nobody {
    fn add(&self, what: String) {
        self.0.borrow_mut().push(what);
    }
}

impl Work for Nobody {
    fn look(&mut self) {
        self.add("look".into());
    }

    fn check(&mut self, entry: &'static Entry, parent: String) {
        self.add(format!("check {} {parent}", entry.id));
    }

    fn installer(&mut self, entry: &'static Entry, number: u64) -> Installer {
        self.add(format!("install {} {number}", entry.id));
        // Without anyone who gets the news, it starts nothing.
        let mut installer = Installer::new(&entry.component, APP);
        installer.way = match (&entry.component.download, entry.component.packages) {
            (Some(download), _) => Way::Download(download),
            (None, packages) => {
                let brew = packages.iter().find(|p| p.manager.key() == "brew").unwrap();
                match entry.id {
                    "podman" => Way::Type(brew),
                    _ => Way::Brew(PathBuf::from("/nonexistent/brew"), brew),
                }
            }
        };
        installer
    }

    fn remove(&mut self, entry: &'static Entry, package: Option<&'static Package>) {
        let package = package.map_or("", |p| p.name);
        self.add(format!("remove {} {package}", entry.id));
    }
}

struct Test {
    components: Components,
    work: Nobody,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let work = Nobody::default();
        Self {
            components: Components::new(out, Box::new(work.clone())),
            work,
            take: Box::new(take),
        }
    }

    fn send(&mut self, text: &str) -> String {
        for command in byo::parser::parse(text).unwrap() {
            self.components.command(command);
        }
        (self.take)()
    }

    fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.work.0.borrow_mut())
    }

    fn says(&mut self, number: u64, what: What) -> String {
        self.components.news(number, News { run: 1, what });
        (self.take)()
    }

    fn checked(&mut self, id: &str, result: Result<Option<&'static Package>, String>) -> String {
        self.components.checked(Checked {
            entry: list::find(id).unwrap(),
            parent: "preferences:settings".into(),
            result,
        });
        (self.take)()
    }
}

fn there(id: &str, by: By) -> There {
    There {
        entry: list::find(id).unwrap(),
        by,
        version: String::new(),
        bytes: 1_300_000,
        is_removable: by != By::Nobody,
    }
}

fn brew(id: &str) -> &'static Package {
    let packages = list::find(id).unwrap().component.packages;
    packages.iter().find(|p| p.manager.key() == "brew").unwrap()
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part} in {out}");
}

#[test]
fn what_there_is() {
    let mut t = Test::new();
    has(&t.send(""), "+components components version=0");
    t.send("?components 4 components:components ?components 5 components:components");
    assert_eq!(t.did(), ["look"]);
    // The second one has come after it began.
    t.components.looked(Vec::new());
    assert_eq!(t.did(), ["look"]);
    assert!((t.take)().is_empty());
    t.components.looked(vec![
        there("ffmpeg", By::Package(brew("ffmpeg"))),
        there("ladybird", By::Nobody),
    ]);
    let out = (t.take)();
    for part in [
        ".components 4 ",
        ".components 5 ",
        r#"ids="ffmpeg\nladybird""#,
        r#"by="brew\n""#,
        r#"states="installed\nmissing""#,
        r#"sizes="1.3 MB\nabout 100 MB""#,
        "Video Editor, Screenshot, Audio Recorder and Camera",
        "version=1",
    ] {
        has(&out, part);
    }
    // Nothing is different.
    t.send(".look components:components");
    let same = vec![
        there("ffmpeg", By::Package(brew("ffmpeg"))),
        there("ladybird", By::Nobody),
    ];
    t.components.looked(same);
    assert!(!(t.take)().contains("version"));
    has(&t.send("?other 6 components:components"), "error=unhandled");
}

const VOICE: &str = "+installed-items speech:installed kind=voice used-by=Speech \
                     ids=\"en_US-own\\nx y\" names=\"Own\\nBad\" sizes=\"2500000\\n1\"";

#[test]
fn what_others_have() {
    let mut t = Test::new();
    has(&(t.take)(), "#observe installed-items");
    has(&t.send(VOICE), "version=1");
    t.send("?components 4 components:components");
    t.did();
    t.components.looked(vec![there("ladybird", By::Nobody)]);
    let out = (t.take)();
    // The ID with a space isn't a good one.
    has(&out, r#"ids="ladybird\nfrom-speech-en_US-own""#);
    has(&out, r#"bytes="\n2500000""#);
    has(&out, r#"removable="no\nyes""#);

    let id = "id=from-speech-en_US-own";
    let out = t.send(&format!(
        ".remove components:components {id} parent=preferences:settings"
    ));
    has(&out, "+alert ask title=\"Remove “Own”?\"");
    has(&out, "parent=preferences:settings");
    let out = t.send("!press 0 components:ask button=cancel");
    assert!(!out.contains("?remove"), "{out}");
    t.send(&format!(".remove components:components {id}"));
    let out = t.send("!press 1 components:ask button=remove");
    has(&out, "?remove 1 speech:installed id=en_US-own");
    has(&t.send(".remove 1 error=No"), "Couldn’t remove “Own”");
    // Nothing of ours has to be done for it.
    assert!(t.did().is_empty());
    has(&t.send("-installed-items speech:installed"), "version=");
    assert!(t.components.item("from-speech-en_US-own").is_none());
}

#[test]
fn showing_the_page() {
    let mut t = Test::new();
    let show = |id: &str| format!(".show components:components id={id}");
    assert!(!t.send(&show("ffmpeg")).contains("?open"));
    t.send("+opener apps:opener");
    let start = "?open 1 apps:opener url=byo-settings:components/ffmpeg";
    has(&t.send(&show("ffmpeg")), start);
    has(&t.send(&show("voice")), "url=byo-settings:components/voice");
    let out = t.send(&show("'a b'"));
    has(&out, "url=byo-settings:components");
    assert!(!out.contains("components/"), "{out}");
}

#[test]
fn one_after_the_other() {
    let mut t = Test::new();
    let out = t.send(
        ".install components:components id=ffmpeg .install components:components id=ladybird
         .install components:components id=ladybird .install components:components id=nothing",
    );
    has(&out, "+task component-task title=ffmpeg");
    has(&out, "busy=ffmpeg doing=install");
    assert_eq!(t.did(), ["install ffmpeg 1"]);
    let out = t.says(1, What::Percent(40));
    has(&out, "progress=40 status=");
    let out = t.says(1, What::Ended(Ok(())));
    has(&out, "busy=ladybird");
    assert_eq!(t.did(), ["look", "install ladybird 2"]);
    // The first one has nothing to say any more.
    assert!(t.says(1, What::Ended(Ok(()))).is_empty());
    has(&t.says(2, What::At(50, 100)), "progress=50");

    let out = t.says(2, What::Ended(Err("No network".into())));
    has(
        &out,
        "+alert ask title=\"Couldn’t install “Ladybird”\" text=\"No network\"",
    );
    assert!(!out.contains("busy="));
}

#[test]
fn stopping() {
    let mut t = Test::new();
    t.send(".install components:components id=ladybird .install components:components id=ffmpeg");
    t.send(".stop components:components id=ffmpeg");
    let out = t.send("!cancel 0 components:component-task");
    has(&out, "-task component-task");
    assert!(!out.contains("busy=") && !out.contains("+alert"), "{out}");
    assert_eq!(t.did(), ["install ladybird 1", "look"]);
}

#[test]
fn what_someone_has_to_type() {
    let mut t = Test::new();
    let out = t.send(".install components:components id=podman");
    has(&out, "terminal: brew install podman");
    assert!(!out.contains("busy="));
}

#[test]
fn removing() {
    let mut t = Test::new();
    t.send(".remove components:components id=qemu parent=preferences:settings");
    assert_eq!(t.did(), ["check qemu preferences:settings"]);
    let out = t.checked("qemu", Ok(Some(brew("qemu"))));
    has(&out, "+alert ask title=\"Remove “QEMU”?\"");
    has(
        &out,
        "It’s used by Virtual Machines to run virtual machines.",
    );
    has(&out, "This also removes QEMU Disk Tools.");
    has(&out, "danger=remove");
    has(&out, "parent=preferences:settings");
    // There is a question already.
    t.send(".remove components:components id=ffmpeg");
    assert!(t.did().is_empty());
    let out = t.send("!press 0 components:ask button=cancel");
    has(&out, "-alert ask");
    assert!(t.did().is_empty());

    t.checked("qemu", Ok(Some(brew("qemu"))));
    let out = t.send("!press 1 components:ask button=remove");
    has(&out, "+task removing title=\"Removing QEMU\"");
    has(&out, "busy=qemu doing=remove");
    assert_eq!(t.did(), ["remove qemu qemu"]);
    t.components.removing(What::Does("something".into()));
    assert!((t.take)().is_empty());
    t.components.removing(What::Ended(Ok(())));
    has(&(t.take)(), "-task removing");
    assert_eq!(t.did(), ["look"]);

    t.checked("ladybird", Ok(None));
    t.send("!press 2 components:ask button=remove");
    assert_eq!(t.did(), ["remove ladybird "]);
    t.components.removing(What::Ended(Err("No".into())));
    has(&(t.take)(), "Couldn’t remove “Ladybird”");
}

#[test]
fn what_has_to_stay() {
    let mut t = Test::new();
    let why = "Other software requires it: mpv.".to_owned();
    let out = t.checked("ffmpeg", Err(why));
    has(&out, "Couldn’t remove “ffmpeg”");
    has(&out, "requires it: mpv.");
    // Nothing happens, whatever comes back.
    t.send("!press 0 components:ask button=remove");
    assert!(t.did().is_empty());
}
