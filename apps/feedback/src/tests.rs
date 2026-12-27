use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const APPS: &str = "+application apps:byo-notes name=Notes +application apps:gimp name=GIMP \
     +application apps:byo-editor name=\"Text Editor\" +opener apps:opener";

const CRASH: &str = "+crash orchestrator:crash19 process=orchestrator:app-byo-notes signal=11 \
     reason=\"signal: 11 (SIGSEGV)\"";

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    inputs: mpsc::Receiver<Input>,
}

impl Test {
    /// Opened with that address
    fn new(url: &str) -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let mut app = App::new(out, sender);
        app.open(Wanted::read(url).unwrap());
        Self {
            app,
            take: Box::new(take),
            inputs,
        }
    }

    fn send(&mut self, text: &str) -> String {
        self.app.input(Input::Commands(parse(text).unwrap()));
        (self.take)()
    }

    fn facts(&mut self) -> String {
        let facts = Facts {
            version: "BYO/OS: 0.1.0 (3f2a9c1d4)".into(),
            computer: vec!["Memory: 16 GB".into()],
            names: scrub::Names {
                home: "/home/ana".into(),
                user: "ana".into(),
                computer: String::new(),
            },
        };
        self.app.input(Input::Facts(facts));
        (self.take)()
    }

    fn form(&self, n: u32) -> &Form {
        &self.app.forms[&n]
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn addresses() {
    let read = |url: &str| Wanted::read(url).map(|w| (w.crash, w.app));
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        read("byo-feedback:crash19?app=byo-notes"),
        Some((some("crash19"), some("byo-notes")))
    );
    assert_eq!(read("byo-feedback:"), Some((None, None)));
    assert_eq!(
        read("byo-feedback:new?app=byo-notes"),
        Some((None, some("byo-notes")))
    );
    // Nothing else gets into requests.
    assert_eq!(read("byo-feedback:crash1x?app=a:b"), Some((None, None)));
    assert_eq!(read("--settings"), None);
}

#[test]
fn a_crash_of_an_app() {
    let mut t = Test::new("byo-feedback:crash19?app=byo-notes");
    let out = (t.take)();
    has(&out, "+app-window w-1");
    has(
        &out,
        "?output 1 orchestrator:session process=orchestrator:crash19 from=0",
    );
    has(&out, "Collecting details…");
    has(&out, "+button reopen-1 label=Reopen");
    let out = t.send(&format!("{APPS} {CRASH}"));
    has(&out, "“Notes” quit unexpectedly");
    t.facts();
    let log = "ok\nthread 'main' panicked at apps/notes/src/main.rs:1:2:\nno /home/ana/secret.md\n";
    let out = t.send(&format!(
        ".output 1 data=\"{}\" next=80",
        BASE64.encode(log)
    ));
    has(&out, "?output 2");
    has(&out, "from=80");
    let out = t.send(".output 2 ended=\"signal: 11 (SIGSEGV)\"");
    has(&out, "@text-field details-1");
    let details = &t.form(1).details.value;
    assert_eq!(
        details,
        "BYO/OS: 0.1.0 (3f2a9c1d4)\nMemory: 16 GB\nEnded with: signal: 11 (SIGSEGV)\n\n\
         Last messages:\nok\nthread 'main' panicked at apps/notes/src/main.rs:1:2:\nno ~/…"
    );
    has(&t.send("!press 0 reopen-1"), "?launch 3 apps:byo-notes");
    assert!(t.form(1).is_reopened);
    has(
        &t.send(".launch 3 error=not-found"),
        "The app couldn’t be opened.",
    );
    // The same one isn't opened twice.
    let out = t.send("!open 0 main url=\"byo-feedback:crash19?app=byo-notes\"");
    has(&out, ".activate w-1");
    assert_eq!(t.app.forms.len(), 1);
}

#[test]
fn a_crash_of_a_service() {
    let mut t = Test::new("byo-feedback:crash20");
    let crash = "+crash orchestrator:crash20 process=orchestrator:text code=101 service \
                 reason=\"exit status: 101\"";
    let out = t.send(crash);
    has(&out, "The service “text” quit unexpectedly");
    assert!(!out.contains("+button reopen-1"), "{out}");
    // What it wrote is forgotten after a while.
    t.send(".output 1 error=not-found");
    t.facts();
    let form = t.form(1);
    assert!(form.details.value.ends_with("exit status: 101"));
    assert_eq!(form.report().title, "text quit unexpectedly");
}

#[test]
fn github_only_gets_what_someone_has_agreed_to() {
    let mut t = Test::new("byo-feedback:");
    let out = t.send(APPS);
    has(
        &out,
        "desktop=BYO/OS\\nbyo-notes=Notes\\nbyo-editor=Text Editor",
    );
    assert!(!out.contains("GIMP"), "{out}");
    t.facts();
    // It needs a title.
    let out = t.send("!press 0 report-1");
    has(&out, "!ack press 0 handled=false");
    t.send("!input 0 title-1 value=\"Too slow\"");
    t.send("!change 0 about-1 value=byo-notes");
    t.send("!change 1 kind-1 value=suggestion");
    let out = t.send("!input 1 details-1 value=mine");
    assert!(!out.contains("mine"), "{out}");
    let out = t.send("!press 1 report-1");
    has(&out, "+alert confirm-1");
    has(&out, "sent to GitHub");
    assert!(!out.contains("?open"), "{out}");
    let out = t.send("!press 2 confirm-1 button=cancel");
    has(&out, "-alert confirm-1");
    assert!(!out.contains("?open"), "{out}");
    t.send("!press 3 report-1");
    let out = t.send("!press 4 confirm-1 button=open");
    has(&out, "?open 1 apps:opener");
    has(
        &out,
        "title=Too+slow&body=Suggestion+for+Notes%0A%0A%23%23%23+Details%0A%0A%60%60%60text%0Amine",
    );
    has(&t.send(".open 1"), "Opened in your browser");
    // Nothing would be lost now.
    assert!(!t.form(1).is_unsaved());
    let sent = "!input 2 text-1 value=";
    let out = t.send(&format!("{sent}\"{}\"", "a ".repeat(4000)));
    has(&out, "too long for GitHub");
    has(&t.send("!press 5 report-1"), "handled=false");
}

#[test]
fn files_have_the_screenshot() {
    let folder = std::env::temp_dir().join(format!("byo-feedback-app-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (picture, file) = (folder.join("a.png"), folder.join("b.zip"));
    std::fs::write(&picture, "pixels").unwrap();
    let mut t = Test::new("byo-feedback:new");
    t.facts();
    t.send("!input 0 title-1 value=Colors");
    has(&t.send("!press 0 shot-1"), "+file-dialog from-1");
    let out = t.send("!select 0 from-1 paths=/a.txt");
    has(&out, "Only images can be added.");
    let out = t.send(&format!("!select 1 from-1 paths=\"{}\"", picture.display()));
    has(&out, "+thumbnail shotpicture-1");
    let out = t.send("!keydown 0 body-1 key=s code=KeyS mod-ctrl");
    has(&out, "+file-dialog to-1");
    has(&out, "name=\"BYO-OS Feedback.zip\"");
    t.send(&format!("!select 2 to-1 paths=\"{}\"", file.display()));
    let saved = t.inputs.recv().unwrap();
    assert!(t.app.input(saved));
    has(&(t.take)(), "Saved as “b.zip”.");
    let data = std::fs::read(&file).unwrap();
    assert!(data.windows(8).any(|w| w == b"# Colors"));
    assert!(data.windows(6).any(|w| w == b"pixels"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn nothing_is_lost_without_a_question() {
    let mut t = Test::new("byo-feedback:");
    t.send("!input 0 text-1 value=Hello");
    has(&t.send("!close 0 w-1"), "+alert discard-1");
    t.send("!press 0 discard-1 button=cancel");
    assert_eq!(t.app.forms.len(), 1);
    // Another one, without anything in it
    t.send("!activate 0 menu_new-1");
    assert_eq!(t.app.forms.len(), 2);
    has(&t.send("!close 1 w-2"), "-app-window w-2");
    t.send("!close 2 w-1");
    let commands = parse("!press 1 discard-1 button=discard").unwrap();
    // That was the last one.
    assert!(!t.app.input(Input::Commands(commands)));
}
