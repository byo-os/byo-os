use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const HERE: &str =
    "+writing-tools a:writing available provider=Ollama languages=\"German\\nFrench\"";
const AWAY: &str = "+writing-tools a:writing available provider=\"Claude Code\" who=Anthropic";

struct Test {
    app: Translate,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

impl Test {
    fn new(service: &str) -> Self {
        let (out, take) = test_out();
        let store = Store {
            to: "German".to_owned(),
            ..Store::default()
        };
        let mut app = Translate::new(out, "tr".to_owned(), store);
        app.open("");
        let mut test = Self {
            app,
            take: Box::new(take),
            goes_on: true,
        };
        test.send("!resize 0 body width=900 height=520");
        test.send(service);
        test
    }

    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.goes_on &= self.app.command(command);
        }
        (self.take)()
    }

    fn typed(&mut self, text: &str) -> String {
        self.app.typed(text);
        (self.take)()
    }

    /// Nobody does anything for a while.
    fn wait(&mut self) -> String {
        self.app.wait(Instant::now() + PAUSE * 2);
        (self.take)()
    }

    fn texts(&self) -> Vec<&str> {
        let all = self.app.store.entries.iter();
        all.map(|e| e.text.as_str()).collect()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn while_someone_types() {
    let mut t = Test::new(HERE);
    let out = t.typed("Where is the station and when does the train leave?");
    // Not for each letter
    has_not(&out, "?translate");
    has(&out, "English (Detected)");
    let out = t.wait();
    has(&out, "?translate 1 a:writing text=\"Where is");
    has(&out, "language=German for=tr:main from=English local");
    let out =
        t.send("!translating 0 main request=1 text=\"Wo ist\" who=\"gemma · Ollama\" unfinished");
    has(&out, "@text-field result value=\"Wo ist\"");
    has(&out, "gemma · Ollama");
    // Someone goes on typing.
    let out = t.typed("Where is the station and when does the train leave today?");
    has(&out, ".stop a:writing for=tr:main");
    has_not(&t.send(".translate 1 text=Alt"), "Alt");
    has(&t.wait(), "?translate 2 a:writing");
    let out = t.send(".translate 2 text=\"Wo ist der Bahnhof?\" who=gemma");
    has(&out, "value=\"Wo ist der Bahnhof?\"");
    assert_eq!(t.wait(), "");
    // There is one in the history for it, also if more follows.
    assert_eq!(t.texts().len(), 1);
    t.typed("Where is the station and when does the next train leave?");
    t.wait();
    t.send(".translate 3 text=Neu who=gemma");
    assert_eq!(
        t.texts(),
        ["Where is the station and when does the next train leave?"]
    );
    has(&t.typed(""), "@text-field result value=\"\"");
    t.typed("Goodbye");
    t.wait();
    t.send(".translate 4 text=Tschüss who=gemma");
    assert_eq!(t.texts().len(), 2);
}

#[test]
fn others_only_get_it_if_someone_wants_that() {
    let mut t = Test::new(AWAY);
    let out = t.typed("Good day");
    has(&out, "+button do-translate");
    assert_eq!(t.wait(), "");
    let out = t.send("!press 0 do-translate seat=c:s");
    has(&out, "?translate 1 a:writing text=\"Good day\"");
    has(&out, "seat=c:s");
    has_not(&out, " local");
    let out = t.send(".translate 1 error=cancelled");
    has_not(&out, "text-danger");
    // It can be asked for again.
    let out = t.send("!keydown 0 body key=Enter mod-ctrl");
    has(&out, "?translate 2");
    has(&t.send(".translate 2 error=\"No network.\""), "No network.");

    // A model that is only offered here, but runs elsewhere
    let mut t = Test::new(HERE);
    t.typed("Good day");
    has(&t.wait(), " local");
    let out = t.send(".translate 1 error=leaves");
    has(&out, "+button do-translate");
    t.typed("Good day!");
    assert_eq!(t.wait(), "");
    // Another provider may be different.
    t.send(AWAY);
    assert_eq!(t.wait(), "");
    t.send(HERE);
    has(&t.wait(), " local");
}

#[test]
fn nobody_does_it() {
    let mut t = Test::new("+writing-tools a:writing");
    let out = t.typed("Hello");
    has_not(&out, "?translate");
    assert!(!t.app.can("translate"));
    let out = t.send("!press 0 do-provider seat=c:s");
    has(&out, "apps:opener url=byo-settings:writing");
}

#[test]
fn languages() {
    let mut t = Test::new(HERE);
    t.typed("Good");
    t.wait();
    t.send(".translate 1 text=Gut");
    // Nobody knows which language one word is in.
    t.send("!change 0 from value=English");
    t.wait();
    t.send(".translate 2 text=Gut");
    t.send("!press 0 do-swap");
    assert_eq!((t.app.source(), &*t.app.to), (Some("German"), "English"));
    assert_eq!((&*t.app.text, &*t.app.result), ("Gut", "Good"));
    assert_eq!(t.wait(), "");
    t.send("!change 0 to value=French");
    has(&t.wait(), "language=French");
    assert_eq!(t.app.store.to, "French");
    t.send("!change 1 from value=auto");
    assert!(t.app.from.is_none());
}

#[test]
fn long_texts_come_in_parts() {
    let mut t = Test::new(HERE);
    let text = format!("{}\n\n{}", "a b. ".repeat(1000), "c d. ".repeat(1000));
    t.typed(&text);
    // That takes too long to do it all the time.
    assert_eq!(t.wait(), "");
    has(&t.send("!press 0 do-translate"), "?translate 1");
    let out = t.send(".translate 1 text=\"Eins\\n\\n\" who=x");
    has(&out, "?translate 2 a:writing text=\"c d. ");
    let out = t.send("!translating 0 main request=2 text=Zw who=x");
    has(&out, "value=\"Eins\\n\\nZw\"");
    t.send(".translate 2 text=Zwei who=x");
    assert_eq!(t.app.result, "Eins\n\nZwei");
    assert_eq!(t.app.state, State::Done);
}

#[test]
fn history_favorites_and_phrases() {
    let mut t = Test::new(HERE);
    for (i, text) in ["one", "two"].into_iter().enumerate() {
        t.send(&format!("!share {i} main text={text}"));
        t.wait();
        t.send(&format!(".translate {} text=x{text} who=g", i + 1));
    }
    assert_eq!(t.texts(), ["two", "one"]);
    t.send("!select 0 list selected=1");
    assert_eq!((&*t.app.text, &*t.app.result), ("one", "xone"));
    assert_eq!(t.wait(), "");
    t.send("!press 0 do-favorite");
    let out = t.send("!change 0 which value=favorites");
    has(&out, "label=one");
    assert_eq!(t.app.entries().len(), 1);
    has(&t.send("!activate 0 menu-clear"), "+alert ask");
    t.send("!press 1 ask button=clear");
    assert_eq!(t.texts(), ["one"]);
    let out = t.send("!change 1 which value=phrases");
    has(&out, "Hello.");
    t.send("!select 1 list selected=1");
    assert_eq!((&*t.app.text, t.app.source()), ("Hello.", Some("English")));
    // A heading is nothing to translate.
    t.send("!select 2 list selected=0");
    assert_eq!(t.app.text, "Hello.");
}

#[test]
fn speaking_and_copying() {
    let mut t = Test::new(HERE);
    t.send("+speech s:main voices=x");
    t.send("!share 0 main text=Good");
    t.wait();
    t.send(".translate 1 text=Gut");
    let out = t.send("!press 0 do-speak-result seat=c:s");
    has(&out, ".speak s:main text=Gut language=de seat=c:s");
    t.send("@speech s:main speaking");
    has(&t.send("!press 1 do-speak-result seat=c:s"), ".stop s:main");
    let out = t.send("!press 2 do-copy-result seat=c:s");
    has(&out, "+clipboard copy");
    let (id, _) = t.app.copied.clone().unwrap();
    has(
        &t.send(&format!("?paste 0 {id} type=text/plain")),
        "text=Gut",
    );
}

#[test]
fn files() {
    let folder = std::env::temp_dir().join(format!("byo-translate-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (good, bad) = (folder.join("a.md"), folder.join("b.bin"));
    std::fs::write(&good, "# One\r\nTwo").unwrap();
    std::fs::write(&bad, [0xff, 0xfe, 0]).unwrap();
    let mut t = Test::new(HERE);
    has(&t.send("!press 0 do-open"), "+file-dialog file");
    let out = t.send(&format!("!select 0 file paths=\"{}\"", good.display()));
    has(&out, "-file-dialog file");
    assert_eq!(t.app.text, "# One\nTwo");
    let out = t.send(&format!("!select 1 file paths=\"{}\"", bad.display()));
    has(&out, "“b.bin” can’t be opened");
    assert_eq!(t.app.text, "# One\nTwo");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_narrow_window_has_one_of_both() {
    let mut t = Test::new(HERE);
    t.send("!resize 1 body width=390 height=800");
    has(&t.send("!back 0 nav"), "showing=sidebar");
    has(&t.send("!keydown 0 body key=Escape"), "showing=content");
    t.send("!close 0 w");
    assert!(!t.goes_on);
}
