use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::icons::Picture;
use byo_kit::out::test_out;
use byo_rfb::Event;

use super::*;
use crate::disk::Snapshot;

type Log = Arc<Mutex<Vec<String>>>;

/// QEMU and its screen, which only write down what they are told
#[derive(Clone, Default)]
struct Fake(Log);

impl Fake {
    fn note(&self, what: String) {
        self.0.lock().unwrap().push(what);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Control for Fake {
    fn send(&self, _: &str, command: &str, arguments: Value) {
        self.note(format!("{command} {arguments}"));
    }
}

impl Display for Fake {
    fn size(&self) -> (u32, u32) {
        (800, 600)
    }

    fn show(&mut self) -> Option<Vec<Prop>> {
        Some(vec![val("path", "/fake"), val("frame", "1")])
    }

    fn released(&mut self, _: u64) -> bool {
        false
    }

    fn start_over(&mut self) {}

    fn small(&self) -> Option<Picture> {
        Some(Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        })
    }

    fn pause(&self, _: bool) {}

    fn resize(&self, width: u32, height: u32) {
        self.note(format!("resize {width} {height}"));
    }

    fn press(&self, key: &str, code: &str) {
        self.note(format!("press {key} {code}"));
    }

    fn release(&self, code: &str) {
        self.note(format!("release {code}"));
    }

    fn release_all(&self) {
        self.note("release all".into());
    }

    fn point(&self, x: f64, y: f64, buttons: u8) {
        self.note(format!("point {x} {y} {buttons}"));
    }

    fn push(&self, x: i32, y: i32, buttons: u8) {
        self.note(format!("push {x} {y} {buttons}"));
    }

    fn scroll(&self, _: (f64, f64), _: u8, right: i32, down: i32) {
        self.note(format!("scroll {right} {down}"));
    }

    fn has_text(&self, has_text: bool) {
        self.note(format!("has text {has_text}"));
    }

    fn give_text(&self, text: &str) {
        self.note(format!("text {text}"));
    }

    fn ask_text(&self) {
        self.note("ask text".into());
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    wished: Receiver<Wish>,
    fake: Fake,
}

fn folder() -> PathBuf {
    "/machines/Debian".into()
}

fn debian() -> Machine {
    Machine {
        name: "Debian".into(),
        ..Machine::new(System::Linux, Arch::X86, 4, 8192)
    }
}

impl Test {
    /// QEMU is there, and one machine, which is off.
    fn new() -> Self {
        let (out, take) = test_out();
        let (wishes, wished) = mpsc::channel();
        let mut app = App::new(out, wishes);
        app.place = Some("/machines".into());
        app.open();
        let mut t = Self {
            app,
            take: Box::new(take),
            wished,
            fake: Fake::default(),
        };
        t.said(Said::Found(Box::new(Found {
            x86: Some(Program::default()),
            arm: None,
            tool: Some("/usr/bin/qemu-img".into()),
        })));
        t.said(Said::Machines(vec![(folder(), Ok(debian()))]));
        t.send("!resize 0 body width=1000 height=700");
        t.wishes();
        t
    }

    /// The same, and it runs.
    fn running() -> Self {
        let mut t = Self::new();
        t.send("!press 0 do-toggle");
        let link = Link {
            control: Box::new(t.fake.clone()),
            display: Some(Box::new(t.fake.clone())),
        };
        t.said(Said::Started(folder(), link));
        t.send("!resize 0 area width=1000 height=750 scale=1");
        t.wishes();
        t.fake.take();
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn said(&mut self, said: Said) -> String {
        self.app.said(said);
        (self.take)()
    }

    fn event(&mut self, event: Event) -> String {
        self.said(Said::Screen(folder(), event))
    }

    fn wishes(&self) -> Vec<Wish> {
        self.wished.try_iter().collect()
    }

    /// The machine that was saved
    fn saved(&self) -> Machine {
        match self.wishes().pop() {
            Some(Wish::Save(_, machine)) => *machine,
            other => panic!("{other:?}"),
        }
    }
}

#[track_caller]
fn has(out: &str, what: &str) {
    assert!(out.contains(what), "no {what} in {out}");
}

#[test]
fn a_machine_starts() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-toggle");
    has(&out, "Starting…");
    assert!(matches!(&t.wishes()[..], [Wish::Start(f, ..)] if *f == folder()));
    // Nobody can start it twice.
    t.send("!press 1 do-toggle");
    assert!(t.wishes().is_empty());
    let link = Link {
        control: Box::new(t.fake.clone()),
        display: Some(Box::new(t.fake.clone())),
    };
    let out = t.said(Said::Started(folder(), link));
    has(&out, "+buffer pixels-");
    has(&out, "Running");
    has(&t.fake.take().join("\n"), "query-status");
    let out = t.send("!resize 0 area width=1000 height=750 scale=2");
    has(&out, "+view screen");
    has(&out, "width=1000 height=750");
}

#[test]
fn it_may_not_start() {
    let mut t = Test::new();
    t.send("!press 0 do-toggle");
    let why = "There isn’t enough free memory.".to_owned();
    let out = t.said(Said::Failed(folder(), why));
    has(
        &out,
        "Couldn’t start “Debian”: There isn’t enough free memory.",
    );
    assert!(t.app.run().is_none());
}

#[test]
fn pause_and_shut_down() {
    let mut t = Test::running();
    t.send("!press 0 do-toggle");
    assert_eq!(t.fake.take(), ["stop null"]);
    let paused = || Said::Heard(folder(), qmp::Heard::Event("STOP".into(), Value::Null));
    has(&t.said(paused()), "Paused");
    t.send("!press 0 do-toggle");
    assert_eq!(t.fake.take(), ["cont null"]);
    has(&t.send("!press 0 do-stop"), "Shutting down…");
    assert_eq!(t.fake.take(), ["cont null", "system_powerdown null"]);
    // It doesn't care.
    t.app.tick(Instant::now() + ENDING);
    has(&t.app.problem, "“Debian” hasn’t shut down");
    let out = t.said(Said::Heard(folder(), qmp::Heard::Closed));
    has(&out, "-buffer pixels-");
    has(&out, "Off");
    assert!(t.app.run().is_none());
}

#[test]
fn force() {
    let mut t = Test::running();
    has(&t.send("!activate 0 menu-force"), "Force “Debian” to stop?");
    t.send("!press 0 ask button=cancel");
    assert!(!t.fake.take().iter().any(|l| l.starts_with("quit")));
    t.send("!activate 1 menu-force");
    t.send("!press 1 ask button=yes");
    has(&t.fake.take().join("\n"), "quit null");
    t.app.tick(Instant::now() + FORCED);
    assert!(matches!(&t.wishes()[..], [Wish::Kill(_)]));
}

#[test]
fn keys_go_there_and_back() {
    let mut t = Test::running();
    let out = t.send("!pointerdown 0 screen x=500 y=375 width=1000 height=750 buttons=1 seat=s");
    has(&out, ".focus screen seat=s");
    assert_eq!(t.fake.take(), ["point 400 300 1"]);
    has(&t.send("!focus 0 screen seat=s"), "to release the keyboard");
    t.fake.take();
    // Also those that would do something here otherwise
    t.send("!keydown 0 screen key=n code=KeyN mod-ctrl seat=s");
    t.send("!keyup 0 screen key=n code=KeyN seat=s");
    assert_eq!(t.fake.take(), ["press n KeyN", "release KeyN"]);
    t.send("!keydown 1 screen key=Control code=ControlLeft seat=s");
    t.send("!keydown 2 screen key=Alt code=AltLeft seat=s");
    let out = t.send("!keyup 1 screen key=Alt code=AltLeft seat=s");
    has(&out, ".focus body seat=s");
    has(&t.fake.take().join("\n"), "release all");
    assert_eq!(t.app.typing, None);
}

#[test]
fn wheels_and_relative_pointers() {
    let mut t = Test::running();
    t.send("!scroll 0 screen delta-x=0 delta-y=-10");
    t.send("!scroll 1 screen delta-x=0 delta-y=-10");
    assert_eq!(t.fake.take(), ["scroll 0 1"]);
    t.event(Event::IsRelative(true));
    let out = t.send("!focus 0 screen seat=s");
    has(&out, "pointer-lock");
    has(&out, "cursor=none");
    t.fake.take();
    t.send("!pointermove 0 screen x=1 y=1 movement-x=2.5 movement-y=-1");
    assert_eq!(t.fake.take(), ["push 2 -1 0"]);
}

#[test]
fn it_fills_the_window() {
    let mut t = Test::running();
    t.event(Event::CanResize);
    t.app.tick(Instant::now() + CALM);
    assert_eq!(t.fake.take(), ["resize 1000 750"]);
}

#[test]
fn text_from_here() {
    let mut t = Test::running();
    t.send("+clipboard notes:c types=\"text/plain\" seat=s");
    // Nobody works there yet.
    assert!(t.fake.take().is_empty());
    t.send("!focus 0 screen seat=s");
    assert_eq!(t.fake.take(), ["has text true"]);
    has(&t.event(Event::WantsText), "?paste 1 notes:c");
    t.send(".paste 1 type=text/plain text=hello");
    assert_eq!(t.fake.take(), ["text hello"]);
    t.send("-clipboard notes:c");
    assert_eq!(t.fake.take(), ["has text false"]);
}

#[test]
fn text_from_there() {
    let mut t = Test::running();
    // What happens while nobody works there doesn't change the clipboard.
    assert!(!t.event(Event::HasText(true)).contains("+clipboard"));
    t.send("!focus 0 screen seat=s");
    has(&t.event(Event::HasText(true)), "+clipboard clip1");
    t.fake.take();
    // We hear about our own, too.
    t.send("+clipboard machines:clip1 types=\"text/plain\" seat=s");
    assert!(t.fake.take().is_empty());
    assert!(
        !t.send("?paste 7 machines:clip1 type=text/plain")
            .contains(".paste")
    );
    assert_eq!(t.fake.take(), ["ask text"]);
    has(&t.event(Event::Text("hello".into())), ".paste 7 ");
    // Sometimes there is no answer.
    t.send("?paste 8 machines:clip1 type=text/plain");
    t.app.tick(Instant::now() + PATIENCE);
    has(&(t.take)(), ".paste 8 error=unavailable");
}

#[test]
fn a_new_one_from_a_disc() {
    let mut t = Test::new();
    has(&t.send("!press 0 do-new"), "+app-window sheet");
    t.send("!select 0 open-new paths=\"/isos/debian-13.2.0-amd64-netinst.iso\"");
    let draft = t.app.draft.as_ref().unwrap();
    assert_eq!(draft.machine.name, "Debian 13");
    t.send("!change 0 new-cpus value=2 !change 1 new-memory value=1.5 !change 2 new-disk value=25");
    t.send("!press 1 sheet-create");
    let wishes = t.wishes();
    let [Wish::Create(new, _)] = &wishes[..] else {
        panic!("{wishes:?}");
    };
    assert_eq!((new.machine.cpus, new.machine.memory), (2, 1536));
    assert_eq!(new.from, Source::Empty(25));
    let disc = Path::new("/isos/debian-13.2.0-amd64-netinst.iso");
    assert_eq!(new.machine.cd.as_deref(), Some(disc));
    // Only once
    t.send("!press 2 sheet-create");
    assert!(t.wishes().is_empty());
    let out = t.said(Said::Created(Ok("/machines/Debian 13".into())));
    has(&out, "-app-window sheet");
    assert_eq!(t.app.entries.len(), 2);
}

#[test]
fn a_new_one_from_a_disk() {
    let mut t = Test::new();
    t.app.open_file(Path::new("/old/haiku.vmdk"));
    let draft = t.app.draft.as_ref().unwrap();
    assert_eq!(
        (draft.kind, draft.machine.system),
        (Kind::Disk, System::Other)
    );
    t.send("!press 1 sheet-create");
    has(&t.said(Said::Progress(12.0)), "+task create-task");
    t.send("!press 2 sheet-cancel");
    assert!(t.app.is_cancelled.load(Ordering::Relaxed));
    let out = t.said(Said::Created(Err(String::new())));
    has(&out, "-task create-task");
    has(&out, "-app-window sheet");
    t.app.open_file(Path::new("/old/letter.txt"));
    has(&t.app.problem, "“letter.txt” isn’t a disc or disk image.");
}

#[test]
fn changes_are_saved() {
    let mut t = Test::new();
    t.send("!change 0 set-memory value=2.5");
    assert_eq!(t.saved().memory, 2560);
    // This was read before the change.
    t.said(Said::Machines(vec![(folder(), Ok(debian()))]));
    let machine = |t: &Test| t.app.entry().unwrap().machine.clone().unwrap();
    assert_eq!(machine(&t).memory, 2560);
    t.said(Said::Saved(Ok(())));
    t.send("!change 1 set-ports values=\"2222:22\\n5353:53/udp\"");
    assert_eq!(t.saved().ports.len(), 2);
    // The field shows what is wrong by itself.
    t.send("!change 2 set-ports values=\"2222:22\\n22\" wrong=1");
    assert_eq!(t.app.problem, "");
    t.send("!change 3 set-ports values=\"80:80\\n80:81\"");
    has(&t.app.problem, "only be used once");
    assert!(t.wishes().is_empty());
}

#[test]
fn discs_change_while_it_runs() {
    let mut t = Test::running();
    t.send("!select 0 open-cd paths=\"/isos/a,b.iso\"");
    has(&t.fake.take().join("\n"), "\"filename\":\"/isos/a,b.iso\"");
    assert_eq!(t.saved().cd.as_deref(), Some(Path::new("/isos/a,b.iso")));
    t.send("!activate 0 menu-eject");
    has(&t.fake.take().join("\n"), "eject {");
    assert_eq!(t.saved().cd, None);
}

#[test]
fn snapshots() {
    let mut t = Test::new();
    let info = Info {
        size: 40 << 30,
        snapshots: vec![Snapshot {
            id: "3".into(),
            name: "Fresh".into(),
            time: 0,
        }],
        ..Info::default()
    };
    has(&t.said(Said::Disk(folder(), Box::new(Ok(info)))), "Fresh");
    has(&t.send("!press 0 do-restore-0"), "Restore “Fresh”?");
    assert!(t.wishes().is_empty(), "nothing before someone has said yes");
    t.send("!press 0 ask button=yes");
    let wishes = t.wishes();
    let is_it = matches!(&wishes[..], [Wish::Disk(_, Some(Change::Restore(id)), _)] if id == "3");
    assert!(is_it, "{wishes:?}");
    // It is busy with that.
    t.send("!activate 0 menu-snapshot");
    assert_eq!(t.app.sheet, None);
}

#[test]
fn a_disk_only_grows() {
    let mut t = Test::new();
    let info = Info {
        size: 40 << 30,
        ..Info::default()
    };
    t.said(Said::Disk(folder(), Box::new(Ok(info))));
    t.send("!press 0 do-grow");
    t.send("!press 0 ask button=yes text=40");
    assert!(t.wishes().is_empty());
    t.send("!press 1 do-grow");
    t.send("!press 1 ask button=yes text=\"60 GB\"");
    let wishes = t.wishes();
    assert!(
        matches!(&wishes[..], [Wish::Disk(_, Some(Change::Grow(60)), _)]),
        "{wishes:?}"
    );
}

#[test]
fn the_trash() {
    let mut t = Test::running();
    // Not while it runs
    t.send("!activate 0 menu-trash");
    assert_eq!(t.app.sheet, None);
    let mut t = Test::new();
    has(
        &t.send("!activate 0 menu-trash"),
        "Move “Debian” to the trash?",
    );
    t.send("!press 0 ask button=yes");
    assert!(matches!(&t.wishes()[..], [Wish::Trash(f)] if *f == folder()));
}

#[test]
fn the_window_closes() {
    let mut t = Test::running();
    has(&t.send("!close 0 w"), "Keep “Debian” running?");
    t.send("!press 0 ask button=cancel");
    assert!(t.app.is_open);
    t.send("!close 1 w");
    has(&t.send("!press 1 ask button=keep"), "-app-window w");
    t.app.tick(Instant::now());
    assert!(t.app.has_ended);
    assert!(
        !t.fake
            .take()
            .iter()
            .any(|l| l.starts_with("system_powerdown"))
    );

    let mut t = Test::running();
    t.send("!close 0 w");
    t.send("!press 0 ask button=stop");
    has(&t.fake.take().join("\n"), "system_powerdown");
    t.app.tick(Instant::now());
    assert!(!t.app.has_ended, "it is still running");
    t.said(Said::Heard(folder(), qmp::Heard::Closed));
    t.app.tick(Instant::now());
    assert!(t.app.has_ended);
}

#[test]
fn without_machines_it_just_ends() {
    let mut t = Test::new();
    has(&t.send("!close 0 w"), "-app-window w");
    t.app.tick(Instant::now());
    assert!(t.app.has_ended);
}

#[test]
fn without_qemu() {
    let mut t = Test::new();
    t.said(Said::Machines(Vec::new()));
    let out = t.said(Said::Found(Box::default()));
    has(&out, "component");
    t.send("!press 0 do-new");
    assert_eq!(t.app.sheet, None);
}

#[test]
fn files_wait_until_it_is_known() {
    let (out, _) = test_out();
    let (wishes, _wished) = mpsc::channel();
    let mut app = App::new(out, wishes);
    app.open();
    app.open_file(Path::new("/a/fedora.iso"));
    assert_eq!(app.sheet, None);
    app.said(Said::Found(Box::new(Found {
        x86: Some(Program::default()),
        arm: None,
        tool: Some("/usr/bin/qemu-img".into()),
    })));
    assert_eq!(app.sheet, Some(Sheet::New));
}

#[test]
fn small_pictures() {
    let mut t = Test::running();
    let now = Instant::now() + OFTEN;
    t.app.tick(now);
    t.app.tick(now + PEEK);
    assert!(t.app.entries[0].small.is_some());
    has(&(t.take)(), "background-image=$img(");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part} in {out}");
}

#[test]
fn a_page_of_help() {
    let mut t = Test::new();
    has_not(&t.send("!activate 0 menu-info"), "+help-button");
    has(&t.send("+opener a:opener"), "+help-button details-help");
    let press = "!press 0 details-help url=\"help:machines#change-the-settings\"";
    has(
        &t.send(press),
        "a:opener url=\"help:machines#change-the-settings\"",
    );
    has_not(
        &t.send("!press 1 details-help url=\"https://x.org\""),
        "?open",
    );
}
