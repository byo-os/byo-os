//! The manual pages that are on this computer, and the program `man` that reads them. It is the same on Linux and macOS,
//! apart from what it says about the pages, of which we understand both.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, mpsc};
use std::time::Duration;

use byo_kit::component::{self, Component, list};

use crate::man;

/// Pages can be long, but nothing sensible is longer than that.
const LARGEST: u64 = 32 << 20;

/// How long `man` can take. Listing everything takes longer than a page.
const SOON: Duration = Duration::from_secs(20);
const LATER: Duration = Duration::from_secs(60);

pub static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("man"));

/// A page, such as `printf` in section `3`
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name {
    pub section: String,
    pub name: String,
}

impl Name {
    pub fn new(name: &str, section: &str) -> Self {
        Self {
            section: section.to_owned(),
            name: name.to_owned(),
        }
    }

    pub fn show(&self) -> String {
        format!("{}({})", self.name, self.section)
    }
}

/// The parts of the manual: the first letter of the sections, what is in them, and an icon
pub static PARTS: [(char, &str, &str); 11] = [
    ('1', "Commands", "sf:terminal fd:utilities-terminal"),
    (
        '8',
        "System Administration",
        "sf:wrench.and.screwdriver fd:applications-system",
    ),
    ('5', "File Formats", "sf:doc.text fd:text-x-generic"),
    ('7', "Overviews and Conventions", "sf:book fd:help-contents"),
    ('4', "Devices", "sf:cpu fd:cpu"),
    ('6', "Games", "sf:gamecontroller fd:applications-games"),
    (
        '2',
        "System Calls",
        "sf:gearshape.2 fd:applications-development",
    ),
    ('3', "Library Functions", "sf:curlybraces fd:text-x-csrc"),
    (
        '9',
        "Kernel Functions",
        "sf:gearshape fd:applications-engineering",
    ),
    ('n', "Tcl Commands", "sf:terminal fd:text-x-script"),
    ('l', "Local Pages", "sf:folder fd:folder"),
];

/// All pages, and what each is about, if that is known
#[derive(Debug, Default)]
pub struct Index {
    pages: BTreeMap<Name, String>,
    /// Those with a name, in small letters
    named: HashMap<String, Vec<Name>>,
}

impl Index {
    pub fn add(&mut self, name: Name) {
        if self.pages.contains_key(&name) {
            return;
        }
        let named = self.named.entry(name.name.to_lowercase()).or_default();
        named.push(name.clone());
        self.pages.insert(name, String::new());
    }

    /// Only of pages that are there. Returns whether there was something new.
    pub fn describe(&mut self, all: Vec<(Name, String)>) -> bool {
        let mut is_new = false;
        for (name, about) in all {
            if let Some(old) = self.pages.get_mut(&name).filter(|old| **old != about) {
                *old = about;
                is_new = true;
            }
        }
        is_new
    }

    pub fn about(&self, name: &Name) -> &str {
        self.pages.get(name).map_or("", String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Name, &str)> {
        self.pages.iter().map(|(name, about)| (name, &**about))
    }

    /// Those in a part of the manual, such as `3` with all of `3pm`
    pub fn part(&self, part: char) -> impl Iterator<Item = (&Name, &str)> {
        self.iter()
            .filter(move |(name, _)| name.section.starts_with(part))
    }

    /// The page for `ls`, `ls(1)`, `1/ls` or `1 ls`, without caring about large letters if there is none otherwise
    pub fn find(&self, text: &str) -> Option<Name> {
        let text = text.trim().trim_matches('/');
        let (name, section) = parse(text);
        let named = self.named.get(&name.to_lowercase())?;
        // The order that people look for them in
        let place = |page: &Name| {
            let first = page.section.chars().next();
            PARTS.iter().position(|(part, ..)| Some(*part) == first)
        };
        let found = named.iter().filter_map(|page| {
            let is_other = section.is_some_and(|s| page.section != s);
            // `3` can also be something in `3pm`.
            let fits = section.is_none_or(|s| page.section.starts_with(s));
            fits.then(|| {
                (
                    (page.name != name, is_other, place(page), &page.section),
                    page,
                )
            })
        });
        let found = found.min_by_key(|(key, _)| *key);
        found.map(|(_, page)| page.clone())
    }
}

/// The name and maybe the section of what someone writes
fn parse(text: &str) -> (&str, Option<&str>) {
    if let Some((name, section)) = text.strip_suffix(')').and_then(|t| t.rsplit_once('('))
        && man::is_section(section)
    {
        return (name.trim(), Some(section));
    }
    if let Some((section, name)) = text.split_once([' ', '/'])
        && man::is_section(section)
    {
        return (name.trim(), Some(section));
    }
    (text, None)
}

/// Whether we give something to `man` as the name of a page. It must not be an option or a path.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains(|c: char| c == '/' || c.is_whitespace() || c.is_control())
}

pub fn is_there() -> bool {
    component::program("man").is_some()
}

// -- Which there are ----------------------------------------------------------

/// The page in a file such as `printf.3.gz`
fn of_file(file: &str) -> Option<Name> {
    const PACKED: [&str; 6] = [".gz", ".bz2", ".xz", ".zst", ".lzma", ".Z"];
    let file = PACKED
        .iter()
        .find_map(|end| file.strip_suffix(end))
        .unwrap_or(file);
    let (name, section) = file.rsplit_once('.')?;
    (is_name(name) && man::is_section(section)).then(|| Name::new(name, section))
}

/// All in folders such as `/usr/share/man`, which have one for each section
pub fn list(folders: &[PathBuf]) -> Index {
    let mut index = Index::default();
    let read = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten();
    for folder in folders {
        for section in read(folder) {
            let name = section.file_name();
            if !name.to_string_lossy().starts_with("man") {
                continue;
            }
            for file in read(&section.path()) {
                if let Some(page) = file.file_name().to_str().and_then(of_file) {
                    index.add(page);
                }
            }
        }
    }
    index
}

/// Where the pages are
pub fn folders() -> Vec<PathBuf> {
    let said = component::program("manpath").and_then(|program| {
        let mut command = Command::new(program);
        run(command.stderr(Stdio::null()), SOON).ok()
    });
    let said = said.unwrap_or_default();
    let said = said.trim().split(':').filter(|f| f.starts_with('/'));
    let usual = [
        "/usr/share/man",
        "/usr/local/share/man",
        "/opt/homebrew/share/man",
    ];
    let mut all: Vec<PathBuf> = said.chain(usual).map(PathBuf::from).collect();
    let mut seen = HashSet::new();
    all.retain(|f| seen.insert(f.clone()));
    all
}

/// Lines such as `ls (1) - list directory contents`, or `a, b(1), c(3) - …` elsewhere
pub fn read_about(text: &str) -> Vec<(Name, String)> {
    let mut all = Vec::new();
    for line in text.lines() {
        let Some((names, about)) = line.split_once(" - ") else {
            continue;
        };
        let mut waiting = Vec::new();
        for part in names.split(',') {
            let part = part.trim();
            let (name, section) = match part.split_once('(') {
                Some((name, rest)) => (name, rest.split(')').next()),
                None => (part, None),
            };
            // `other [printf] (3)` is a page that another one stands for.
            let name = name.split_whitespace().next().unwrap_or_default();
            waiting.push(name);
            if let Some(section) = section {
                let about = about.trim();
                all.extend(
                    waiting
                        .drain(..)
                        .map(|n| (Name::new(n, section), about.to_owned())),
                );
            }
        }
    }
    all
}

/// What the pages are about, if the system has a list of that
pub fn about() -> Vec<(Name, String)> {
    let Some(mut command) = start() else {
        return Vec::new();
    };
    command.args(["-k", "."]).stderr(Stdio::null());
    run(&mut command, LATER).map_or(Vec::new(), |text| read_about(&text))
}

// -- Reading one --------------------------------------------------------------

/// The page of a name, or a file with one
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Page(Name),
    File(PathBuf),
}

/// `man`, without what people have set for their terminals
fn start() -> Option<Command> {
    let mut command = Command::new(component::program("man")?);
    for name in [
        "MANOPT",
        "MANROFFOPT",
        "MANLESS",
        "MANROFFSEQ",
        "GROFF_NO_SGR",
        "MANSECT",
    ] {
        command.env_remove(name);
    }
    command.env("MANWIDTH", man::WIDTH.to_string());
    // Otherwise, there would be neither bold nor underlined text, as this isn't a terminal.
    command.env("MAN_KEEP_FORMATTING", "1");
    for name in ["MANPAGER", "PAGER"] {
        command.env(name, "cat");
    }
    // The language is that of the person, but letters have to be UTF-8.
    let mut set = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()));
    let is_utf8 = set.next().is_some_and(|l| l.to_lowercase().contains("utf"));
    if !is_utf8 {
        let usual = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        command.env("LC_ALL", usual);
    }
    Some(command)
}

/// The page as `man` writes it, or what went wrong
pub fn read(source: &Source) -> Result<String, String> {
    let mut command = start().ok_or("man isn’t installed")?;
    match source {
        Source::Page(page) => {
            if !is_name(&page.name) || !man::is_section(&page.section) {
                return Err("There is no such page".to_owned());
            }
            command.arg(&page.section).arg(&page.name);
        }
        // It is a file for `man` because there is a slash in it.
        Source::File(path) if path.is_absolute() => {
            command.arg(path);
        }
        Source::File(_) => return Err("There is no such file".to_owned()),
    }
    command.stderr(Stdio::null());
    let text = run(&mut command, SOON)?;
    match text.trim().is_empty() {
        true => Err("The page is missing or empty".to_owned()),
        false => Ok(text),
    }
}

/// Run something that only reads, and return what it writes.
fn run(command: &mut Command, longest: Duration) -> Result<String, String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().ok_or("There is no output")?;
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let read = stdout.take(LARGEST).read_to_end(&mut data);
        let _ = tell.send(read.map(|_| data).map_err(|e| e.to_string()));
    });
    let read = told.recv_timeout(longest);
    // It has written everything, or takes too long.
    let _ = child.kill();
    let _ = child.wait();
    let data = read.map_err(|_| "It took too long".to_owned())??;
    Ok(String::from_utf8_lossy(&data).into_owned())
}
