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
            trash: self.0.join("trash"),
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

    library::remove(family, &folders).unwrap();
    assert!(scanner.scan(&folders).find("Felipa").is_none());
    if !cfg!(target_os = "macos") {
        let info = folders.trash.join("info/Felipa-Regular.ttf.trashinfo");
        let info = fs::read_to_string(info).unwrap();
        assert!(info.contains("fonts/Felipa-Regular.ttf\n"), "{info}");
        assert!(folders.trash.join("files/Felipa-Regular.ttf").exists());
    }
}

/// The daemon, doing its work when it is told to
struct Daemon<T> {
    fonts: Fonts,
    take: T,
    jobs: Receiver<Job>,
    looks: Receiver<Look>,
    scanner: Scanner,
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
        folders,
    }
}

impl<T: Fn() -> String> Daemon<T> {
    fn send(&mut self, text: &str) -> String {
        for command in byo::parser::parse(text).unwrap() {
            self.fonts.command(command);
        }
        while let Ok(job) = self.jobs.try_recv() {
            let done = change(job, &self.folders, &mut self.scanner, &mut |_| ());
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
    has(
        &daemon.send("?remove 1 all family=Inter"),
        "error=\"Inter belongs to the system\"",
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
