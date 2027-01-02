use std::path::Path;
use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::component::Way;
use byo_kit::out::test_out;

use super::*;

const WELCOME_PAGE: &str = "<!-- 1 | sf:hand.wave | start -->
# Welcome
Everything begins here. See [Notes](help:notes#new-note), [settings](byo-settings:dock)
or [nothing](help:gone).
## Windows
Drag them by their title bar.
";

const NOTES: &str = "<!-- org.byo.Notes | org.byo.Notes | markdown, write -->
# Notes
Notes keeps what you write in folders.

## New Note

- Press the *plus* button.
- Start to write.

| Keys | |
|---|---|
| Ctrl+N | New note |

## Folders
Something about folders.

## Search
Find a zebra.
";

fn topics() -> Vec<Topic> {
    let topics = [("notes", NOTES), ("welcome", WELCOME_PAGE)];
    pages::sorted(
        topics
            .map(|(name, text)| pages::read(name, text).unwrap())
            .into(),
    )
}

fn index() -> Index {
    let mut index = Index::default();
    for (name, section) in [
        ("ls", "1"),
        ("printf", "3"),
        ("printf", "1"),
        ("X", "7"),
        ("pm", "3pm"),
    ] {
        index.add(Name::new(name, section));
    }
    index.describe(manual::read_about(
        "ls (1)               - list directory contents\nprintf (3) - formatted output conversion",
    ));
    index
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    asked: Receiver<Ask>,
}

impl Test {
    /// Without an engine
    fn new(address: &str, has_man: bool) -> Self {
        Self::with(address, has_man, false)
    }

    fn with(address: &str, has_man: bool, has_engine: bool) -> Self {
        let (out, take) = test_out();
        let (asks, asked) = mpsc::channel();
        let mut app = App::new(out, asks, topics(), has_man);
        app.has_engine = has_engine;
        app.start(address);
        Self {
            app,
            take: Box::new(take),
            asked,
        }
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn learn(&mut self, news: News) -> String {
        self.app.learn(news);
        (self.take)()
    }

    /// The page that was asked for
    fn read(&self) -> Option<(u64, Source)> {
        let asked = self.asked.try_iter().filter_map(|ask| match ask {
            Ask::Read(number, source) => Some((number, source)),
            Ask::Index => None,
        });
        asked.last()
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
fn pages_say_what_they_are_about() {
    let topics = topics();
    assert_eq!((&*topics[0].title, &*topics[0].app), ("Welcome", ""));
    assert_eq!(
        (&*topics[1].title, &*topics[1].app),
        ("Notes", "org.byo.Notes")
    );
    assert_eq!(topics[1].about, "Notes keeps what you write in folders.");
    assert!(pages::read("a", "# Without a first line\nText").is_none());
    assert!(pages::read("a", "<!-- 1 -->\nWithout a title").is_none());
}

/// All pages that come with BYO/OS
#[test]
fn our_pages_are_right() {
    let mut files: Vec<_> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/pages"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    let apps = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/..")).unwrap();
    let apps: Vec<_> = apps.map(|f| f.unwrap().path().join("HELP.md")).collect();
    files.extend(apps.into_iter().filter(|f| f.is_file()));
    let name = |path: &std::path::Path| {
        let of = match path.ends_with("HELP.md") {
            true => path.parent().unwrap().file_name(),
            false => path.file_stem(),
        };
        of.unwrap().to_str().unwrap().to_owned()
    };
    let topics: Vec<_> = files
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let topic = pages::read(&name(path), &text);
            topic.unwrap_or_else(|| panic!("{} isn't a page", path.display()))
        })
        .collect();
    assert!(topics.len() >= 15 && topics.iter().any(|t| t.name == WELCOME));
    let (out, _) = test_out();
    let app = App::new(out, mpsc::channel().0, topics, true);
    for topic in &app.topics {
        assert!(
            !topic.icon.is_empty() && !topic.words.is_empty(),
            "{}",
            topic.name
        );
        for rich in topic.pieces.iter().flat_map(Piece::texts) {
            for (_, address) in &rich.links {
                assert!(app.can_open(address), "{address} in {}", topic.name);
                let Some(Address::Help(name, heading)) = place::address(address) else {
                    continue;
                };
                let mut pieces = app.topic(&name).unwrap().pieces.iter();
                let is_there = pieces.any(|p| {
                    let text = p.heading().map(|(_, text)| content::anchor(text));
                    text.is_some_and(|t| t == heading)
                });
                assert!(
                    heading.is_empty() || is_there,
                    "{address} in {}",
                    topic.name
                );
            }
        }
    }
}

#[test]
fn a_page_and_its_links() {
    let mut t = Test::new("", true);
    let out = (t.take)();
    has(&out, "+app-window w title=Help");
    has(
        &out,
        "+source-item topic-title-Basics index=0 label=Basics heading",
    );
    has(&out, "+source-item topic-notes index=3 label=Notes");
    has(&out, "content=Welcome");
    let number = t.app.number;
    // Those that lead nowhere aren't links.
    has(&out, "28-33 text-accent, 35-43 text-accent\"");
    let out = t.send(&format!(
        "!click 0 prose-{number}-0-0 client-x=5 client-y=6"
    ));
    has(&out, &format!("prose-{number}-0-0 client-x=5 client-y=6"));
    let hit = format!(".text-hit 1 target=app-byo-help:text-{number}-0-0 index=30");
    let out = t.send(&hit);
    has(&out, "content=\"New Note\"");
    has(&out, "+view piece-");
    // It goes to the heading once we know where that is.
    has(&out, "?measure 2 page-3-width");
    has(&out, "?measure 3 piece-3-1");
    let out = t.send(".measure 2 x=0 y=60 width=9 height=9 .measure 3 x=0 y=200 width=9 height=9");
    has(&out, ".scroll-to page-3-scroll y=140");
    // Back to where one was
    t.send("!scroll 0 page-3-scroll scroll-x=0 scroll-y=55");
    has(&t.send("!press 0 do-previous"), "content=Welcome");
    let out = t.send("!press 1 do-next");
    has(&out, ".scroll-to page-5-scroll y=55");
    // Others open the rest.
    t.send("+opener apps:opener");
    t.app.open_address("byo-settings:dock", "c:s");
    has(&(t.take)(), "apps:opener url=byo-settings:dock");
    assert!(!t.app.open_address("javascript:alert(1)", ""));
}

#[test]
fn a_page_in_the_engine() {
    let mut t = Test::with("", true, true);
    let out = (t.take)();
    has(&out, "+web-view web html=");
    has_not(&out, "+scroll-view");
    has(&out, "<a href=\\\"byo-link:help%3A");
    // Whatever the page says, it is only followed if our own views would do that, too.
    has_not(&t.send("!link 0 web url=javascript:alert(1)"), "+");
    let out = t.send("!link 1 web url=help:org.byo.notes#new-note reason=document");
    has(&out, "New Note</h2>");
    has(&out, ".scroll-to web to=piece-1");
    t.send("!scroll 0 web scroll-x=0 scroll-y=55");
    has(&t.send("!press 0 do-previous"), "Welcome</h1>");
    has(&t.send("!press 1 do-next"), ".scroll-to web y=55");
    // Other colors, at the same place
    let out =
        t.send("+theme compositor:light current color-scheme=light fg=\"#123456\" accent=red");
    has(&out, "--fg:#123456");
    has(&out, "--accent:#2563eb");
    has(&out, ".scroll-to web y=55");
    // Finding something
    t.send("!press 2 do-find");
    has(&t.send("!input 0 find value=note"), ".find web text=note");
    has(&t.send("!found 0 web at=0 total=3"), "content=\"1 of 3\"");
    has(&t.send("!press 3 do-find-next"), ".next web");
    has(&t.send("!key 0 web key=Escape"), ".find-end web");
    // Without it, all is there as before.
    let out = t.send("!state 0 web error=no-engine");
    has(&out, "-view web-place");
    has(&out, "content=\"New Note\"");
    has(&out, "-scroll y=55");
}

#[test]
fn a_page_is_only_text() {
    let t = Test::new("", true);
    let text = "# A\n\n<script>x</script> **a *b* & [c](help:notes)** `d\"` [e](javascript:f)\n";
    let document = Document {
        title: "<b>".into(),
        note: String::new(),
        icon: String::new(),
        pieces: content::of_markdown(text),
    };
    let html = web::write(&t.app, &document);
    has(&html, "<title>&lt;b&gt;</title>");
    has(&html, "&lt;script&gt;x&lt;/script&gt;");
    has(
        &html,
        "<b>a </b><b><i>b</i></b><b> &amp; </b><a href=\"byo-link:help%3Anotes\"><b>c</b></a>",
    );
    has(&html, "<code>d&quot;</code>");
    has_not(&html, "javascript");
}

#[test]
fn finding_something_in_a_page() {
    let mut t = Test::new("help:org.byo.notes", true);
    let number = t.app.number;
    has(&t.send("!press 0 do-find"), "+text-field find");
    let out = t.send("!input 0 find value=NOTE");
    has(&out, "content=\"1 of 3\"");
    has(&out, "marks=\"0-4 bg-warning/70\"");
    has(&out, &format!(".reveal text-{number}-0-0 index=0"));
    let out = t.send("!press 1 do-find-previous");
    has(&out, "content=\"3 of 3\"");
    // It is in a table.
    has(&out, &format!(".reveal text-{number}-4-3 index=4"));
    let out = t.send("!keydown 0 body key=Escape");
    has(&out, "-view find-row");
    let out = t.send("!keydown 1 body key=c mod-ctrl mod-shift seat=c:s");
    has(&out, "+clipboard copied seat=c:s");
    let out = t.send("?paste 0 copied type=text/plain");
    has(&out, "• Press the plus button.");
}

#[test]
fn searching_everything() {
    let mut t = Test::new("", true);
    t.learn(News::Index(index()));
    let titles =
        |t: &Test| -> Vec<String> { t.app.rows().iter().map(|r| r.title.clone()).collect() };
    let out = t.send("!input 0 search value=ls");
    has(&out, "+list-view rows-found");
    has(&out, "content=\"list directory contents\"");
    assert_eq!(titles(&t)[0], "ls(1)");
    t.send("!input 1 search value=Printf(3)");
    assert_eq!(titles(&t), ["printf(3)"]);
    // Something in the text of a page
    let out = t.send("!input 2 search value=zebra");
    assert_eq!(titles(&t), ["Notes"]);
    has(&out, "content=\"Find a zebra.\"");
    has(
        &t.send("!input 3 search value=xyzzy"),
        "No results for “xyzzy”",
    );
    t.send("!input 4 search value=markdown");
    has(&t.send("!click 0 open-0"), "content=\"New Note\"");
    // The results again
    has(
        &t.send("!change 0 search value=markdown entered"),
        "+list-view rows-found",
    );
    has(&t.send("!input 5 search value=''"), "content=\"New Note\"");
}

#[test]
fn pages_of_the_manual() {
    let mut t = Test::new("man:ls", true);
    has(&(t.take)(), "Loading…");
    // It has to be known which there are first.
    let out = t.learn(News::Index(index()));
    has(
        &out,
        "+source-item topic-part-3 index=7 label=\"Library Functions\"",
    );
    let (number, source) = t.read().unwrap();
    assert_eq!(source, Source::Page(Name::new("ls", "1")));
    let text = "NAME\n     ls - list\n\nSEE ALSO\n     printf(1), gone(1)\n";
    assert!(t.learn(News::Read(number - 1, Ok(Vec::new()))).is_empty());
    let out = t.learn(News::Read(number, Ok(man::read(text))));
    has(&out, "content=ls(1)");
    has(&out, "content=\"list directory contents\"");
    has(&out, "spans=\"0-9 text-accent\"");
    t.app.open_address("man:printf(1)", "");
    let (number, _) = t.read().unwrap();
    let out = t.learn(News::Read(number, Err("no".into())));
    has(&out, "“printf(1)” couldn’t be opened");
    has(
        &t.send("!select 0 topics selected=7 current=7"),
        "content=pm(3pm)",
    );
    has(
        &t.send("!open 0 main url=man:gone"),
        "No Help for This Topic",
    );
}

#[test]
fn long_pages_come_bit_by_bit() {
    let mut t = Test::new("man:ls", true);
    t.learn(News::Index(index()));
    let (number, _) = t.read().unwrap();
    let text: String = (0..1000)
        .map(|i| format!("     Paragraph {i}\n\n"))
        .collect();
    let out = t.learn(News::Read(number, Ok(man::read(&text))));
    has(&out, &format!("+view piece-{number}-119 "));
    has_not(&out, &format!("+view piece-{number}-120 "));
    let size = |height| {
        format!("!resize 0 page-{number}-scroll width=9 height=600 content-height={height}")
    };
    has_not(&t.send(&size(4000)), "+view piece-");
    let out = t.send(&format!(
        "!scroll 0 page-{number}-scroll scroll-x=0 scroll-y=3000"
    ));
    has(&out, &format!("+view piece-{number}-319 "));
    // Something that is further down
    t.send("!press 0 do-find");
    let out = t.send("!input 0 find value='Paragraph 900'");
    has(&out, &format!("+view piece-{number}-900 "));
}

#[test]
fn without_man() {
    let mut t = Test::new("man:ls", false);
    t.app.installer.way = Way::Type(&manual::COMPONENT.packages[0]);
    let out = t.send("!resize 0 body width=900 height=600");
    has(&out, "+view install");
    let mut t = Test::new("", false);
    t.app.installer.way = Way::Type(&manual::COMPONENT.packages[0]);
    has(&(t.take)(), "label=\"Manual Pages\"");
    has(
        &t.send("!select 0 topics selected=5 current=5"),
        "Install man to read manual pages",
    );
}

#[test]
fn it_ends_with_its_window() {
    let mut t = Test::new("", true);
    assert!(t.app.is_needed());
    has(&t.send("!close 0 w"), "-app-window w");
    assert!(!t.app.is_needed());
}

#[test]
fn addresses() {
    let is = |text: &str| place::address(text);
    let help = |name: &str, heading: &str| Some(Address::Help(name.into(), heading.into()));
    assert_eq!(is("help:notes#new-note"), help("notes", "new-note"));
    // As those of others
    assert_eq!(is("help:///org.byo.Notes/index"), help("org.byo.Notes", ""));
    assert_eq!(is("man:/ls(1)"), Some(Address::Manual("ls(1)".into())));
    assert_eq!(is("man:git%20log"), Some(Address::Manual("git log".into())));
    assert_eq!(is("file:///a%20b.1"), Some(Address::File("/a b.1".into())));
    assert_eq!(
        is("/usr/share/man/man1/ls.1"),
        Some(Address::File("/usr/share/man/man1/ls.1".into()))
    );
    assert_eq!((is(""), is("ls"), is("data:x")), (None, None, None));
    assert_eq!(
        content::anchor("Don’t Do This, or That"),
        "dont-do-this-or-that"
    );
}

#[test]
fn going_back_and_forth() {
    let place = |name: &str| Place::Topic(name.into());
    let mut history = History::default();
    assert!(!history.can_go(-1) && !history.can_go(1));
    history.go(place("a"));
    history.note(20.0);
    history.go(place("b"));
    history.step(1);
    history.step(-1);
    let here = history.here().unwrap();
    assert_eq!((&here.place, here.at), (&place("a"), 20.0));
    history.go(place("c"));
    assert!(!history.can_go(1) && history.can_go(-1));
    for _ in 0..200 {
        history.go(place("d"));
    }
    assert!(history.can_go(-99) && !history.can_go(-100));
}

#[test]
fn which_manual_pages_there_are() {
    let folder = std::env::temp_dir().join(format!("byo-help-{}", std::process::id()));
    for (section, file) in [
        ("man1", "git-log.1.gz"),
        ("man1", "-x.1"),
        ("man1", "README"),
        ("man3", "File::Spec.3pm"),
        ("man3", "notes.txt"),
        ("de", "ls.1"),
    ] {
        std::fs::create_dir_all(folder.join(section)).unwrap();
        std::fs::write(folder.join(section).join(file), "").unwrap();
    }
    let found = manual::list(std::slice::from_ref(&folder));
    std::fs::remove_dir_all(folder).unwrap();
    let names: Vec<_> = found.iter().map(|(name, _)| name.show()).collect();
    assert_eq!(names, ["git-log(1)", "File::Spec(3pm)"]);

    let index = index();
    let find = |text: &str| index.find(text).map(|n| n.show());
    let is = |name: &str| Some(name.to_owned());
    assert_eq!(find("printf"), is("printf(1)"));
    assert_eq!(find("printf(3)"), is("printf(3)"));
    assert_eq!(find("3 printf"), is("printf(3)"));
    assert_eq!(find("LS"), is("ls(1)"));
    assert_eq!(find("pm(3)"), is("pm(3pm)"));
    assert_eq!((find("ls(2)"), find("")), (None, None));

    let about = manual::read_about("a, b(1), c(3) - do - it\nd [e] (5)  - file\nnothing\n");
    let about: Vec<_> = about
        .iter()
        .map(|(n, a)| format!("{} {a}", n.show()))
        .collect();
    assert_eq!(
        about,
        ["a(1) do - it", "b(1) do - it", "c(3) do - it", "d(5) file"]
    );
}

/// Pieces as text: what they are, how far in, and whether they are close to what is before them
fn show(pieces: &[Piece]) -> Vec<String> {
    let one = |piece: &Piece| {
        let kind = match &piece.kind {
            content::Kind::Heading(level, _) => format!("h{level}"),
            content::Kind::Text(_) => "text".to_owned(),
            content::Kind::Item(sign, _) => sign.clone(),
            content::Kind::Fixed(_) => "code".to_owned(),
            content::Kind::Rule => "rule".to_owned(),
            _ => "other".to_owned(),
        };
        let text = piece.texts().first().map_or("", |r| r.text.as_str());
        let tight = if piece.is_tight { "^" } else { "" };
        format!("{kind}{tight} {} {text}", piece.indent)
    };
    pieces.iter().map(one).collect()
}

/// As groff writes it with lines that are as long as one wants
#[test]
fn manual_with_colors() {
    let gap = " ".repeat(300);
    let long = "word ".repeat(30);
    let text = format!(
        "\x1b[4mTHING\x1b[24m(1){gap}Commands{gap}\x1b[4mTHING\x1b[24m(1)

\x1b[1mSYNOPSIS\x1b[0m
       \x1b[1mthing \x1b[22m[\x1b[4mfile\x1b[24m]
       \x1b[1mthing --help\x1b[0m

\x1b[1mOPTIONS\x1b[0m
       It has some.  They are here.

       \x1b[1m-a\x1b[22m     All of it

       \x1b[1m-b\x1b[0m
       \x1b[1m--both\x1b[0m
              Both of them.

              {long}

       •  One

   \x1b[1mExamples\x1b[0m
       For instance:

           if (x) {{
               y();
           }}

           z();

       Name         Size         Kind
       a            1            b

SEE ALSO
       \x1b[1mls\x1b[22m(1), https://x.org/a.

1.0{gap}2026{gap}\x1b[4mTHING\x1b[24m(1)
"
    );
    let pieces = man::read(&text);
    let long = format!("text 7 {}", long.trim());
    let wanted = [
        "h2 0 SYNOPSIS",
        "code 0 thing [file]\nthing --help",
        "h2 0 OPTIONS",
        "text 0 It has some.  They are here.",
        "text 0 -a",
        "text^ 7 All of it",
        "text 0 -b",
        "text^ 0 --both",
        "text^ 7 Both of them.",
        &long,
        "• 0 One",
        "h3 0 Examples",
        "text 0 For instance:",
        "code 4 if (x) {\n    y();\n}\n\nz();",
        "code 0 Name         Size         Kind\na            1            b",
        "h2 0 SEE ALSO",
        "text 0 ls(1), https://x.org/a.",
    ];
    assert_eq!(show(&pieces), wanted);
    let last = pieces.last().unwrap().texts()[0].clone();
    let links: Vec<_> = last.links.iter().map(|(r, a)| (r.clone(), &**a)).collect();
    assert_eq!(links, [(0..5, "man:ls(1)"), (7..22, "https://x.org/a")]);
    assert_eq!(last.spans, [(0..2, byo_kit::markdown::BOLD)]);
}

/// As mandoc writes it, which types letters over each other
#[test]
fn manual_from_a_typewriter() {
    let bold = |text: &str| -> String { text.chars().map(|c| format!("{c}\x08{c}")).collect() };
    let under = |text: &str| -> String { text.chars().map(|c| format!("_\x08{c}")).collect() };
    let text = format!(
        "{}\n     {} [{}]\n\n     {}      Says it\n",
        bold("NAME"),
        bold("say"),
        under("a_b"),
        bold("-v"),
    );
    let pieces = man::read(&text);
    assert_eq!(
        show(&pieces),
        [
            "h2 0 NAME",
            "text 0 say [a_b]",
            "text 0 -v",
            "text^ 8 Says it"
        ]
    );
    let first = pieces[1].texts()[0];
    let (bold, italic) = (byo_kit::markdown::BOLD, byo_kit::markdown::ITALIC);
    assert_eq!(first.spans[0], (0..3, bold));
    assert_eq!(first.spans[1], (5..6, italic));
    // Addresses that a terminal would open
    let linked = man::read("A\n     See \x1b]8;;https://x.org\x1b\\this page\x1b]8;;\x1b\\ too\n");
    assert_eq!(
        linked[1].texts()[0].links,
        [(4..13, "https://x.org".to_owned())]
    );
}

/// If it doesn't care how long lines can be
#[test]
fn manual_with_short_lines() {
    let line = "This is a line that is as long as the lines of a terminal can be";
    let text = format!("NAME\n     {line}\n     {line}\n     end.\n\n     Another one\n");
    let wanted = format!("text 0 {line} {line} end.");
    assert_eq!(
        show(&man::read(&text)),
        ["h2 0 NAME", &wanted, "text 0 Another one"]
    );
}

#[test]
fn whatever_man_writes() {
    let text = "\x1b[1mA\x1b[0m\n  \x08\x08x\n     - \n\t\x1b]8;;u\x07b\n     (1) ((1)) http:// a(1\n\x1b[";
    for end in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
        man::read(&text[..end]);
    }
    assert!(man::read("").is_empty());
}

/// Buttons for help in our apps lead to something that is there.
#[test]
fn addresses_in_programs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let topics = pages::all();
    let mut folders = vec![root.join("apps"), root.join("services")];
    let mut count = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() && name != "node_modules" && name != "target" {
                folders.push(path);
                continue;
            }
            let is_test =
                name.to_string_lossy().contains("tests") || path.ends_with("gallery/src/draw.rs");
            if path.extension().is_none_or(|e| e != "rs") || is_test {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for part in text.split("\"help:").skip(1) {
                let address = part.split('"').next().unwrap_or_default();
                // Others are put together while the program runs, or are only examples.
                if address.is_empty()
                    || address.contains(['{', ' ', '<'])
                    || path.starts_with(root.join("apps/help"))
                {
                    continue;
                }
                let (name, heading) = address.split_once('#').unwrap_or((address, ""));
                let topic = topics.iter().find(|t| t.name == name);
                let topic = topic.unwrap_or_else(|| panic!("{address} in {}", path.display()));
                let mut headings = topic.pieces.iter().filter_map(|p| p.heading());
                let is_there =
                    heading.is_empty() || headings.any(|(_, t)| content::anchor(t) == heading);
                assert!(is_there, "{address} in {}", path.display());
                count += 1;
            }
        }
    }
    assert!(count >= 10, "only {count}");
}
