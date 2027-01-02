use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const FAMILIES: &str = "family\\tstyles\\tweights\\taxes\\tcategory\\tflags\\tscripts\\tfrom\\tadded\\tpath\\tindex\\n\
    Fira Code\\t5\\t300-700\\t\\tmonospace\\t\\tLatn Grek Cyrl\\tbyo\\t0\\t/f/FiraCode.ttf\\t0\\n\
    Inter\\t18\\t100-900\\topsz wght\\tsans-serif\\titalic variable\\tLatn Cyrl\\tbyo\\t0\\t/f/Inter.ttf\\t0\\n\
    Lato\\t2\\t400-700\\t\\tsans-serif\\tdisabled\\tLatn\\tuser\\t0\\t/u/Lato.ttf\\t0";

const STYLES: &str = "family\\tname\\tweight\\tstretch\\tstyle\\tvariations\\tpath\\tindex\\tflags\\n\
    Inter\\tThin\\t100\\t100\\tnormal\\twght 100\\t/f/Inter.ttf\\t0\\t\\n\
    Inter\\tRegular\\t400\\t100\\tnormal\\twght 400\\t/f/Inter.ttf\\t0\\t\\n\
    Inter\\tItalic\\t400\\t100\\titalic\\twght 400\\t/f/Inter-Italic.ttf\\t0\\t";

const AXES: &str = "tag\\tname\\tmin\\tmax\\tdefault\\tflags\\n\
    opsz\\tOptical size\\t14\\t32\\t14\\t\\n\
    wght\\tWeight\\t100\\t900\\t400\\t\\n\
    GRAD\\tGrade\\t0\\t1\\t0\\thidden";

struct Test(Book, Box<dyn Fn() -> String>, bool);

impl Test {
    /// With a few fonts in the list
    fn new() -> Self {
        let (out, take) = test_out();
        let mut t = Self(Book::new(out), Box::new(take), true);
        let out = t.send("!resize 0 body width=1000 +opener apps:opener");
        has(&out, "+app-window w title=\"Font Book\"");
        let out = t.send("+font-library fonts:all version=1");
        has(&out, "?fonts 1 fonts:all limit=10000");
        let out = t.send(&format!(".fonts 1 count=3 total=3 text=\"{FAMILIES}\""));
        // Something is shown from the start.
        has(&out, "?font 2 fonts:all family=\"Fira Code\"");
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.2 &= self.0.command(command);
        }
        (self.1)()
    }

    /// Choose Inter, and answer what it asks.
    fn choose(&mut self) -> String {
        self.send("!range 0 list first=0 last=20");
        let out = self.send("!select 0 list selected=1 current=1");
        has(&out, "?font 3 fonts:all family=Inter");
        self.send(&format!(
            ".font 3 family=Inter category=sans-serif scripts=\"Latn Cyrl\" from=byo \
             file=\"/f/Inter.ttf\" glyphs=2900 installed designer=\"Someone\" \
             axes=\"{AXES}\" text=\"{STYLES}\""
        ))
    }
}

fn has(out: &str, part: &str) {
    assert!(out.contains(part), "{part} isn't in {out}");
}

#[test]
fn lists_of_fonts() {
    let mut t = Test::new();
    let out = t.send("!range 0 list first=0 last=20");
    has(&out, "content=\"Fira Code\"");
    has(&out, "font-family='\"Inter\"'");
    has(&out, "content=Disabled");
    assert!(!out.contains("'\"Lato\"'"), "nobody finds it: {out}");

    // The sidebar has nine kinds, and then the languages that there are.
    has(
        &t.send("!select 1 kinds selected=5"),
        "@list-view list count=1",
    );
    has(&t.send("!select 2 kinds selected=1"), "content=Lato");
    let out = t.send("!select 3 kinds selected=11");
    has(&out, "content=\"Fira Code\"");
    assert_eq!(t.0.kind, "in Grek");
    // The heading above them is only on the way.
    t.send("!select 4 kinds selected=10");
    has(
        &t.send("!select 5 kinds selected=9"),
        ".select kinds selected=8",
    );
    assert_eq!(t.0.kind, "symbols");
    t.send("!select 6 kinds selected=9");
    assert_eq!(t.0.kind, "in Latn");
    t.send("!select 7 kinds selected=2");
    has(
        &t.send("!select 8 kinds selected=9"),
        ".select kinds selected=2",
    );
    assert_eq!(t.0.kind, "recent");
    t.send("!select 9 kinds selected=0");
    has(
        &t.send("!input 0 find value=inte"),
        "@list-view list count=1",
    );
    assert!(t.2);
}

#[test]
fn samples_and_axes() {
    let mut t = Test::new();
    let first = t.choose();
    let out = &first;
    // The regular style is shown from its file, whatever else has this name.
    has(out, "+font font");
    has(out, "path=\"/f/Inter.ttf\" index=0");
    has(out, "font-family=\"$font(font");
    has(out, "The quick brown fox");
    has(
        out,
        "+slider axis-0 label=\"Optical size\" min=14 max=32 step=0.1 value=14",
    );
    has(out, "font-variation-settings=\"wght 400\"");
    assert!(!out.contains("Grade"), "{out}");

    let out = t.send("!input 1 axis-1 value=350");
    has(&out, "font-weight=350 font-variation-settings=\"wght 350\"");
    let out = t.send("!input 2 axis-0 value=20");
    has(&out, "font-variation-settings=\"opsz 20, wght 350\"");
    // Each style comes from its file.
    has(&first, "path=\"/f/Inter-Italic.ttf\"");
    // A line of the specimen chooses its style.
    has(&first, "content=\"Thin · 100\"");
    t.send("!pointerdown 0 pick-2 button=0");
    assert_eq!(t.0.style, 2);

    has(&first, "content=Aa");
    has(&first, "ABCDEFGHIJKLM NOPQRSTUVWXYZ");
    has(&first, "абвгдеёжзийклмноп");
    has(&first, "content=0123456789");
    has(&t.send("!press 0 do-show"), "?open ");
    // It isn't one of the user.
    has(&t.send("!press 1 do-remove"), "!ack press 1 handled=false");
}

#[test]
fn pangrams() {
    let mut t = Test::new();
    t.choose();
    let out = t.send("!keydown 0 body key=4 mod-ctrl");
    has(&out, "?glyphs ");
    has(
        &out,
        "content=\"The quick brown fox jumps over the lazy dog\"",
    );
    has(&out, "Russian");
    assert!(!out.contains("Greek"), "it has no such letters: {out}");
    has(&t.send("!input 0 size value=100"), "font-size=100");
    has(&t.send("!press 0 do-next"), "Sphinx of black quartz");
    // Now it is known which letters there are.
    let letters: String = ('a'..='z')
        .chain('A'..='Z')
        .map(|c| format!("\\n{:04X}\\tX", u32::from(c)))
        .collect();
    let seq = t.0.next;
    let out = t.send(&format!(
        ".glyphs {seq} count=52 text=\"code\\tname{letters}\""
    ));
    assert!(!out.contains("Russian"), "{out}");
    has(&out, "Dutch");
    assert!(!out.contains("Polish"), "{out}");
    has(&t.send("!change 0 reading value=own"), "+text-field own ");
    has(&t.send("!input 1 own value=Hamburg"), "content=Hamburg");
    has(&t.send("!press 1 do-next"), "The quick brown fox");
}

#[test]
fn a_grid_of_fonts() {
    let mut t = Test::new();
    let out = t.send("!press 0 do-grid");
    has(&out, "-list-view list");
    has(&out, "+grid-view grid");
    has(&out, ".set set-view value=grid");
    let out = t.send("!range 0 grid first=0 last=20");
    has(&out, "content=Aa");
    has(&out, "content=\"18 styles\"");
    has(&t.send("!press 1 do-larger"), ".set set-size value=80");
    let out = t.send("!change 0 shows value=pangram");
    has(&out, ".set set-grid value=pangram");
    has(&out, "The quick brown fox");
    t.send("!change 1 shows value=own");
    has(
        &t.send("!input 0 own-list value=Hamburg"),
        "content=Hamburg",
    );

    // One click shows it next to the grid, two instead of it.
    t.send("!select 0 grid selected=1 current=1");
    assert!(t.0.has_list());
    has(
        &t.send("!open 0 grid index=1"),
        "@navigation-view pages panes=content",
    );
    assert_eq!(t.0.family(), Some("Inter"));
    t.send("!press 2 do-back");
    assert!(t.0.has_list());
    // The list has a sample of its own.
    has(&t.send("!keydown 0 body key=1 mod-ctrl"), "-grid-view grid");
    assert_eq!(t.0.shows, ["name", "own"]);
    t.send("!change 2 set-view value=grid !change 3 set-size value=32");
    assert!(t.0.is_grid);
    assert_eq!(t.0.card, 0);
}

#[test]
fn characters() {
    let mut t = Test::new();
    t.choose();
    let out = t.send("!change 0 tab value=characters");
    has(&out, "?glyphs 6 fonts:all family=Inter");
    let glyphs = "code\\tname\\n0041\\tLATIN CAPITAL LETTER A\\n00E9\\tLATIN SMALL LETTER E WITH ACUTE\\n\
         2192\\tRIGHTWARDS ARROW";
    t.send("!range 0 glyphs first=0 last=50");
    let out = t.send(&format!(".glyphs 6 count=3 text=\"{glyphs}\""));
    has(&out, "+grid-view glyphs count=3");
    has(&out, "content=é");
    let out = t.send("!select 1 glyphs selected=1 current=1");
    has(&out, "LATIN SMALL LETTER E WITH ACUTE");
    has(&out, "U+00E9");
    let out = t.send("!press 0 do-copy seat=c:s");
    has(&out, "+clipboard copied seat=c:s");
    has(&out, "label=Copied");
    has(&t.send("?paste 0 copied type=\"text/plain\""), "text=é");
    has(&t.send("-clipboard copied"), "label=Copy");
    for (query, count) in [
        ("arrow", 1),
        ("U+e9", 1),
        ("A", 1),
        ("latin a", 1),
        ("letter", 2),
    ] {
        t.send(&format!("!input 0 find-glyph value=\"{query}\""));
        assert_eq!(t.0.glyphs_shown.len(), count, "{query}");
    }
}

#[test]
fn files_are_shown_and_installed() {
    let mut t = Test::new();
    let out = t.send("!open 0 main paths=\"/d/New.ttf\n/d/Other.otf\"");
    has(&out, "?font 3 fonts:all path=\"/d/New.ttf\"");
    let styles = "family\\tname\\tweight\\tpath\\tindex\\nNew\\tRegular\\t400\\t/d/New.ttf\\t0";
    let out = t.send(&format!(
        ".font 3 family=New category=serif scripts=Latn file=\"/d/New.ttf\" glyphs=9 text=\"{styles}\""
    ));
    has(&out, "label=\"Install 2 Files\"");
    has(&t.send("!change 0 file value=1"), "path=\"/d/Other.otf\"");
    t.send("!change 1 file value=0");
    let seq = t.0.next;
    t.send(&format!(
        ".font {seq} family=New category=serif scripts=Latn file=\"/d/New.ttf\" glyphs=9 text=\"{styles}\""
    ));
    let out = t.send("!press 0 do-install");
    has(&out, "fonts:all paths=\"/d/New.ttf\\n/d/Other.otf\"");
    let seq = t.0.next;
    let out = t.send(&format!(
        ".install {seq} count=1 families=New errors=\"Other.otf: This file isn’t a font\""
    ));
    has(&out, "fonts:all family=New");
    has(&out, "Other.otf: This file isn’t a font");
}

#[test]
fn removing_asks_first() {
    let mut t = Test::new();
    t.send("!select 0 list selected=2 current=2");
    let styles = "family\\tname\\tweight\\tpath\\tindex\\nLato\\tRegular\\t400\\t/u/Lato.ttf\\t0";
    let out = t.send(&format!(
        ".font 3 family=Lato category=sans-serif scripts=Latn from=user disabled installed \
         file=\"/u/Lato.ttf\" glyphs=9 text=\"{styles}\""
    ));
    has(&out, "label=Enable");
    has(&t.send("!press 0 do-toggle"), "?enable ");
    has(&t.send("!press 1 do-remove"), "Move “Lato” to the Trash?");
    let out = t.send("!press 9 sure button=cancel");
    has(&out, "-alert sure");
    assert!(!out.contains("?remove"), "{out}");
    t.send("!press 2 do-remove");
    let out = t.send("!press 3 sure button=remove");
    has(&out, "?remove ");
    // It is gone afterwards.
    let out = t.send("@font-library fonts:all version=2");
    has(&out, "family=Lato");
    let seq = t.0.next;
    t.send(&format!(".font {seq} error=\"This font isn’t installed\""));
    assert_eq!(t.0.chosen, None);
}

#[test]
fn undoing_and_sharing() {
    let mut t = Test::new();
    let out = t.choose();
    has(&out, "label=Share…");
    let out = t.send("!press 0 do-share seat=c:s");
    has(&out, "+share share parent=w paths=");
    has(&out, "/f/Inter-Italic.ttf\\n/f/Inter.ttf");
    has(&t.send("!done 0 share"), "-share share");
    let out = t.send("!pointerdown 0 left button=2 target=item-1 client-x=1 client-y=2");
    has(&out, "+popup popup x=1 y=2");
    // It is one of ours.
    has(
        &out,
        "+menu-item pop-remove label=\"Move to Trash\" disabled",
    );

    has(&t.send("!activate 0 menu-undo"), "handled=false");
    t.0.remove("Lato".into(), false);
    let seq = t.0.next;
    has(&(t.1)(), &format!("?remove {seq} fonts:all family=Lato"));
    has(&t.send(&format!(".remove {seq}")), "Undo Move to Trash");
    has(
        &t.send("!keydown 0 body key=z mod-ctrl target=own"),
        "handled=false",
    );
    let out = t.send("!activate 1 menu-undo");
    let seq = t.0.next;
    has(&out, &format!("?restore {seq} fonts:all family=Lato"));
    has(&t.send(&format!(".restore {seq}")), "Redo Move to Trash");
    assert_eq!(t.0.family(), Some("Lato"));
    has(&t.send("!activate 2 menu-redo"), "?remove ");
}

#[test]
fn narrow_windows_begin_with_the_list() {
    let (out, take) = test_out();
    let mut t = Test(Book::new(out), Box::new(take), true);
    t.send("!resize 0 body width=400 +font-library fonts:all version=1");
    let out = t.send(&format!(".fonts 1 count=3 total=3 text=\"{FAMILIES}\""));
    assert!(!out.contains("?font "), "{out}");
    assert_eq!(t.0.chosen, None);
}

#[test]
fn narrow_windows_have_one_thing_at_a_time() {
    let mut t = Test::new();
    let out = t.send("!resize 1 body width=400");
    has(&out, "@navigation-view pages panes=content");
    has(&out, "+select kind");
    let list = "@navigation-view pages panes=sidebar";
    has(&t.send("!press 1 do-back"), list);
    let out = t.choose();
    has(&out, "+text name");
    // With a swipe
    has(&t.send("!back 0 pages"), list);
    t.send("!close 0 w");
    assert!(!t.2);
}

#[test]
fn fonts_have_an_address() {
    let mut t = Test::new();
    t.choose();
    assert_eq!(t.0.route(), "/all/Inter");
    for route in ["/all", "/all/Inter"] {
        let out = t.send(&format!("!navigate 0 split route=\"{route}\""));
        has(&out, "!ack navigate 0 handled=true");
        assert_eq!(t.0.route(), route);
    }
    for wrong in ["/nothing", "/all/Nothing", "all"] {
        let out = t.send(&format!("!navigate 1 split route=\"{wrong}\""));
        has(&out, "!ack navigate 1 handled=false");
        assert_eq!(t.0.route(), "/all/Inter");
    }
}

#[test]
fn fonts_are_shown_as_they_are_written() {
    let mut t = Test::new();
    let out = t.choose();
    // Latin letters would lie on their side in an interface for Mongolian.
    has(
        &out,
        "+scroll-view pane-specimen-scroll class=\"w-full flex-1 min-h-0 flow-horizontal\"",
    );
    let mut details = t.0.details.clone().unwrap();
    details.scripts = vec!["Latn".to_owned(), "Mong".to_owned()];
    assert_eq!(draw::flow(&t.0, &details, "pane-specimen"), "flow-auto");
}
