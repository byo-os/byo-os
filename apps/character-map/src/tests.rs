use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    map: Map,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

/// What `byo-characters` says about a few
const CATEGORIES: &str = ".categories 1 ids='recent\nemoji-smileys\narrows\nblock-2190' \
     labels='Recently Used\nSmileys and Emotion\nArrows\nArrows' groups='\nEmoji\nSymbols\nBlocks' \
     glyphs='🕘\n😀\n→\n'";
const ARROW: &str = "code=2192 text=→ shown=→ name='Rightwards arrow' points=U+2192 html='&rarr;' \
     block=Arrows block-category=block-2190 related='21D2\n2190' related-shown='⇒\n←' names='z notation' \
     words='arrow\nright'";

fn start() -> Test {
    let (out, take) = test_out();
    let mut map = Map::new(out);
    map.open();
    let mut test = Test {
        map,
        take: Box::new(take),
        goes_on: true,
    };
    test.send("!resize 0 body width=1000 height=600 +characters characters:characters version=0");
    test.send(CATEGORIES);
    test.send("!navigate 0 chars category=emoji-smileys name=\"Smileys and Emotion\" count=169");
    test
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.goes_on &= self.map.update(command);
        }
        (self.take)()
    }

    /// Choose the arrow in the grid.
    fn choose(&mut self) -> String {
        let out = self.send("!select 0 chars code=2192 text=→ name='Rightwards arrow' seat=c:s");
        has(&out, "?character 2 characters:characters code=2192");
        self.send(&format!(".character 2 {ARROW}"))
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn the_window() {
    let (out, take) = test_out();
    let mut map = Map::new(out);
    map.open();
    let out = take();
    has(&out, "+app main app-id=org.byo.CharacterMap");
    has(&out, "+character-view chars category=emoji-smileys size=52");
    let mut t = start();
    // The blocks are closed at first.
    let rows = [
        Row::One(0),
        Row::Heading("Emoji".into(), true),
        Row::One(1),
        Row::Heading("Symbols".into(), true),
        Row::One(2),
        Row::Heading("Blocks".into(), false),
    ];
    assert_eq!(t.map.rows(), rows);
    assert_eq!(t.map.row(), Some(2));
    has(&t.send("!activate 0 main"), ".activate w");
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn going_somewhere_else() {
    let mut t = start();
    // A heading is only on the way.
    lacks(&t.send("!select 0 cats selected=3 seat=c:s"), ".navigate");
    let out = t.send("!select 1 cats selected=4 seat=c:s");
    has(&out, ".navigate chars category=arrows text=\"\"");
    let out = t.send("!navigate 1 chars category=arrows name=Arrows count=618");
    has(&out, "content=\"618 characters\"");
    let out = t.send("!change 0 head-Blocks collapsed=false seat=c:s");
    has(&out, "count=7");
    has(&out, ".select cats selected=4");
    t.send("!change 1 head-Blocks collapsed=true seat=c:s");
    // Whatever leads there opens the group.
    let out = t.send("!navigate 2 chars category=block-2190 name=Arrows count=112");
    has(&out, "@source-list cats count=7 selected=6");
    has(&out, ".reveal cats index=6");
}

#[test]
fn searching() {
    let mut t = start();
    let out = t.send("!input 0 find value=euro seat=c:s");
    has(&out, ".navigate chars category=emoji-smileys text=euro");
    let out = t.send("!navigate 1 chars category=emoji-smileys name=x count=1 found");
    has(&out, "content=“euro”");
    has(&out, "content=\"1 character\"");
    let out = t.send("!keydown 0 find-box key=ArrowDown seat=c:s");
    has(&out, ".focus chars seat=c:s");
    has(&out, "handled=true");
    has(
        &t.send("!keydown 1 find-box key=a seat=c:s"),
        "handled=false",
    );
    // The field gets empty, and says so, which changes nothing.
    let out = t.send("!select 0 cats selected=4 seat=c:s");
    has(&out, "@text-field find value=\"\"");
    has(&out, ".navigate chars category=arrows text=\"\"");
    t.send("!navigate 2 chars category=arrows name=Arrows count=618");
    lacks(&t.send("!input 1 find value=\"\" seat=c:s"), ".navigate");
}

#[test]
fn whoever_goes_somewhere_else_ends_the_search() {
    let mut t = start();
    t.send("!input 0 find value=euro seat=c:s");
    // This is about what was there before.
    t.send("!navigate 1 chars category=emoji-smileys name=x count=169");
    assert_eq!(t.map.text, "euro");
    t.send("!navigate 2 chars category=emoji-smileys name=x count=169");
    assert_eq!(t.map.text, "");
}

#[test]
fn what_is_known_about_one() {
    let mut t = start();
    let out = t.choose();
    for part in [
        "content=\"Rightwards arrow\"",
        "content=U+2192",
        "+button copy-points",
        "+button do-block",
        "+button rel-21D2 label=⇒",
        "content=\"arrow, right\"",
    ] {
        has(&out, part);
    }
    lacks(&out, "row-script");
    has(&out, "text-[84px]");
    for (name, value) in [("version", "1.0"), ("code", "1F600")] {
        let class = crate::draw::picture_class(&[val(name, value)]);
        assert!(class.contains("text-[54.5px]"), "{name}");
    }
    has(
        &t.send("!press 0 rel-21D2 seat=c:s"),
        ".reveal chars code=21D2",
    );
    let out = t.send("!press 0 do-block seat=c:s");
    has(&out, ".navigate chars category=block-2190");
    has(&out, ".reveal chars code=2192");
    // Someone likes it now, maybe in another window.
    let out = t.send("@characters characters:characters version=1");
    has(&out, "?character 3 characters:characters code=2192");
    let out = t.send(&format!(".character 3 {ARROW} favorite"));
    has(&out, "Remove from Favorites");
    let out = t.send("!keydown 0 body key=d mod-meta seat=c:s");
    has(&out, ".favor characters:characters text=→ off");
}

#[test]
fn copying() {
    let mut t = start();
    // There is nothing yet.
    has(
        &t.send("!keydown 0 body key=c mod-ctrl seat=c:s"),
        "handled=false",
    );
    t.choose();
    let out = t.send("!keydown 0 body key=c mod-ctrl seat=c:s");
    has(&out, ".copy characters:characters text=→ of=→ seat=c:s");
    has(&out, "label=Copied");
    let out = t.send("!press 0 copy-html seat=c:s");
    has(
        &out,
        ".copy characters:characters text=&rarr; of=→ seat=c:s",
    );
    has(
        &t.send("!activate 0 menu-copy-code seat=c:s"),
        "text=U+2192",
    );
}

#[test]
fn narrow_windows() {
    let mut t = start();
    let out = t.send("!resize 0 body width=400 height=600");
    has(&out, "@navigation-view split panes=content");
    has(&out, "+button do-side");
    let out = t.send("!press 0 do-side seat=c:s");
    has(&out, "@navigation-view split panes=sidebar");
    let out = t.send("!select 0 cats selected=4 seat=c:s");
    has(&out, "@navigation-view split panes=content");
}

#[test]
fn something_to_begin_with() {
    assert_eq!(
        code_of("character:1F44B-1F3FD").as_deref(),
        Some("1F44B-1F3FD")
    );
    assert_eq!(code_of("character:"), None);
    assert_eq!(code_of("character:x y"), None);
    assert_eq!(code_of("https://example.com"), None);
    let (out, take) = test_out();
    let mut map = Map::new(out);
    map.open();
    take();
    for command in parse("!open 0 main url=character:2192").unwrap() {
        map.update(command);
    }
    lacks(&take(), ".reveal");
    for command in parse("+characters characters:characters version=0").unwrap() {
        map.update(command);
    }
    has(&take(), ".reveal chars code=2192");
}

#[test]
fn sharing() {
    let mut t = start();
    lacks(&t.send("!press 0 do-share seat=c:s"), "+share");
    t.choose();
    let out = t.send("!press 1 do-share seat=c:s");
    let share = "+share share parent=w text=→ title=\"Rightwards arrow\" seat=c:s";
    has(&out, share);
    has(&t.send("!done 0 share"), "-share share");
    has(
        &t.send("!share 0 chars text=⇒ seat=c:s"),
        "+share share parent=w text=⇒ seat=c:s",
    );
}

#[test]
fn details_on_a_phone() {
    let mut t = start();
    t.send("!configure 0 w width=390 height=844 device=phone");
    t.send("!resize 1 body width=390 height=844");
    let out = t.send("!open 0 chars code=2192 text=→ name='Rightwards arrow' seat=c:s");
    has(&out, "+app-window details title=Info parent=w");
    has(&out, "@view about");
    let out = t.send("!configure 1 details width=390 height=600 device=phone");
    has(&out, "@app-window details width=390 height=600");
    let out = t.send("!close 0 details");
    has(&out, "-app-window details");
    // It is as before if it isn't a phone any more.
    t.send("!open 1 chars code=2192 text=→ name='Rightwards arrow' seat=c:s");
    let out = t.send("!configure 2 w width=1000 height=660");
    has(&out, "-app-window details");
    has(&out, "@view info");
}

#[test]
fn categories_have_an_address() {
    let mut t = start();
    assert_eq!(t.map.route(), "/emoji-smileys");
    let out = t.send("!navigate 0 split route=\"/arrows\"");
    has(&out, "category=arrows");
    has(&out, "!ack navigate 0 handled=true");
    assert_eq!(t.map.route(), "/arrows");
    let out = t.send("!navigate 1 split route=\"/nothing\"");
    has(&out, "!ack navigate 1 handled=false");
    assert_eq!(t.map.route(), "/arrows");
}
