//! What can take something that is shared: our apps, what people have written in files, and actions of ours. See
//! `SHARE.md`.

use std::path::{Path, PathBuf};

use byo_kit::folders;
use byo_kit::types::{FOLDER, TEXT};
use byo_kit::uri;
use serde::Deserialize;

use crate::content::{Content, Given, LINK};

/// Longer text can't be an argument of a program.
const MOST_WORDS: usize = 100_000;

/// What a word of a command can have in it
const PATH: &str = "{path}";

/// A file that says how to share with something
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct Definition {
    target: Written,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct Written {
    name: String,
    /// Names for an `icon`
    icon: Option<String>,
    /// The MIME types that it takes. Some ways only make sense for a few, which is what there is without it.
    #[serde(default)]
    types: Vec<String>,
    /// It is only there if there is such a program.
    requires: Option<String>,
    /// People have to turn it on first.
    #[serde(default)]
    off: bool,
    /// An installed app that opens files and links, by the name of its `.desktop` file
    app: Option<String>,
    /// The program for mail
    #[serde(default)]
    mail: bool,
    /// An address with `{text}`, `{url}` and `{title}` in it
    url: Option<String>,
    /// A program and its arguments, which can have `{path}` in them, too
    command: Option<Vec<String>>,
    /// The program reads the text from its stdin.
    #[serde(default)]
    stdin: bool,
}

/// How something is given to a target
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    /// One of our apps gets `!share`. This is its `application`.
    Share(String),
    /// An app opens it, and knows nothing about sharing.
    Open(String),
    Mail,
    /// A connected device or person, as `byo-transfer` wants it
    Send(String),
    /// `byo-transfer` makes a link for those without BYO/OS.
    WebLink,
    /// Keep a folder in common with other devices or people, with `byo-folders`
    ShareFolder,
    Address(String),
    Command {
        words: Vec<String>,
        has_stdin: bool,
    },
    /// One of Apple's Shortcuts
    Shortcut(String),
    Copy,
    CopyLink,
    Save,
    Print,
    Wallpaper,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// What settings call it, such as `app:byo-notes`
    pub id: String,
    pub name: String,
    /// Names for an `icon`, or `$img(…)`. Empty is that of the app, if there is one.
    pub icon: String,
    pub types: Vec<String>,
    /// It isn't shown until someone turns it on.
    pub is_off: bool,
    pub does: Does,
}

impl Target {
    /// Whether it is in the list below the apps
    pub fn is_action(&self) -> bool {
        self.id.starts_with("do:")
    }

    pub fn takes(&self, content: &Content) -> bool {
        let is_picture = |kinds: &[String]| kinds.iter().any(|k| k.starts_with("image/"));
        let files = &content.files;
        match &self.does {
            // What is copied is the link, and there is nothing else.
            Does::Copy => content.text.is_some() || !files.is_empty(),
            Does::CopyLink => content.url.is_some(),
            Does::Save => content.text.is_some() || (!files.is_empty() && !content.has_folder()),
            Does::Print => match &files[..] {
                [] => false,
                [file] if file.kind() == "application/pdf" => true,
                files => files.iter().all(|f| is_picture(&f.kinds)),
            },
            Does::ShareFolder => matches!(&files[..], [file] if file.path.is_dir()),
            Does::Wallpaper => matches!(&files[..], [file] if is_picture(&file.kinds)),
            _ => content.fit(&self.types).is_any(),
        }
    }
}

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|a| (*a).to_owned()).collect()
}

/// What we do ourselves
pub fn actions() -> Vec<Target> {
    let all = [
        ("copy", "Copy", "sf:doc.on.doc fd:edit-copy", Does::Copy),
        (
            "copy-link",
            "Copy Link",
            "sf:link fd:insert-link",
            Does::CopyLink,
        ),
        (
            "share-folder",
            "Share Folder…",
            "sf:folder.badge.person.crop fd:folder-publicshare",
            Does::ShareFolder,
        ),
        (
            "web-link",
            "Send with a Link…",
            "sf:link.badge.plus fd:insert-link",
            Does::WebLink,
        ),
        (
            "save",
            "Save to Files…",
            "sf:folder fd:document-save-as",
            Does::Save,
        ),
        (
            "print",
            "Print…",
            "sf:printer fd:document-print",
            Does::Print,
        ),
        (
            "wallpaper",
            "Set as Wallpaper",
            "sf:photo.on.rectangle fd:preferences-desktop-wallpaper",
            Does::Wallpaper,
        ),
    ];
    let all = all.into_iter().map(|(id, name, icon, does)| Target {
        id: format!("do:{id}"),
        name: name.to_owned(),
        icon: icon.to_owned(),
        types: match does {
            Does::WebLink => strings(&["*/*", FOLDER, TEXT, LINK]),
            _ => Vec::new(),
        },
        is_off: false,
        does,
    });
    all.collect()
}

/// What of Apple there is, by what people have called it
pub fn shortcuts(names: &[String]) -> impl Iterator<Item = Target> {
    names.iter().map(|name| Target {
        id: format!("shortcut:{name}"),
        name: name.clone(),
        icon: "sf:square.stack fd:system-run".into(),
        types: strings(&["*/*", TEXT, LINK]),
        // Many of them don't do anything with what they get.
        is_off: true,
        does: Does::Shortcut(name.clone()),
    })
}

/// The object that `byo-apps` makes for a `.desktop` file
fn object_of(app: &str) -> String {
    let app = app.strip_suffix(".desktop").unwrap_or(app);
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let id: String = app
        .chars()
        .map(|c| if is_fine(c) { c } else { '_' })
        .collect();
    match id.starts_with(|c: char| c.is_ascii_alphabetic()) {
        true => format!("apps:{id}"),
        false => format!("apps:a{id}"),
    }
}

impl Written {
    /// `Err` says what is wrong with it.
    fn target(self, id: &str) -> Result<Target, String> {
        if self.name.trim().is_empty() {
            return Err("it has no name".into());
        }
        let ways = [
            self.app.is_some(),
            self.mail,
            self.url.is_some(),
            self.command.is_some(),
        ];
        if ways.iter().filter(|w| **w).count() != 1 {
            return Err("it needs one of `app`, `mail`, `url` and `command`".into());
        }
        if self.stdin && self.command.is_none() {
            return Err("only a `command` has `stdin`".into());
        }
        let (usual, does) = if let Some(app) = self.app {
            (strings(&["*/*", LINK]), Does::Open(object_of(&app)))
        } else if self.mail {
            (strings(&["*/*", TEXT, LINK]), Does::Mail)
        } else if let Some(url) = self.url {
            let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
            if scheme.is_empty() || scheme.contains(['{', '/', ' ']) {
                return Err("the `url` has to begin with something like `https:`".into());
            }
            let has = |name: &str| url.contains(name);
            let usual = [("{text}", TEXT), ("{url}", LINK)];
            let usual = usual.into_iter().filter(|(name, _)| has(name));
            let usual: Vec<_> = usual.map(|(_, kind)| kind).collect();
            if usual.is_empty() {
                return Err("the `url` has neither `{text}` nor `{url}` in it".into());
            }
            (strings(&usual), Does::Address(url))
        } else {
            let words = self.command.unwrap_or_default();
            let program = words.first().filter(|w| !w.is_empty() && !w.contains('{'));
            if program.is_none() {
                return Err("the `command` begins with no program".into());
            }
            let has = |name: &str| words.iter().any(|w| w.contains(name));
            let mut usual = Vec::new();
            usual.extend(has(PATH).then_some("*/*"));
            usual.extend((has("{text}") || self.stdin).then_some(TEXT));
            usual.extend(has("{url}").then_some(LINK));
            if usual.is_empty() {
                return Err("the `command` gets nothing of what is shared".into());
            }
            let has_stdin = self.stdin;
            (strings(&usual), Does::Command { words, has_stdin })
        };
        Ok(Target {
            id: format!("file:{id}"),
            name: self.name,
            icon: self.icon.unwrap_or_default(),
            types: match self.types.is_empty() {
                true => usual,
                false => self.types,
            },
            is_off: self.off,
            does,
        })
    }
}

/// `None` if what it needs isn't there.
fn parse(id: &str, text: &str) -> Result<Option<Target>, String> {
    let written: Definition = toml::from_str(text).map_err(|e| e.to_string())?;
    let written = written.target;
    let is_there = written.requires.as_deref().is_none_or(exists);
    let target = written.target(id)?;
    Ok(Some(target).filter(|_| is_there))
}

/// Whether a program is installed
pub fn exists(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|p| p.join(program).is_file())
}

/// Where the files are, those of the person before all others
pub fn folders() -> Vec<PathBuf> {
    let shared = byo_kit::types::data_folders().into_iter().rev();
    let all = std::iter::once(folders::config()).chain(shared);
    let mut all: Vec<PathBuf> = all.map(|f| f.join("byo-os/share")).collect();
    // Those that aren't installed yet, with `cargo run`
    let own = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    all.extend(own.map(|f| f.join("targets")));
    all
}

/// All that there are. One of the person takes the place of another by the same name.
pub fn read(folders: &[PathBuf]) -> Vec<Target> {
    let mut seen = Vec::new();
    let mut targets = Vec::new();
    for folder in folders {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut files: Vec<_> = entries.map(|e| e.path()).collect();
        files.retain(|f| f.extension().is_some_and(|e| e == "toml"));
        files.sort();
        for file in files {
            let id = file.file_stem().unwrap_or_default().to_string_lossy();
            if seen.contains(&id.to_string()) {
                continue;
            }
            seen.push(id.to_string());
            let text = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            match text.and_then(|t| parse(&id, &t)) {
                Ok(target) => targets.extend(target),
                Err(e) => tracing::warn!("{}: {e}", file.display()),
            }
        }
    }
    targets
}

/// Put what is given into the place of each name, in one pass, so that nothing of it is taken for a name itself.
fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out += &rest[..start];
        rest = &rest[start..];
        let end = rest.find('}').map(|e| e + 1);
        match end.and_then(|end| Some((end, value(&rest[..end])?))) {
            Some((end, value)) => {
                out += &value;
                rest = &rest[end..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// The address to open
pub fn address(template: &str, given: &Given) -> String {
    fill(template, |name| {
        let value = match name {
            "{text}" => given.text.as_ref(),
            "{url}" => given.url.as_ref(),
            "{title}" => Some(&given.title),
            _ => return None,
        };
        Some(value.map(|v| uri::encode_part(v)).unwrap_or_default())
    })
}

/// `mailto:` for a program that writes mail
pub fn mailto(given: &Given, to: &str) -> String {
    let body = body(given);
    let fields = [("subject", &given.title), ("body", &body)];
    let fields = fields.iter().filter(|(_, text)| !text.is_empty());
    // It has lines as those of mail.
    let lines = |text: &str| text.replace("\r\n", "\n").replace('\n', "\r\n");
    let fields = fields.map(|(name, text)| format!("{name}={}", uri::encode_part(&lines(text))));
    let fields: Vec<_> = fields.collect();
    let to = uri::encode_part(to).replace("%40", "@");
    match fields.is_empty() {
        true => format!("mailto:{to}"),
        false => format!("mailto:{to}?{}", fields.join("&")),
    }
}

/// What is written in a mail
fn body(given: &Given) -> String {
    let parts = [given.text.as_deref(), given.url.as_deref()];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join("\n")
}

/// The program that writes a mail with files, which `mailto:` can't have. `None` if there is none.
pub fn mail_with_files(given: &Given, to: &str) -> Option<Vec<String>> {
    let paths = given.paths.iter().map(|p| p.to_string_lossy().into_owned());
    if cfg!(target_os = "macos") {
        // It makes a new mail with them, and can't say anything else about it.
        let words = strings(&["/usr/bin/open", "-a", "Mail"]);
        return Some(words.into_iter().chain(paths).collect());
    }
    if !exists("xdg-email") {
        return None;
    }
    let mut words = strings(&["xdg-email", "--utf8"]);
    for (option, text) in [("--subject", &given.title), ("--body", &body(given))] {
        if !text.is_empty() {
            words.extend([option.to_owned(), harmless(text)]);
        }
    }
    words.extend(paths.flat_map(|p| ["--attach".to_owned(), p]));
    words.extend((!to.is_empty()).then(|| harmless(to)));
    Some(words)
}

/// Text that isn't taken for an option, and can be an argument
fn harmless(text: &str) -> String {
    let text = text.replace('\0', "");
    match text.starts_with('-') {
        true => format!(" {text}"),
        false => text,
    }
}

/// The program and its arguments. There is no shell, so nothing in them has a meaning. A word that is about something
/// that isn't there is left out, and one with `{path}` is there for each file.
pub fn words(template: &[String], given: &Given) -> Result<Vec<String>, String> {
    let paths: Vec<_> = given.paths.iter().map(|p| p.to_string_lossy()).collect();
    let mut words = Vec::new();
    for word in template {
        let is_missing = (word.contains(PATH) && paths.is_empty())
            || (word.contains("{text}") && given.text.is_none())
            || (word.contains("{url}") && given.url.is_none())
            || (word.contains("{title}") && given.title.is_empty());
        if is_missing {
            continue;
        }
        let filled = |path: Option<&str>| {
            let filled = fill(word, |name| match name {
                "{path}" => path.map(str::to_owned),
                "{text}" => given.text.clone(),
                "{url}" => given.url.clone(),
                "{title}" => Some(given.title.clone()),
                _ => None,
            });
            match word.starts_with('{') {
                true => harmless(&filled),
                false => filled.replace('\0', ""),
            }
        };
        match word.contains(PATH) {
            true => words.extend(paths.iter().map(|p| filled(Some(p)))),
            false => words.push(filled(None)),
        }
    }
    match words.iter().map(String::len).sum::<usize>() > MOST_WORDS {
        true => Err("The text is too long.".into()),
        false => Ok(words),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(text: &str, url: &str, paths: &[&str]) -> Given {
        let some = |text: &str| Some(text.to_owned()).filter(|t| !t.is_empty());
        Given {
            title: "A & b".into(),
            text: some(text),
            url: some(url),
            paths: paths.iter().map(PathBuf::from).collect(),
        }
    }

    fn command(words: &[&str], given: &Given) -> Vec<String> {
        super::words(&strings(words), given).unwrap()
    }

    #[test]
    fn those_that_are_shipped() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("targets");
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap();
            parse("x", &text).unwrap_or_else(|e| panic!("{file:?}: {e}"));
        }
    }

    #[test]
    fn definitions() {
        let of = |text: &str| parse("a", &format!("[target]\n{text}"));
        let target = of("name = \"X\"\nurl = \"https://x.org/?t={text}\"").unwrap();
        assert_eq!(target.unwrap().types, ["text/plain"]);
        let target = of("name = \"X\"\ncommand = [\"x\", \"{path}\"]\nstdin = true").unwrap();
        assert_eq!(target.unwrap().types, ["*/*", "text/plain"]);
        let target = of("name = \"X\"\napp = \"org.x.Y.desktop\"\ntypes = [\"image/*\"]").unwrap();
        let target = target.unwrap();
        assert_eq!(target.does, Does::Open("apps:org_x_Y".into()));
        assert_eq!(target.types, ["image/*"]);
        let gone = of("name = \"X\"\nmail = true\nrequires = \"no-such-program\"").unwrap();
        assert_eq!(gone, None);
        for wrong in [
            "name = \"X\"",
            "name = \"\"\nmail = true",
            "name = \"X\"\nmail = true\napp = \"y\"",
            "name = \"X\"\nurl = \"{url}\"",
            "name = \"X\"\nurl = \"https://x.org\"",
            "name = \"X\"\ncommand = []",
            "name = \"X\"\ncommand = [\"{path}\"]",
            "name = \"X\"\ncommand = [\"x\"]",
            "name = \"X\"\ncommand = \"rm {path}\"",
            "name = \"X\"\nmail = true\nsomething = 1",
        ] {
            assert!(of(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn those_of_the_person_come_first() {
        let folder = std::env::temp_dir().join(format!("byo-share-targets-{}", std::process::id()));
        let (own, shared) = (folder.join("own"), folder.join("shared"));
        for (place, name) in [(&own, "Mine"), (&shared, "Theirs")] {
            std::fs::create_dir_all(place).unwrap();
            let text = format!("[target]\nname = \"{name}\"\nmail = true");
            std::fs::write(place.join("mail.toml"), text).unwrap();
        }
        std::fs::write(own.join("broken.toml"), "[target").unwrap();
        let found = read(&[own, shared, folder.join("none")]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].name.as_str(), found[0].id.as_str()),
            ("Mine", "file:mail")
        );
    }

    #[test]
    fn addresses() {
        let one = given("a/b {url}\n&c", "https://x.org/?a=1&b", &[]);
        assert_eq!(
            address("https://t.org/?u={url}&t={text}&{other}", &one),
            "https://t.org/?u=https%3A%2F%2Fx.org%2F%3Fa%3D1%26b&t=a%2Fb%20%7Burl%7D%0A%26c&{other}"
        );
        assert_eq!(
            address("https://t.org/?t={text}", &given("", "", &[])),
            "https://t.org/?t="
        );
        assert_eq!(
            mailto(&given("x\ny", "", &[]), "a+b@c.org"),
            "mailto:a%2Bb@c.org?subject=A%20%26%20b&body=x%0D%0Ay"
        );
        // Nobody can add something to the address.
        assert!(!mailto(&given("", "", &[]), "a@b?attach=/x").contains("?attach"));
    }

    #[test]
    fn arguments() {
        let files = given("", "", &["/a b", "/$(c)"]);
        assert_eq!(
            command(&["x", "--file={path}", "{url}", "-v"], &files),
            ["x", "--file=/a b", "--file=/$(c)", "-v"]
        );
        // It is no option of the program.
        let text = given("--delete; rm {path}", "", &[]);
        assert_eq!(
            command(&["x", "{text}", "{path}"], &text),
            ["x", " --delete; rm {path}"]
        );
        let long = given(&"a".repeat(MOST_WORDS + 1), "", &[]);
        assert!(super::words(&strings(&["x", "{text}"]), &long).is_err());
    }
}
