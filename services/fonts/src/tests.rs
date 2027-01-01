use std::fs;
use std::io::Cursor;

use byo_kit::out::test_out;

use super::*;
use crate::face::Style;
use crate::library::Owner;

fn assets() -> PathBuf {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts").into()
}

fn read(name: &str) -> Vec<u8> {
    fs::read(assets().join(name)).unwrap()
}

fn style(name: &str) -> Style {
    let mut all = face::styles(&mut Cursor::new(read(name))).unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0).1
}

/// An empty folder that is gone afterwards
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("byo-fonts-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn folders(&self) -> Folders {
        Folders {
            user: self.0.join("fonts"),
            disabled: self.0.join("disabled"),
            trash: self.0.join("Trash"),
            others: vec![(assets(), Owner::Byo)],
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn what_fonts_are_like() {
    for (file, family, category) in [
        ("Comfortaa-Light.ttf", "Comfortaa", "sans-serif"),
        ("DMSerifText-Regular.ttf", "DM Serif Text", "serif"),
        ("DMSerifText-Italic.ttf", "DM Serif Text", "serif"),
        ("Felipa-Regular.ttf", "Felipa", "handwriting"),
        ("Tangerine-Bold.ttf", "Tangerine", "handwriting"),
        ("Inter.ttf", "Inter", "sans-serif"),
        ("Inter-Italic.ttf", "Inter", "sans-serif"),
        ("Nunito.ttf", "Nunito", "sans-serif"),
        ("VendSans-MediumItalic.ttf", "Vend Sans", "sans-serif"),
        (
            "LiberationSans-Regular.ttf",
            "Liberation Sans",
            "sans-serif",
        ),
        ("LiberationSerif-Bold.ttf", "Liberation Serif", "serif"),
        ("SourceSerif4.ttf", "Source Serif 4", "serif"),
        ("LiberationMono-Regular.ttf", "Liberation Mono", "monospace"),
        ("FiraCode-Regular.ttf", "Fira Code", "monospace"),
        ("GeistMono.ttf", "Geist Mono", "monospace"),
        ("JetBrainsMono.ttf", "JetBrains Mono", "monospace"),
        ("symbols/ByoSymbols.ttf", "BYO Symbols", "symbols"),
    ] {
        let style = style(file);
        assert_eq!(
            (style.family.as_str(), style.category),
            (family, category),
            "{file}"
        );
    }
}

#[test]
fn styles_and_scripts() {
    let light = style("Comfortaa-Light.ttf");
    assert_eq!((light.name.as_str(), light.weight), ("Light", (300, 300)));
    assert!(light.axes.is_empty() && !light.is_italic);
    let italic = style("VendSans-BoldItalic.ttf");
    assert_eq!((italic.weight, italic.is_italic), ((700, 700), true));

    let inter = style("Inter.ttf");
    assert_eq!(inter.weight, (100, 900));
    let axis = |tag: &str| inter.axes.iter().find(|a| a.tag == tag).unwrap();
    let (weight, size) = (axis("wght"), axis("opsz"));
    assert_eq!(
        (weight.min, weight.default, weight.max),
        (100.0, 400.0, 900.0)
    );
    assert_eq!((size.min, size.default, size.max), (14.0, 14.0, 32.0));
    assert_eq!(inter.instances.len(), 9);
    let bold = inter.instances.iter().find(|i| i.name == "Bold").unwrap();
    assert!(bold.values.contains(&("wght".to_owned(), 700.0)));

    let has = |file: &str, scripts: &[&str]| assert_eq!(style(file).scripts, scripts, "{file}");
    has("Felipa-Regular.ttf", &["Latn"]);
    has("GeistMono.ttf", &["Latn", "Cyrl"]);
    has("Comfortaa-Regular.ttf", &["Latn", "Grek", "Cyrl"]);
    has(
        "LiberationSans-Regular.ttf",
        &["Latn", "Grek", "Cyrl", "Hebr"],
    );
}

#[test]
fn texts_and_characters() {
    let mut file = Cursor::new(read("Felipa-Regular.ttf"));
    let about = face::about(&mut file, 0).unwrap();
    let license = about.texts.iter().find(|(name, _)| *name == "license");
    assert!(license.is_some_and(|(_, text)| text.contains("Open Font License")));
    assert!(face::about(&mut file, 1).is_err());

    let glyphs = face::glyphs(&mut file, 0).unwrap();
    let a = glyphs.iter().find(|(c, _)| *c == 'A').unwrap();
    assert_eq!(a.1, "LATIN CAPITAL LETTER A");
    assert!(glyphs.is_sorted_by_key(|(c, _)| *c));
}

#[test]
fn broken_files_are_refused() {
    let font = read("Tangerine-Regular.ttf");
    assert!(face::check(&font).is_ok());
    assert!(face::check(&font[..font.len() / 2]).is_err());
    for text in [
        &b""[..],
        b"wOF2............",
        b"Not a font at all",
        b"ttcf\0\x01\0\0\xff\xff\xff\xff",
    ] {
        assert!(face::check(text).is_err());
    }
    // Whatever is wrong, it is only an error.
    let mut seed = 1u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 8) as usize
    };
    for _ in 0..300 {
        let mut font = font.clone();
        for _ in 0..8 {
            // Mostly where the tables are listed
            let at = random() % if random() % 2 == 0 { 300 } else { font.len() };
            font[at] = random() as u8;
        }
        let _ = face::check(&font);
        let _ = face::about(&mut Cursor::new(&font), 0);
    }
}

#[test]
fn installing_disabling_and_removing() {
    let folder = Folder::new("library");
    let folders = folder.folders();
    let folders = Folders {
        others: Vec::new(),
        ..folders
    };
    let mut scanner = Scanner::default();
    assert!(scanner.scan(&folders).families.is_empty());

    let file = assets().join("Felipa-Regular.ttf");
    assert_eq!(library::install(&file, &folders).unwrap(), ["Felipa"]);
    // Again changes nothing.
    library::install(&file, &folders).unwrap();
    assert_eq!(fs::read_dir(&folders.user).unwrap().count(), 1);
    let new = scanner.scan(&folders);
    let family = new.find("felipa").unwrap();
    assert_eq!((family.from(), family.is_disabled()), (Owner::User, false));
    assert_eq!(scanner.scan(&folders).version, new.version);

    // Another font in a file of the same name doesn't replace it.
    let other = folder.0.join("Felipa-Regular.ttf");
    fs::write(&other, read("Tangerine-Bold.ttf")).unwrap();
    library::install(&other, &folders).unwrap();
    assert!(folders.user.join("Felipa-Regular 2.ttf").exists());

    library::set_enabled(family, &folders, false).unwrap();
    assert!(!folders.user.join("Felipa-Regular.ttf").exists());
    let disabled = scanner.scan(&folders);
    assert_ne!(disabled.version, new.version);
    let family = disabled.find("Felipa").unwrap();
    assert!(family.is_disabled());
    library::set_enabled(family, &folders, true).unwrap();
    let enabled = scanner.scan(&folders);
    let family = enabled.find("Felipa").unwrap();
    assert!(!family.is_disabled());

    let mut removed = Removed::default();
    library::remove(family, &folders, &mut removed).unwrap();
    assert!(scanner.scan(&folders).find("Felipa").is_none());
    if !cfg!(target_os = "macos") {
        let info = folders.trash.join("info/Felipa-Regular.ttf.trashinfo");
        let info = fs::read_to_string(info).unwrap();
        assert!(info.contains("fonts/Felipa-Regular.ttf\n"), "{info}");
        assert!(folders.trash.join("files/Felipa-Regular.ttf").exists());
    }

    library::restore("Felipa", &mut removed).unwrap();
    assert!(folders.user.join("Felipa-Regular.ttf").exists());
    let info = folders.trash.join("info/Felipa-Regular.ttf.trashinfo");
    assert!(!info.exists());
    let restored = scanner.scan(&folders);
    let family = restored.find("Felipa").unwrap();
    assert!(library::restore("Felipa", &mut removed).is_err());
    // Another one has its place now.
    library::remove(family, &folders, &mut removed).unwrap();
    library::install(&file, &folders).unwrap();
    assert!(library::restore("Felipa", &mut removed).is_err());
}

/// The daemon, doing its work when it is told to
#[test]
fn pictures_of_letters_are_only_for_the_compositor() {
    let folder = Folder::new("pictures");
    let (ours, system) = (folder.0.join("ours"), folder.0.join("system"));
    fs::create_dir_all(&ours).unwrap();
    fs::create_dir_all(&system).unwrap();
    let folders = Folders {
        user: folder.0.join("user"),
        disabled: folder.0.join("disabled"),
        trash: folder.0.join("trash"),
        others: vec![(ours.clone(), Owner::Byo), (system.clone(), Owner::System)],
    };
    let mut scanner = Scanner::default();
    let before = scanner.scan(&folders).version;
    fs::write(system.join("old.pcf"), "a").unwrap();
    assert_eq!(scanner.scan(&folders).version, before);
    fs::write(ours.join("song.pcf"), "a").unwrap();
    let after = scanner.scan(&folders);
    assert!(after.version != before && after.families.is_empty());
}

struct Daemon<T> {
    fonts: Fonts,
    take: T,
    jobs: Receiver<Job>,
    looks: Receiver<Look>,
    scanner: Scanner,
    removed: Removed,
    folders: Folders,
}

fn daemon(folders: Folders) -> Daemon<impl Fn() -> String> {
    let (out, take) = test_out();
    let (job_sender, jobs) = mpsc::channel();
    let (look_sender, looks) = mpsc::channel();
    job_sender.send(Job::Scan).unwrap();
    Daemon {
        fonts: Fonts::new(out, folders.user.clone(), job_sender, look_sender),
        take,
        jobs,
        looks,
        scanner: Scanner::default(),
        removed: Removed::default(),
        folders,
    }
}

impl<T: Fn() -> String> Daemon<T> {
    fn send(&mut self, text: &str) -> String {
        for command in byo::parser::parse(text).unwrap() {
            self.fonts.command(command);
        }
        self.work()
    }

    /// Do what is waiting, and return all that was said.
    fn work(&mut self) -> String {
        while let Ok(job) = self.jobs.try_recv() {
            let state = (&mut self.scanner, &mut self.removed);
            let done = change(job, &self.folders, state, &mut |_| ());
            self.fonts.done(done);
        }
        while let Ok(next) = self.looks.try_recv() {
            self.fonts.done(look(next));
        }
        (self.take)()
    }
}

#[test]
fn requests() {
    let folder = Folder::new("requests");
    let mut daemon = daemon(folder.folders());
    let has = |out: &str, part: &str| assert!(out.contains(part), "{part} isn't in {out}");

    let out = daemon.send("");
    has(&out, "+font-library all version=");
    has(&out, "folder=");

    let out = daemon.send("?fonts 0 all category=monospace");
    has(&out, ".fonts 0 count=5 total=5");
    has(
        &out,
        "\\nGeist Mono\\t18\\t100-900\\twght\\tmonospace\\titalic variable\\tLatn Cyrl\\tbyo\\t",
    );
    has(
        &daemon.send("?fonts 1 all script=Hebr"),
        "\\nLiberation Sans\\t4\\t",
    );
    has(
        &daemon.send("?fonts 2 all text=tang"),
        "\\nTangerine\\t2\\t400-700\\t\\thandwriting",
    );
    has(
        &daemon.send("?fonts 3 all limit=2 offset=1"),
        "count=2 total=",
    );
    has(&daemon.send("?fonts 4 all from=user"), "count=0 total=0");
    has(&daemon.send("?fonts 5 other"), "error=unhandled");

    let out = daemon.send("?font 0 all family=inter");
    has(&out, "family=Inter");
    has(&out, "\\nwght\\tWeight\\t100\\t900\\t400\\t");
    has(&out, "\\nInter\\tBold\\t700\\t100\\tnormal\\twght 700\\t");
    has(&out, " installed");
    has(&daemon.send("?font 1 all family=nothing"), "error=");
    has(&daemon.send("?font 2 all path=\"x.ttf\""), "error=");
    has(&daemon.send("?font 3 all path=\"/dev/null\""), "error=");

    let out = daemon.send("?glyphs 0 all family=Felipa");
    has(&out, "count=");

    let path = assets().join("Felipa-Regular.ttf");
    let out = daemon.send(&format!(
        "?install 0 all paths=\"{}\n/none.ttf\"",
        path.display()
    ));
    has(&out, "@font-library all version=");
    has(
        &out,
        ".install 0 count=1 families=Felipa errors=\"none.ttf: ",
    );
    has(&daemon.send("?fonts 6 all from=user"), "\\nFelipa\\t1\\t");
    has(
        &daemon.send("?install 1 all paths=\"/none.ttf\""),
        ".install 1 error=",
    );
    has(&daemon.send("?install 2 all"), "error=");
    has(&daemon.send("?disable 0 all family=Felipa"), ".disable 0");
    has(&daemon.send("?remove 0 all family=Felipa"), ".remove 0");
    let out = daemon.send("?restore 0 all family=Felipa");
    assert!(
        out.contains(".restore 0") && !out.contains("error"),
        "{out}"
    );
    // The one that was turned off, and that of the desktop
    has(&daemon.send("?fonts 7 all from=user"), "\\nFelipa\\t2\\t");
    has(&daemon.send("?restore 1 all family=Felipa"), "error=");
    has(&daemon.send("?remove 2 all family=Felipa"), ".remove 2");
    has(
        &daemon.send("?remove 1 all family=Inter"),
        "error=\"“Inter” is a system font and can’t be changed\"",
    );
    has(&daemon.send("!ping 7 _"), "!ack ping 7 handled=true");
}

#[test]
fn an_installation_can_be_stopped() {
    let folder = Folder::new("stop");
    let folders = folder.folders();
    let files = [
        assets().join("Felipa-Regular.ttf"),
        assets().join("Inter.ttf"),
    ];
    let stop = AtomicBool::new(false);
    let mut tell = |count| stop.store(count == 0, Ordering::Relaxed);
    let answer = install(&files, &folders, &stop, &mut tell).unwrap();
    assert!(answer.props.contains(&val("count", "1")));
    assert!(!folders.user.join("Inter.ttf").exists());
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

fn library() -> Library {
    let folders = Folder::new(&format!("{:?}", std::thread::current().id())).folders();
    Scanner::default().scan(&folders)
}

fn limits(props: &[Prop]) -> choice::Limits {
    choice::Limits::read(props)
}

#[test]
fn lists_of_families() {
    let library = library();
    let names = |limits: &choice::Limits, category: &str, text: &str| -> Vec<String> {
        let recent = ["Nunito".to_owned(), "Gone".to_owned(), "Inter".to_owned()];
        let all = choice::entries(&library, &recent, limits, category, text);
        let all = all.into_iter().map(|e| e.family(&library).to_owned());
        all.collect()
    };
    let everything = limits(&[]);
    let all = names(&everything, "all", "");
    assert_eq!(all[..2], ["", "monospace"]);
    assert!(all.len() > 10 && all.contains(&"Felipa".to_owned()));
    assert_eq!(names(&everything, "recent", ""), ["Nunito", "Inter"]);
    assert_eq!(names(&everything, "all", "tang"), ["Tangerine"]);
    // The best is the first.
    assert_eq!(names(&everything, "all", "mono")[0], "monospace");
    assert!(names(&everything, "all", "system").starts_with(&["".into(), "monospace".into()]));

    let mono = limits(&[val("category", "monospace")]);
    let all = names(&mono, "all", "");
    assert_eq!(all[0], "");
    assert!(all.contains(&"Fira Code".to_owned()) && !all.contains(&"Inter".to_owned()));
    assert!(names(&mono, "recent", "").is_empty());
    assert_eq!(choice::label("", &mono), "System monospaced");
    assert_eq!(choice::label("", &everything), "System font");
    // One category is the same as all.
    assert_eq!(
        choice::categories(&library, &[], &mono),
        [("all", "All fonts")]
    );
    let kinds = choice::categories(&library, &["Inter".to_owned()], &everything);
    assert_eq!(kinds[1].0, "recent");
    assert!(kinds.contains(&("serif", "Serif")));
}

#[test]
fn styles_of_a_family() {
    let library = library();
    let styles = |name: &str| choice::styles(library.find(name));
    let names = |name: &str| -> Vec<String> { styles(name).into_iter().map(|s| s.name).collect() };
    assert_eq!(names("DM Serif Text"), ["Regular", "Italic"]);
    let usual = ["Regular", "Italic", "Bold", "Bold Italic"];
    assert_eq!(names("There is none"), usual);
    let inter = styles("Inter");
    // Nine weights, each also in italics
    assert_eq!(inter.len(), 18);
    let look = |weight, is_italic| choice::Look {
        weight,
        is_italic,
        stretch: 100.0,
    };
    let bold = choice::closest(&inter, look(700, true)).unwrap();
    assert_eq!(inter[bold].look, look(700, true));
    assert!(inter[bold].name.contains("Italic"));
    // Something that it doesn't have
    let felipa = styles("Felipa");
    assert_eq!(choice::closest(&felipa, look(900, true)), Some(0));
}

#[test]
fn what_an_app_says_about_a_font() {
    assert_eq!(choice::size_of(" 12,5 "), Some(12.5));
    assert_eq!(choice::size_of("0"), None);
    assert_eq!(choice::size_of("NaN"), None);
    assert_eq!(choice::size_of("many"), None);
    let old = choice::Choice::read(&[val("family", "Inter"), val("size", "12")]);
    let new = choice::Choice::read(&[val("family", "Inter"), val("size", "13")]);
    let mut choice = choice::Choice::read(&[val("family", "Lato"), val("size", "12")]);
    // It only knows of another size, not that someone has chosen another family since.
    choice.follow(&old, &new);
    assert_eq!((choice.family.as_str(), choice.size), ("Lato", 13.0));
    let some = limits(&[val("parts", "size, style"), val("sizes", "20 10 10 x")]);
    assert!(some.has("size") && some.has("style") && !some.has("search"));
    assert_eq!(some.sizes, [10.0, 20.0]);
    let mut text = Vec::new();
    choice::put_family(&mut text, "a", "Fira Code", &some);
    assert_eq!(
        text,
        [val("class", "a"), val("font-family", "\"Fira Code\"")]
    );
}

#[test]
fn what_is_remembered() {
    let mut saved = Saved::read("place 10 20.5\nrecent Inter\nrecent Fira Code\nother x\n");
    assert_eq!(saved.place, Some((10.0, 20.5)));
    assert!(saved.note("Fira Code") && !saved.note("Fira Code"));
    assert_eq!(saved.recent, ["Fira Code", "Inter"]);
    assert_eq!(Saved::read(&saved.write()), saved);
}

#[test]
fn a_well_and_the_panel() {
    let folder = Folder::new("well");
    let mut t = daemon(folder.folders());
    t.fonts.pickers.start(Saved::default());
    let out = t.send("!resize 0 font-screen width=1200 height=800");
    has(&out, "#claim font-well");
    has(&out, "+font-library all");
    t.send("+window-info w:a_1-info window=app:one active");
    let well = "kind=font-well label=Letters family=Inter size=12";
    let out = t.send(&format!("?expand 0 app:a {well}"));
    has(&out, "+view f1-root");
    has(&out, "content=Inter");
    has(&out, "font-family='\"Inter\"'");
    let out = t.send("!click 0 f1-root seat=c:s");
    has(&out, "skin-font-well-active");
    has(&out, "?measure 1 w:a_1-root");
    let out = t.send(".measure 1 x=100 y=100 width=400 height=300");
    has(&out, "+app-window f2-board title=Letters");
    has(&out, "x=510 y=100");
    has(&out, "parent=app:one");
    has(&out, "+list-view f2-list");
    has(&out, "+select f2-style");
    lacks(&out, ".reveal");
    let out = t.send("!activate 0 f2-board seat=c:s");
    has(&out, ".focus f2-search-0 seat=c:s");
    // The list knows how high it is now.
    let out = t.send("!range 0 f2-list first=0 last=19");
    has(&out, ".reveal f2-list index=");

    t.send("!input 0 f2-search-0 value=fira");
    let out = t.send("!keydown 0 f2-search key=ArrowDown");
    has(
        &out,
        "!change 0 app:a family=\"Fira Code\" size=12 weight=400 style=Regular",
    );
    has(&out, "content=\"Fira Code\"");
    // The app says what it was told, which changes nothing.
    let out = t.send(&format!(
        "?expand 1 app:a {} weight=400",
        well.replace("Inter", "\"Fira Code\"")
    ));
    lacks(&out, "f2-");

    // A size that is typed
    let out = t.send("!input 1 f2-size value=\"1\" !input 2 f2-size value=\"15.\"");
    has(&out, "!input 1 app:a family=\"Fira Code\" size=15");
    has(&out, "value=15.");
    has(
        &t.send("!change 0 f2-size value=\"15.\""),
        "!change 1 app:a",
    );
    lacks(&t.send("!change 1 f2-size value=15"), "app:a");
    has(&t.send("!keydown 1 f2-size-box key=ArrowUp"), "size=16");
    has(&t.send("!change 2 f2-step value=17"), "size=17");
    has(&t.send("!select 0 f2-sizes selected=0 current=0"), "size=9");

    // Another well takes it over, and what was used is remembered.
    t.send("?expand 2 app:b kind=font-well family=Gone parts=size category=monospace");
    let out = t.send("!keydown 2 f3-root key=Enter");
    has(&out, "@app-window f2-board");
    lacks(&out, "!close");
    assert_eq!(t.fonts.pickers.known.saved.recent, ["Fira Code"]);
    let out = t.send("!keydown 3 f2-body key=Escape");
    has(&out, "-app-window f2-board");
    has(&t.send("!click 1 f3-root"), "?measure 2");
    let out = t.send(".measure 2 error=unhandled -window-info w:a_1-info");
    has(&out, "-app-window f4-board");
    t.send("-font-well app:a -font-well app:b");
}

#[test]
fn a_dialog_and_a_sheet() {
    let folder = Folder::new("dialog");
    let mut t = daemon(folder.folders());
    t.send("");
    let out = t.send("?expand 0 app:d kind=font-dialog title=Body parent=w family=Inter");
    has(&out, ".expand 0 {\n}");
    has(&out, "+app-window f2-board title=Body");
    has(&out, "parent=app:w");
    // The app gets the family only if there is nothing else to choose.
    let out = t.send("?expand 1 app:d kind=font-dialog title=Body family=Inter parts=search");
    lacks(&out, "+select f2-style");
    let at = t.fonts.library.as_ref().unwrap();
    let at = at.families.iter().position(|f| f.name == "Nunito").unwrap() + 2;
    let out = t.send(&format!("!select 0 f2-list selected={at} current={at}"));
    has(&out, "!change 0 app:d family=Nunito");
    lacks(&out, "family=Nunito size=");
    // A well gets the panel, so the dialog is over.
    t.send("?expand 2 app:w kind=font-well");
    has(&t.send("!click 0 f3-root"), "!close 0 app:d");
    let out = t.send("-font-dialog app:d");
    lacks(&out, "-app-window");
    has(&t.send("-font-well app:w"), "-app-window f2-board");

    let out = t.send("?expand 3 app:m kind=font-dialog modal parent=w family=Inter size=20");
    has(&out, "+app-window f4-window title=Fonts");
    has(&out, "parent=app:w modal sheet");
    has(&out, "+button f4-choose");
    let out = t.send(&format!("!select 1 f4-list selected={at} current={at}"));
    has(&out, "!change 1 app:m family=Nunito size=20");
    let out = t.send("!keydown 0 f4-body key=Enter");
    has(&out, "!select 0 app:m family=Nunito size=20 weight=400");
    has(&t.send("!press 0 f4-cancel"), "!close 1 app:m");
    t.send("-font-dialog app:m");
}

#[test]
fn the_dialog_of_the_platform() {
    let folder = Folder::new("platform");
    let mut t = daemon(folder.folders());
    t.send("+native-widgets c:w types=\"font-dialog no-monospaced\"");
    let well = "kind=font-well label=Letters family=Inter size=12";
    t.send(&format!("?expand 0 app:a {well}"));
    let out = t.send("!click 0 f1-root seat=c:s");
    has(
        &out,
        "+native-dialog f2-board kind=font title=Letters family=Inter size=12 weight=400 modeless",
    );
    let out = t.send("!change 0 f2-board family=\"Nunito\" size=15 weight=700 italic");
    has(
        &out,
        "!change 0 app:a family=Nunito size=15 weight=700 italic",
    );
    has(
        &out,
        "+native-dialog f2-board kind=font title=Letters family=Nunito size=15",
    );
    // It has too much for one that only wants a family, and doesn't know which ones are monospaced.
    t.send("?expand 1 app:b kind=font-well family=Inter parts=search");
    let out = t.send("!click 1 f3-root");
    has(&out, "-native-dialog f2-board");
    has(&out, "+app-window f4-board");
    has(&t.send("!click 2 f3-root"), "-app-window f4-board");
    t.send("?expand 2 app:c kind=font-well category=monospace");
    has(&t.send("!click 3 f5-root"), "+app-window f6-board");
    t.send("!close 0 f6-board");

    let out = t.send("?expand 3 app:m kind=font-dialog modal parent=w family=Inter size=20");
    has(
        &out,
        "+native-dialog f7-window kind=font title=Fonts family=Inter size=20 weight=400",
    );
    has(&out, "parent=app:w");
    let out = t.send("!select 0 f7-window family=Nunito size=21 weight=400");
    has(
        &out,
        "!select 0 app:m family=Nunito size=21 weight=400 style=Regular",
    );
    has(&t.send("!close 1 f7-window"), "!close 0 app:m");

    // Only families
    t.send("@native-widgets c:w types=font-family-dialog");
    let out = t.send("!click 4 f3-root");
    has(
        &out,
        "kind=font title=Fonts family=Inter only-family modeless",
    );
    let out = t.send("!select 1 f8-board family=Nunito");
    has(&out, "!change 1 app:b family=Nunito\n");
    has(&out, "-native-dialog f8-board");
}

#[test]
fn a_view_with_fonts() {
    let folder = Folder::new("view");
    let mut t = daemon(folder.folders());
    // Before anything was read
    for command in byo::parser::parse("?expand 0 app:v kind=font-view family=Inter").unwrap() {
        t.fonts.command(command);
    }
    has(&(t.take)(), "+view f1-root");
    let out = t.work();
    has(&out, "+font-library all");
    has(&out, "+select f1-category");
    has(&out, "+list-item f1-item-3");
    let out = t.send("!change 0 f1-category value=monospace");
    has(&out, "content=\"Geist Mono\"");
    lacks(&out, "content=Nunito");
    let out = t.send("!input 0 f1-search-0 value=zzz");
    has(&out, "No fonts");
    has(&out, "-list-view f1-list");
    // What the app chooses can be seen.
    let out = t.send("?expand 1 app:v kind=font-view family=Nunito");
    has(&out, "+text-field f1-search-1");
    has(&out, "+list-view f1-list");
    has(
        &t.send(".focus app:v seat=c:s"),
        ".focus f1-search-1 seat=c:s",
    );
    has(&t.send("!ping 0 _"), "!ack ping 0 handled=true");
}

#[test]
fn a_single_file_instead_of_a_folder() {
    let folder = Folder::new("single");
    let others = ["Felipa-Regular.ttf", "not there.ttf", "fonts.toml"];
    let folders = Folders {
        others: others.map(|f| (assets().join(f), Owner::Byo)).to_vec(),
        ..folder.folders()
    };
    let found = Scanner::default().scan(&folders);
    let names: Vec<_> = found.families.iter().map(|f| &f.name).collect();
    assert_eq!(names, ["Felipa"]);
}
