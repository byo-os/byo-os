use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::dictionary::{Article, Entry, Group, Relation, Sense};
use byo_kit::out::test_out;

use super::*;

struct Test {
    service: Service,
    take: Box<dyn Fn() -> String>,
    jobs: Rc<RefCell<Vec<Job>>>,
    now: Instant,
}

fn dictionary(id: &str, is_own: bool) -> Dictionary {
    Dictionary {
        id: id.to_owned(),
        name: id.to_uppercase(),
        kind: library::Kind::Dictd,
        from: "en".to_owned(),
        to: "de".to_owned(),
        license: String::new(),
        website: String::new(),
        path: PathBuf::from("/nowhere"),
        is_own,
        size: 1,
    }
}

fn start(ids: &[&str]) -> Test {
    let (out, take) = test_out();
    let jobs = Rc::new(RefCell::new(Vec::new()));
    let folders = Folders {
        own: PathBuf::from("/nowhere"),
        shared: Vec::new(),
        system: Vec::new(),
    };
    let given = jobs.clone();
    let mut service = Service::new(out, folders, move |job| given.borrow_mut().push(job));
    service.start();
    // Nobody can ask it yet.
    lacks(&take(), "+dictionary ");
    service.scanned(ids.iter().map(|id| dictionary(id, false)).collect());
    check(&take(), "+dictionary all version=1");
    jobs.borrow_mut().clear();
    Test {
        service,
        take: Box::new(take),
        jobs,
        now: Instant::now(),
    }
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.service.command(command, self.now);
        }
        (self.take)()
    }

    /// The number and the text of the only word that is looked up now
    fn asked(&self) -> (u64, String) {
        let jobs = std::mem::take(&mut *self.jobs.borrow_mut());
        match &jobs[..] {
            [Job::Do(number, Task::Define(text))] => (*number, text.clone()),
            _ => panic!("{} jobs", jobs.len()),
        }
    }

    fn answer(&mut self, number: u64, word: &str) -> String {
        let mut sense = Sense {
            text: format!("about {word}"),
            ..Sense::default()
        };
        sense.add(Relation::Synonyms, ["other word".to_owned()]);
        let article = Article {
            dictionary: "a".to_owned(),
            name: "A".to_owned(),
            entries: vec![Entry {
                word: word.to_owned(),
                sound: String::new(),
                groups: vec![Group {
                    class: "noun".to_owned(),
                    senses: vec![sense],
                }],
            }],
        };
        let answer = Answer::Definition {
            articles: vec![article],
            near: Vec::new(),
        };
        self.service.answer(number, answer);
        (self.take)()
    }

    fn wait(&mut self, time: Duration) -> String {
        self.now += time;
        self.service.wait(self.now);
        (self.take)()
    }
}

#[track_caller]
fn check(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn requests() {
    let mut t = start(&["a"]);
    t.send("?define 7 dictionary:all text=dog");
    let (number, text) = t.asked();
    assert_eq!(text, "dog");
    let out = t.answer(number, "dog");
    check(
        &out,
        ".define 7 count=1 articles=\"dictionary\\ta\\tA\\nword\\tdog",
    );
    let near = Answer::Definition {
        articles: Vec::new(),
        near: vec!["dog".to_owned(), "doe".to_owned()],
    };
    t.send("?define 8 dictionary:all text=dogg");
    let (number, _) = t.asked();
    t.service.answer(number, near);
    check(
        &(t.take)(),
        ".define 8 count=0 articles=\"\" near=\"dog\\ndoe\"",
    );

    t.send("?words 9 dictionary:all text=do count=99999");
    let jobs = std::mem::take(&mut *t.jobs.borrow_mut());
    let [Job::Do(number, task)] = &jobs[..] else {
        panic!("nobody looks for words");
    };
    assert_eq!(*task, Task::Words("do".to_owned(), MOST_WORDS));
    let words = vec!["do".to_owned(), "dog".to_owned()];
    t.service.answer(*number, Answer::Words(words));
    check(&(t.take)(), ".words 9 words=\"do\\ndog\"");
    let out = t.send("?define 1 dictionary:x text=a ?fly 2 dictionary:all");
    check(&out, ".define 1 error=unhandled");
    check(&out, ".fly 2 error=unhandled");
}

#[test]
fn looking_again() {
    let mut t = start(&["a"]);
    t.send("+components components:components version=3");
    t.send("@components components:components progress=5");
    t.send("@components components:components version=4 .look-again dictionary:all");
    let jobs = std::mem::take(&mut *t.jobs.borrow_mut());
    assert!(jobs.len() == 3 && jobs.iter().all(|j| matches!(j, Job::Scan)));
    t.service.scanned(vec![dictionary("a", false)]);
    assert_eq!((t.take)(), "");
    t.service.scanned(vec![dictionary("b", true)]);
    let out = (t.take)();
    check(&out, "+dictionary all version=2");
    // Nobody else knows what this is, so Settings can have it removed here.
    check(
        &out,
        "+installed-items installed kind=dictionary used-by=Dictionary ids=b names=B sizes=1",
    );
    let mut known = components::all().iter();
    let known = known
        .find_map(|e| e.there.strip_prefix("lexicon/"))
        .unwrap();
    t.service
        .scanned(vec![dictionary("a", false), dictionary(known, true)]);
    check(&(t.take)(), "ids=\"\"");
    let out = t.send("?remove 7 dictionary:installed id=a");
    check(&out, ".remove 7 error=\"This dictionary was installed by");
}

#[test]
fn which_ones_are_used() {
    let ids = |t: &Test| -> String {
        let used = t.service.used();
        used.iter().map(|d| &*d.id).collect::<Vec<_>>().join(" ")
    };
    let mut t = start(&["a", "b", "c"]);
    let out = t.send(".arrange dictionary:all ids=\"c\\na\"");
    check(&out, ".set set-order value=\"c\\na\" type=list");
    assert_eq!(ids(&t), "c a b");
    let out = t.send(".use dictionary:all id=a off");
    check(&out, ".set set-off value=a type=list");
    check(&out, "+dictionary all version=");
    check(&out, " count=2");
    assert_eq!(ids(&t), "c b");
    let used = std::mem::take(&mut *t.jobs.borrow_mut()).pop();
    assert!(matches!(used, Some(Job::Use(all)) if all.len() == 2));
    let out = t.send("?dictionaries 1 dictionary:all");
    check(&out, ".dictionaries 1 all=\"c\\tC\\ten\\tde");
    t.send(".use dictionary:all id=a");
    assert_eq!(ids(&t), "c a b");
    t.send("!change 0 set-off value=\"b\\nc\" type=list");
    assert_eq!(ids(&t), "a");
    let out = t.send("?remove 2 dictionary:all id=a ?remove 3 dictionary:all id=x");
    check(&out, ".remove 2 error=\"This dictionary was installed by");
    check(&out, ".remove 3 error=");
}

#[test]
fn from_a_menu() {
    let mut t = start(&["a"]);
    let out = t.send(".look-up dictionary:all text=\" Dog \" at=text:f-t0 index=4 seat=c:s");
    check(&out, "?measure 1 text:f-t0 index=4");
    t.send(".measure 1 x=100 y=50 width=1 height=20");
    let (number, text) = t.asked();
    assert_eq!(text, "Dog");
    let out = t.answer(number, "dog");
    check(&out, "+floating-panel p3 title=Dictionary width=380 ");
    check(&out, "anchor=\"100 50 1 20\" transient");
    check(&out, "about dog");
    check(&out, "label=\"Open in Dictionary\"");
    check(&out, ".focus p3-panel seat=c:s");

    // Another word in it
    t.send("!pointerdown 0 p3-text1-go0 button=0 seat=c:s");
    let (number, text) = t.asked();
    assert_eq!(text, "other word");
    let out = t.answer(number, "other word");
    check(&out, "-scroll-view p3-text1-scroll");
    check(&out, "about other word");
    // The old one isn't there any more.
    let out = t.send("!pointerdown 1 p3-text1-go0 button=0 seat=c:s");
    check(&out, "!ack pointerdown 1 handled=false");

    let out = t.send("!press 0 p3-app seat=c:s from=\"1 2 30 40\"");
    check(
        &out,
        "launch 5 apps:byo-lexicon url=dict://other%20word seat=c:s from=\"1 2 30 40\"",
    );
    check(&out, "-floating-panel p3");
    assert!(t.service.panels.is_empty());
}

#[test]
fn closing_it() {
    let mut t = start(&["a"]);
    let open = |t: &mut Test| {
        t.send(".look-up dictionary:all text=dog x=5 y=5 seat=c:s");
        let (number, _) = t.asked();
        t.answer(number, "dog");
        t.service.panels[0].id.clone()
    };
    let id = open(&mut t);
    let out = t.send(&format!("!keydown 0 {id}-panel key=a seat=c:s"));
    check(&out, "handled=false");
    let out = t.send(&format!("!keydown 1 {id}-panel key=Escape seat=c:s"));
    check(&out, &format!("-floating-panel {id}"));
    let id = open(&mut t);
    check(
        &t.send(&format!("!close 0 {id} seat=c:s")),
        &format!("-floating-panel {id}"),
    );
    // The answer comes after someone has looked up something else.
    t.send(".look-up dictionary:all text=one x=5 y=5 seat=c:s");
    let (first, _) = t.asked();
    t.send(".look-up dictionary:all text=two x=5 y=5 seat=c:s");
    assert_eq!(t.answer(first, "one"), "");
}

#[test]
fn one_that_was_moved_stays() {
    let mut t = start(&["a"]);
    t.send(".look-up dictionary:all text=one x=5 y=5 seat=c:s");
    let (number, _) = t.asked();
    t.answer(number, "one");
    let id = t.service.panels[0].id.clone();
    check(&t.send(&format!("!moved 0 {id}")), "handled=true");
    // The next word is shown in it.
    lacks(
        &t.send(".look-up dictionary:all text=two x=900 y=5 seat=c:s"),
        "-floating-panel",
    );
    let (number, _) = t.asked();
    let out = t.answer(number, "two");
    check(&out, "about two");
    lacks(&out, "floating-panel");
    assert_eq!(t.service.panels[0].id, id);
}

#[test]
fn with_the_shortcut() {
    let mut t = start(&["a"]);
    let out = t.send("!activate 0 look-up seat=c:s");
    check(&out, "+ime ime seat=c:s");
    let out = t.send("!focus 0 ime target=text:f-root purpose=text seat=c:s");
    check(&out, "-ime ime");
    check(&out, "?text-context 1 text:f-root seat=c:s");
    let context = "before=\"The do\" selected=\"\" after=\"g barks\"";
    let out = t.send(&format!(
        ".text-context 1 {context} caret=text:f-t0 caret-index=6"
    ));
    check(&out, "?measure 2 text:f-t0 index=6");
    // Nobody says where that is.
    t.wait(PATIENCE);
    let (number, text) = t.asked();
    assert_eq!(text, "dog");
    check(&t.answer(number, "dog"), "about dog");
    // Once more closes it.
    check(&t.send("!activate 1 look-up seat=c:s"), "-floating-panel p");

    // A password is nobody's business.
    t.send("!activate 2 look-up seat=c:s");
    let out = t.send("!focus 1 ime target=text:f-root purpose=password seat=c:s");
    check(&out, "-ime ime");
    lacks(&out, "?text-context");
    assert_eq!(t.wait(PATIENCE), "");

    // Nothing has the focus that has text.
    t.send("!activate 3 look-up seat=c:s");
    assert_eq!(t.wait(PATIENCE / 2), "");
    let out = t.wait(PATIENCE);
    check(&out, "-ime ime");
    check(&out, "apps:byo-lexicon seat=c:s");
}

#[test]
fn without_dictionaries() {
    let mut t = start(&[]);
    t.send(".look-up dictionary:all text=dog x=5 y=5 seat=c:s");
    let (number, _) = t.asked();
    let nothing = Answer::Definition {
        articles: Vec::new(),
        near: Vec::new(),
    };
    t.service.answer(number, nothing);
    let out = (t.take)();
    check(&out, "No dictionaries installed");
    check(&out, "label=\"Get Dictionaries\"");
    let id = t.service.panels[0].id.clone();
    let out = t.send(&format!("!press 0 {id}-app seat=c:s"));
    check(&out, "apps:byo-lexicon action=dictionaries seat=c:s");
}

#[test]
fn words_at_a_caret() {
    assert_eq!(word_at("The do", "g barks"), "dog");
    assert_eq!(word_at("The dog", ""), "dog");
    assert_eq!(word_at("“well-", "known”"), "well-known");
    assert_eq!(word_at("don’", "t"), "don’t");
    assert_eq!(word_at("a ", " b"), "");
    assert_eq!(word_at("'dog", "' x"), "dog");
}
