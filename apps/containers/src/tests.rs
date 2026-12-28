use std::io::Read;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo::pty::Size;
use byo_kit::out::test_out;

use super::*;
use crate::backend::{Result, Shell, Tell};
use crate::model::tests::container;
use crate::model::{Heap, Mount, Port, Sample, Sizes, Unused};

/// An engine that does nothing but remember what it was asked for
#[derive(Default)]
struct Fake {
    did: Mutex<Vec<String>>,
}

impl Fake {
    fn does(&self, what: String) -> Result<()> {
        self.did.lock().unwrap().push(what);
        Ok(())
    }
}

impl Backend for Fake {
    fn can(&self) -> Can {
        Can {
            pause: true,
            compose: true,
            restart_policy: true,
            times: true,
            anonymous: true,
        }
    }

    fn info(&self) -> Result<Info> {
        Ok(Info::default())
    }

    fn containers(&self) -> Result<Vec<Container>> {
        let mut old = container("old", "");
        old.state = State::Stopped;
        Ok(vec![old, container("web", "")])
    }

    fn images(&self) -> Result<Vec<Image>> {
        Ok(Vec::new())
    }

    fn volumes(&self) -> Result<Vec<Volume>> {
        Ok(Vec::new())
    }

    fn networks(&self) -> Result<Vec<Network>> {
        Ok(Vec::new())
    }

    fn sizes(&self) -> Result<Sizes> {
        Err(Error::new("no"))
    }

    fn details(&self, _: &str) -> Result<Details> {
        Err(Error::new("no"))
    }

    fn samples(&self, _: &[String]) -> HashMap<String, Sample> {
        HashMap::new()
    }

    fn change(&self, id: &str, change: Change) -> Result<()> {
        self.does(format!("{change:?} {id}"))
    }

    fn delete_image(&self, image: &Image) -> Result<()> {
        self.does(format!("image {}", image.id))
    }

    fn create_volume(&self, name: &str) -> Result<()> {
        self.does(format!("new volume {name}"))
    }

    fn delete_volume(&self, name: &str) -> Result<()> {
        self.does(format!("volume {name}"))
    }

    fn create_network(&self, name: &str) -> Result<()> {
        self.does(format!("new network {name}"))
    }

    fn delete_network(&self, id: &str) -> Result<()> {
        self.does(format!("network {id}"))
    }

    fn delete_cache(&self) -> Result<()> {
        self.does("cache".to_owned())
    }

    fn run(&self, new: &New) -> Result<()> {
        self.does(format!("run {}", new.image))
    }

    fn exposed(&self, _: &str) -> Vec<String> {
        vec!["80/tcp".to_owned()]
    }

    fn pull(&self, name: &str, _: &mut dyn FnMut(Progress), _: &Stop) -> Result<()> {
        self.does(format!("pull {name}"))
    }

    fn logs(&self, _: &str, _: usize, _: bool, _: &Stop) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(&b"one\ntwo\x1b]0;title\x07\n"[..]))
    }

    fn shell(&self, _: &str, _: Size, _: Tell) -> Result<Box<dyn Shell>> {
        Err(Error::new("no shell"))
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    inputs: Receiver<Input>,
    // Otherwise, nobody would hear what it asks.
    _asked: Receiver<Ask>,
    fake: Arc<Fake>,
}

impl Test {
    fn empty() -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let (asks, asked) = mpsc::channel();
        let mut app = App::new(out, sender, asks, Box::new(|| ()));
        app.show();
        Self {
            app,
            take: Box::new(take),
            inputs,
            _asked: asked,
            fake: Arc::default(),
        }
    }

    /// An engine runs, with these containers.
    fn new(containers: Vec<Container>) -> Self {
        let mut t = Self::empty();
        t.app
            .found_engines(vec![(engine("Docker"), Status::Runs)], Vec::new());
        t.app.backend = Some(t.fake.clone());
        t.app.can = t.fake.can();
        t.send("!resize 0 body width=1100 height=660 +opener apps:opener");
        t.polled(What::Containers(Ok(containers)));
        t.send("!range 0 list-containers first=0 last=20");
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn polled(&mut self, what: What) -> String {
        let generation = self.app.generation;
        self.app.polled(Polled { generation, what });
        (self.take)()
    }

    /// Wait until a thread has said something, and hear it.
    fn hear(&mut self) -> String {
        match self.inputs.recv_timeout(Duration::from_secs(20)).unwrap() {
            Input::Said(said) => self.app.said(said),
            Input::Term(n, told) => self.app.told(n, told),
            _ => panic!("only threads that do something run here"),
        }
        (self.take)()
    }

    fn did(&self) -> Vec<String> {
        let mut did = std::mem::take(&mut *self.fake.did.lock().unwrap());
        did.sort();
        did
    }
}

fn engine(name: &str) -> Engine {
    Engine {
        id: format!("/nowhere/{name}.sock"),
        name: name.to_owned(),
        place: engines::Place::At(http::Address::Unix(format!("/nowhere/{name}.sock").into())),
        is_default: false,
    }
}

#[track_caller]
fn has_part(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn containers_are_grouped_by_project() {
    let mut t = Test::new(vec![container("web", "shop"), container("alone", "")]);
    let out = t.send("!range 1 list-containers first=0 last=21 !pointerdown 0 stage button=0");
    lacks(&out, "+list-item");
    let id = format!("fold-{}", safe("project:shop"));
    let out = t.send(&format!("!pointerdown 1 {id} button=0"));
    has_part(&out, "-list-item item-iweb0123456789ab");
    assert_eq!(t.app.count(), 2);
}

#[test]
fn what_was_drawn() {
    let mut t = Test::empty();
    let out = (t.take)();
    has_part(&out, "Looking for container engines…");
    t.app
        .found_engines(vec![(engine("Docker"), Status::Runs)], Vec::new());
    t.send("!resize 0 body width=1100 height=660");
    t.polled(What::Containers(Ok(vec![container("web", "shop")])));
    let out = t.send("!range 0 list-containers first=0 last=20");
    has_part(&out, "content=\"1 of 1 running\"");
    has_part(&out, "content=web");
    has_part(&out, "content=Running");
}

#[test]
fn the_best_engine_is_taken() {
    let mut t = Test::empty();
    let gone = Status::Is(Error::Gone);
    let mut usual = engine("Docker");
    usual.is_default = true;
    let all = vec![
        (engine("OrbStack"), gone.clone()),
        (usual.clone(), Status::Runs),
        (engine("Podman"), Status::Runs),
    ];
    t.app.found_engines(all, Vec::new());
    assert_eq!(t.app.current, Some(usual.id));
    // It has ended, and another one still runs.
    t.polled(What::Containers(Err(Error::Gone)));
    let all = vec![(engine("Docker"), gone), (engine("Podman"), Status::Runs)];
    t.app.found_engines(all, Vec::new());
    assert_eq!(t.app.current, Some(engine("Podman").id));
}

#[test]
fn old_news_dont_count() {
    let mut t = Test::new(Vec::new());
    t.app.polled(Polled {
        generation: t.app.generation - 1,
        what: What::Containers(Ok(vec![container("web", "")])),
    });
    assert!(t.app.containers.is_empty());
}

#[test]
fn someone_without_the_right_is_told() {
    let mut t = Test::new(Vec::new());
    let out = t.polled(What::Containers(Err(Error::Forbidden)));
    has_part(&out, "You don’t have permission to use Docker");
}

#[test]
fn stopping_and_starting() {
    let mut t = Test::new(vec![container("web", "")]);
    t.send("!select 0 list-containers selected=0");
    assert!(t.app.can_do("toggle"));
    let out = t.send("!press 0 do-toggle");
    has_part(&out, "Working…");
    assert!(!t.app.can_do("toggle"));
    t.hear();
    assert_eq!(t.did(), ["Stop web0123456789ab"]);
    assert!(t.app.can_do("toggle"));
}

#[test]
fn deleting_asks_first() {
    let mut one = container("web", "");
    let volume = |name: &str, is_anonymous| Mount {
        kind: "volume".into(),
        name: name.into(),
        is_anonymous,
        ..Mount::default()
    };
    one.mounts = vec![volume("data", false), volume("0123", true)];
    let mut t = Test::new(vec![one]);
    t.send("!select 0 list-containers selected=0");
    let out = t.send("!activate 0 menu-delete");
    has_part(&out, "Delete “web”?");
    has_part(&out, "will be stopped");
    has_part(&out, "The volume “data” will be kept.");
    has_part(&out, "Also delete its unnamed volume");
    t.send("!press 0 ask button=cancel");
    assert!(t.did().is_empty());
    t.send("!activate 1 menu-delete");
    t.send("!press 1 ask button=yes");
    t.hear();
    assert_eq!(t.did(), ["Delete { with_volumes: false } web0123456789ab"]);
}

#[test]
fn what_is_in_use_stays() {
    let mut t = Test::new(vec![container("web", "")]);
    let used = Image {
        id: "sha256:aa".into(),
        names: vec!["nginx:latest".into()],
        ..Image::default()
    };
    let free = Image {
        id: "sha256:bb".into(),
        names: vec!["zsh:1".into(), "zsh:2".into()],
        ..Image::default()
    };
    t.polled(What::Images(vec![free, used]));
    t.send("!select 0 places selected=1");
    t.send("!select 1 list-images selected=0");
    assert!(!t.app.can_do("delete"));
    t.send("!select 2 list-images selected=1");
    let out = t.send("!activate 0 menu-delete");
    has_part(&out, "Delete “zsh:1”?");
    has_part(&out, "“zsh:2”");
}

#[test]
fn values_are_hidden_first() {
    let mut t = Test::new(vec![container("web", "")]);
    t.send("!select 0 list-containers selected=0 !open 0 list-containers index=0");
    let out = t.polled(What::Details(Box::new(Details {
        id: "web0123456789ab".into(),
        variables: vec![("TOKEN".into(), "hunter2".into())],
        ..Details::default()
    })));
    has_part(&out, "TOKEN");
    lacks(&out, "hunter2");
    let out = t.send("!press 0 do-values");
    has_part(&out, "hunter2");
}

#[test]
fn ports_open_the_browser() {
    let mut one = container("web", "");
    one.ports = vec![Port {
        outside: Some(8080),
        inside: 80,
        protocol: "tcp".into(),
        address: "0.0.0.0".into(),
    }];
    let mut t = Test::new(vec![one]);
    let out = t.send("!pointerdown 0 port-iweb0123456789ab-8080 button=0");
    has_part(&out, "?open ");
    has_part(&out, "localhost:8080");
}

#[test]
fn logs_are_only_data() {
    let mut t = Test::new(vec![container("web", "")]);
    t.send("!select 0 list-containers selected=0");
    let out = t.send("!press 0 do-logs");
    has_part(&out, "+tty tty");
    has_part(&out, "?write ");
    // What was read, and that it has ended
    let mut out = t.hear();
    out += &t.hear();
    has_part(&out, "?write ");
    let logs = t.app.terms.iter().filter(|t| t.is_logs());
    assert_eq!(logs.count(), 1);
    t.send("!press 1 do-back");
    assert!(t.app.terms.is_empty());
}

#[test]
fn in_a_narrow_window() {
    let mut t = Test::new(Vec::new());
    // The toolbar gets the title and the button to go back from the sidebar.
    let out = t.send("!resize 1 body width=400 height=700");
    has_part(&out, "toolbar=bar-top");
    has_part(&out, "-toolbar-item title");
    has_part(&t.send("!back 0 split"), "panes=sidebar");
    let out = t.send("!select 0 places selected=1");
    has_part(&out, "panes=content");
    has_part(&out, "title=Images");
}

#[test]
fn a_new_container() {
    let mut t = Test::new(Vec::new());
    let out = t.send("!press 0 do-run");
    has_part(&out, "+app-window sheet");
    t.send("!input 0 run-image value=alpine !press 1 sheet-run");
    // It isn't there, so it is pulled first.
    assert!(t.app.sheet.is_none());
    let mut out = String::new();
    while !t.app.tasks.is_empty() {
        out += &t.hear();
    }
    has_part(&out, "-task task-");
    assert_eq!(t.did(), ["pull alpine:latest", "run alpine:latest"]);
}

#[test]
fn a_wrong_form_stays() {
    let mut t = Test::new(Vec::new());
    t.send("!press 0 do-run !input 0 run-image value=alpine !input 1 run-ports value=x");
    let out = t.send("!press 1 sheet-run");
    has_part(&out, "“x” isn’t a valid port");
    assert!(t.app.sheet.is_some());
    assert!(t.did().is_empty());
}

#[test]
fn names_of_volumes() {
    let mut t = Test::new(Vec::new());
    t.send("!activate 0 menu-new-volume");
    let out = t.send("!press 0 ask button=yes text=\"a b\"");
    has_part(&out, "Names have at least 2 characters");
    t.send("!press 1 ask button=yes text=data");
    t.hear();
    assert_eq!(t.did(), ["new volume data"]);
}

#[test]
fn cleaning_up_deletes_only_what_was_shown() {
    let fake = Fake::default();
    let unused = |id: &str| Unused {
        id: id.into(),
        name: "x".into(),
        size: Some(1000),
    };
    // One of them was started in the meantime.
    let mut clean = Clean::Looks(1);
    let all = vec![unused("old0123456789ab"), unused("web0123456789ab")];
    clean.found(Ok(Found::from([(Heap::Containers, all)])));
    assert!(clean.wanted().is_empty());
    clean.want("containers", true);
    let words = sheets::delete(&fake, &clean.wanted());
    assert_eq!(words, "Deleted 1 container, 1.0 KB in total.");
    let did = fake.did.into_inner().unwrap();
    assert_eq!(did, ["Delete { with_volumes: false } old0123456789ab"]);
}

#[test]
fn ports_of_images() {
    let mut run = Run::default();
    run.form.image = "nginx".into();
    run.offer("other", &["1/tcp".into()]);
    assert_eq!(run.form.ports, "");
    run.offer("nginx", &["80/tcp".into(), "5353/udp".into()]);
    assert_eq!(run.form.ports, "8080:80, 5353:5353/udp");
}

#[test]
fn the_same_image() {
    assert!(is_same_image("docker.io/library/nginx:latest", "nginx"));
    assert!(is_same_image("localhost/own:1", "own:1"));
    assert!(!is_same_image("nginx:1", "nginx"));
}

#[test]
fn it_ends_without_a_window() {
    let mut t = Test::new(Vec::new());
    t.app.pull("alpine:latest", None);
    t.send("!close 0 w");
    assert!(!t.app.has_ended);
    while !t.app.has_ended {
        t.hear();
    }
}
