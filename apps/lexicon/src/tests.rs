use byo::parser::parse;
use byo_kit::dictionary::{Entry, Group, Relation, Sense, write};
use byo_kit::out::test_out;

use super::*;

struct Test {
    lexicon: Lexicon,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

fn installed(id: &str, name: &str, is_own: bool) -> Installed {
    Installed {
        id: id.to_owned(),
        name: name.to_owned(),
        from: "en".to_owned(),
        to: "en".to_owned(),
        license: "CC BY 4.0".to_owned(),
        website: "https://en-word.net/more".to_owned(),
        size: 32_000_000,
        is_own,
        is_on: true,
    }
}

fn start(all: &[Installed]) -> Test {
    let (out, take) = test_out();
    let mut lexicon = Lexicon::new(out, vec!["en".to_owned()]);
    lexicon.open("");
    let mut test = Test {
        lexicon,
        take: Box::new(take),
        goes_on: true,
    };
    test.send("!resize 0 body width=900 height=600 +dictionary dictionary:all version=1 count=1");
    let asked = test.asked(&Asked::Dictionaries);
    test.lexicon.asked.remove(&asked);
    test.lexicon
        .answer(Asked::Dictionaries, &[Installed::write(all)]);
    (test.take)();
    test
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.goes_on &= self.lexicon.command(command);
        }
        (self.take)()
    }

    /// The number of the request
    fn asked(&self, what: &Asked) -> u64 {
        let mut asked = self.lexicon.asked.iter();
        *asked.find(|(_, a)| *a == what).expect("nobody asks").0
    }

    /// The service answers what was asked about this word.
    fn define(&mut self, word: &str, other: &str) -> String {
        let asked = Asked::Article(word.to_owned());
        let seq = self.asked(&asked);
        self.lexicon.asked.remove(&seq);
        let props = [
            val("count", "1"),
            val("articles", write(&about(word, other))),
        ];
        self.lexicon.answer(asked, &props);
        (self.take)()
    }
}

fn about(word: &str, other: &str) -> Vec<Article> {
    let mut sense = Sense {
        text: format!("about {word}"),
        ..Sense::default()
    };
    sense.add(Relation::Synonyms, [other.to_owned()]);
    vec![Article {
        dictionary: "wordnet-en".to_owned(),
        name: "WordNet".to_owned(),
        entries: vec![Entry {
            word: word.to_owned(),
            sound: String::new(),
            groups: vec![Group {
                class: "noun".to_owned(),
                senses: vec![sense],
            }],
        }],
    }]
}

fn with_one() -> Test {
    start(&[installed("wordnet-en", "WordNet", true)])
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
fn from_the_field_to_an_article() {
    let mut t = with_one();
    let out = t.send("!input 0 find value=do seat=c:s");
    check(&out, "@text-field find value=do");
    check(&out, "dictionary:all text=do count=300");
    let seq = t.asked(&Asked::Words);
    let out = t.send(&format!(".words {seq} words=\"do\ndog\ndoor\""));
    check(&out, "@source-list words count=3");
    check(&out, "+source-item word-1 index=1 label=dog");

    let out = t.send("!select 0 words selected=1 seat=c:s");
    check(&out, "dictionary:all text=dog");
    let out = t.define("dog", "hound");
    check(&out, "about dog");
    check(&out, "content=hound");

    // On with a word in it, and back
    let out = t.send("!pointerdown 0 art1-go0 button=0 seat=c:s");
    check(&out, "dictionary:all text=hound");
    let out = t.define("hound", "dog");
    check(&out, "-scroll-view art1-scroll");
    check(&out, "about hound");
    t.send("!press 0 do-back seat=c:s");
    assert_eq!(t.lexicon.place, Place::Word("dog".to_owned()));
    assert!(!t.lexicon.step(true));
    t.define("dog", "hound");
    t.send("!keydown 0 body key=ArrowRight code=ArrowRight mod-alt seat=c:s");
    assert_eq!(t.lexicon.place, Place::Word("hound".to_owned()));

    // Without text in the field, the list has those of before.
    let out = t.send("!keydown 0 find-box key=Escape seat=c:s");
    check(&out, "@text-field find value=\"\"");
    assert_eq!(t.lexicon.list(), ["hound", "dog"]);
    // What is typed counts, also if it isn't in the list.
    t.send("!input 1 find value=\" cat \" seat=c:s !keydown 1 find-box key=Enter seat=c:s");
    assert_eq!(t.lexicon.place, Place::Word("cat".to_owned()));
}

#[test]
fn the_list_is_one_step() {
    let mut t = with_one();
    t.lexicon.recent = ["a", "b", "c"].map(str::to_owned).to_vec();
    t.lexicon.look_up("first");
    for i in 0..3 {
        t.send(&format!("!select {i} words selected={i} seat=c:s"));
    }
    assert_eq!(t.lexicon.place, Place::Word("c".to_owned()));
    assert_eq!(t.lexicon.past, [Place::Word("first".to_owned())]);
}

#[test]
fn nothing_found() {
    let mut t = with_one();
    t.lexicon.look_up("dgo");
    let seq = t.asked(&Asked::Article("dgo".to_owned()));
    let out = t.send(&format!(
        ".define {seq} count=0 articles=\"\" near=\"dog\ndo\""
    ));
    check(&out, "No results for “dgo”");
    check(&out, "Did you mean");
    assert!(t.lexicon.recent.is_empty() && !t.lexicon.act("copy", "c:s"));
    t.send("!pointerdown 0 art1-go1 seat=c:s");
    assert_eq!(t.lexicon.place, Place::Word("do".to_owned()));
}

#[test]
fn copying() {
    let mut t = with_one();
    t.lexicon.look_up("dog");
    t.define("dog", "hound");
    let out = t.send("!activate 0 menu-copy seat=c:s");
    check(&out, "+clipboard copy");
    let id = "copy1";
    let out = t.send(&format!("?paste 7 lexicon:{id} ?paste 8 lexicon:other"));
    check(&out, ".paste 7 type=");
    check(&out, "about dog");
    check(&out, ".paste 8 error=unhandled");
    check(&t.send("!press 0 do-share seat=c:s"), "+share share ");
}

#[test]
fn without_dictionaries() {
    let mut t = start(&[]);
    t.lexicon.main.clear();
    t.lexicon.draw();
    let out = (t.take)();
    check(&out, "Install Open English WordNet to look up words");
    // Someone has got one.
    t.lexicon.look_up("dog");
    let seq = {
        t.send("@dictionary dictionary:all version=2 count=1");
        t.asked(&Asked::Dictionaries)
    };
    t.lexicon.asked.remove(&seq);
    let all = Installed::write(&[installed("wordnet-en", "WordNet", true)]);
    t.lexicon.answer(Asked::Dictionaries, &[all]);
    lacks(&(t.take)(), "Install Open");
    check(&t.define("dog", "hound"), "about dog");
}

#[test]
fn in_a_narrow_window() {
    let mut t = with_one();
    let out = t.send("!resize 1 body width=400 height=700");
    // The toolbar already has a title and a button to go back.
    check(&out, "-toolbar-item title");
    check(&out, "-button-group past");
    t.send("!input 0 find value=do seat=c:s");
    let seq = t.asked(&Asked::Words);
    t.send(&format!(".words {seq} words=\"do\ndog\""));
    let out = t.send("!select 0 words selected=1 seat=c:s");
    check(&out, "title=dog");
    t.define("dog", "hound");
    t.send("!pointerdown 0 art1-go0 button=0 seat=c:s");
    t.define("hound", "dog");
    // First to the article before, then to the list
    t.send("!back 0 nav");
    assert_eq!(t.lexicon.place, Place::Word("dog".to_owned()));
    check(&t.send("!back 1 nav"), "showing=sidebar");
}

#[test]
fn choosing_dictionaries() {
    let mut t = start(&[
        installed("wordnet-en", "WordNet", true),
        installed("system-foldoc", "FOLDOC", false),
    ]);
    let out = t.send("!action 0 main name=dictionaries seat=c:s");
    check(&out, "en-word.net · CC BY 4.0 · 32.0 MB");
    check(&out, "+button drop-wordnet-en");
    // That is up to the package manager.
    lacks(&out, "drop-system-foldoc");
    // It is there already.
    lacks(&out, "label=\"Open English WordNet\"");

    let out = t.send("!change 0 use-wordnet-en checked=false seat=c:s");
    check(&out, ".use dictionary:all id=wordnet-en off");
    let out = t.send(
        "!reorder 0 installed order=\"dict-system-foldoc-row\ndict-wordnet-en-row\" item=dict-wordnet-en-row",
    );
    check(
        &out,
        ".arrange dictionary:all ids=\"system-foldoc\\nwordnet-en\"",
    );
    assert_eq!(t.lexicon.installed.as_ref().unwrap()[0].name, "FOLDOC");

    t.send("!press 0 drop-system-foldoc");
    assert_eq!(t.lexicon.removing, None);
    let out = t.send("!press 1 drop-wordnet-en");
    check(&out, "+alert ask title=\"Remove “WordNet”?\"");
    lacks(&t.send("!press 2 ask button=cancel"), "?remove");
    t.send("!press 3 drop-wordnet-en");
    let out = t.send("!press 4 ask button=remove");
    check(&out, "dictionary:all id=wordnet-en");
    let seq = t.asked(&Asked::Remove("WordNet".to_owned()));
    let out = t.send(&format!(".remove {seq} error=\"no rights\""));
    check(&out, "Couldn’t remove “WordNet”: no rights");

    // The button leads back, too.
    t.send("!press 5 do-dictionaries");
    assert_eq!(t.lexicon.place, Place::Start);
}

#[test]
fn opened_with_a_word() {
    let mut t = with_one();
    t.send("!open 0 main url=dict://hot%20dog seat=c:s");
    assert_eq!(t.lexicon.place, Place::Word("hot dog".to_owned()));
    assert!(t.goes_on);
    let out = t.send("!close 0 w");
    check(&out, "-app-window w");
    assert!(!t.goes_on);
}

#[test]
fn words_have_an_address() {
    let mut t = with_one();
    let out = t.send("!navigate 0 nav route=\"/words/hot%20dog\"");
    check(&out, "!ack navigate 0 handled=true");
    assert_eq!(t.lexicon.place, Place::Word("hot dog".to_owned()));
    assert_eq!(t.lexicon.route(), "/words/hot%20dog");
    t.send("!navigate 1 nav route=\"/dictionaries\"");
    assert_eq!(t.lexicon.place, Place::Dictionaries);
    let out = t.send("!navigate 2 nav route=\"/elsewhere\"");
    check(&out, "!ack navigate 2 handled=false");
    assert_eq!(t.lexicon.place, Place::Dictionaries);
}
