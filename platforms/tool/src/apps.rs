//! `app.toml`: all that there is to say about an app, once. The `.desktop` files are made from it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use byo_kit::localized::po::Po;
use serde::Deserialize;

use crate::{Result, Workspace};

pub const FILE: &str = "app.toml";

/// Entries that no app belongs to, as they only send a message
const OTHERS: &str = "apps/launcher/entries";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct App {
    /// The name of its folder in `apps`
    #[serde(skip)]
    pub folder: String,
    pub id: String,
    pub program: String,
    pub name: String,
    #[serde(default)]
    pub generic_name: String,
    pub comment: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub icon: String,
    /// One that counts more in our desktop, see `ICONS.md`
    #[serde(default)]
    pub own_icon: String,
    #[serde(default)]
    pub accent: String,
    /// What it takes, as in `Exec` of a `.desktop` file, such as `%F` for several files
    #[serde(default)]
    pub arguments: String,
    #[serde(default)]
    pub types: Vec<String>,
    /// Of addresses, such as `mailto`
    #[serde(default)]
    pub schemes: Vec<String>,
    #[serde(default)]
    pub shares: Vec<String>,
    #[serde(default)]
    pub continues: Vec<String>,
    /// Launchers don't show it.
    #[serde(default)]
    pub hidden: bool,
    /// Whether it has a `.desktop` file
    #[serde(default = "yes")]
    pub entry: bool,
    /// It belongs to something else, such as our desktop, and isn't offered without that.
    pub part_of: Option<String>,
    /// After how many minutes it wants to be started in the background again
    pub background: Option<u32>,
    /// Those that not every app has
    pub services: Vec<String>,
    pub needs: Vec<String>,
    /// What it wants something for, which people see when they are asked for it
    #[serde(default)]
    pub reasons: BTreeMap<String, String>,
    /// Files that not every app has, see `platforms.toml`
    #[serde(default)]
    pub data: Vec<String>,
    #[serde(default)]
    pub action: Vec<Action>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub label: String,
    /// If it isn't that of the app
    pub program: Option<String>,
    #[serde(default)]
    pub arguments: String,
}

fn yes() -> bool {
    true
}

pub fn read_all(root: &Path) -> Result<Vec<App>> {
    let mut all = Vec::new();
    for folder in folders(&root.join("apps"))? {
        let file = folder.join(FILE);
        if file.is_file() {
            let mut app: App = crate::parse(&file)?;
            app.folder = name_of(&folder);
            all.push(app);
        }
    }
    Ok(all)
}

/// Everything in a folder, by name
pub fn folders(folder: &Path) -> Result<Vec<std::path::PathBuf>> {
    let wrong = |e| format!("{} can’t be read: {e}", folder.display());
    let entries = std::fs::read_dir(folder).map_err(wrong)?;
    let mut all: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    all.sort();
    Ok(all)
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What is in the files of apps, in another language
pub struct Names {
    pub language: String,
    own: Po,
    common: Option<Po>,
}

impl Names {
    pub fn all(root: &Path) -> Vec<Self> {
        Self::in_catalog(root, "apps")
    }

    /// Those of a program of ours instead
    pub fn in_catalog(root: &Path, name: &str) -> Vec<Self> {
        let all = crate::data::matching(root, &format!("assets/locale/*/{name}.po"), "*");
        let read = |(path, language): (PathBuf, String)| {
            Some(Self {
                language,
                own: byo_kit::localized::read(&path)?,
                common: byo_kit::localized::read(&path.with_file_name("common.po")),
            })
        };
        all.into_iter().filter_map(read).collect()
    }

    pub fn find(&self, text: &str) -> Option<&str> {
        let common = self.common.as_ref();
        let own = self.own.find(None, text, None);
        own.or_else(|| common?.find(None, text, None))
    }

    /// What an app is called, for a file that has it as it is
    pub fn of_app<'a>(&'a self, app: &'a App) -> &'a str {
        let found = self.find(&app.name);
        found
            .filter(|n| !n.contains(char::is_control))
            .unwrap_or(&app.name)
    }
}

impl App {
    pub fn entry_name(&self) -> String {
        format!("{}.desktop", self.program)
    }

    /// What is in its `.desktop` file
    pub fn entry(&self) -> String {
        let list = |all: &[String]| all.iter().map(|v| format!("{v};")).collect::<String>();
        let command = |program: &str, arguments: &str| {
            let space = if arguments.is_empty() { "" } else { " " };
            format!("{program}{space}{arguments}")
        };
        let schemes = self.schemes.iter().map(|s| format!("x-scheme-handler/{s}"));
        let types: Vec<String> = self.types.iter().cloned().chain(schemes).collect();
        let actions: Vec<String> = self.action.iter().map(|a| a.name.clone()).collect();
        let hidden = if self.hidden { "true" } else { "" };
        let lines = [
            ("Type", "Application".to_owned()),
            ("Name", self.name.clone()),
            ("GenericName", self.generic_name.clone()),
            ("Comment", self.comment.clone()),
            ("Keywords", list(&self.keywords)),
            ("Icon", self.icon.clone()),
            ("X-BYO-Icon", self.own_icon.clone()),
            ("X-BYO-Accent", self.accent.clone()),
            ("Exec", command(&self.program, &self.arguments)),
            ("Categories", list(&self.categories)),
            ("MimeType", list(&types)),
            ("StartupWMClass", self.id.clone()),
            ("X-BYO-Protocol", "true".to_owned()),
            (
                "X-BYO-Background",
                self.background.map(|m| m.to_string()).unwrap_or_default(),
            ),
            ("X-BYO-Continue", list(&self.continues)),
            ("X-BYO-Share", list(&self.shares)),
            ("OnlyShowIn", "BYO;".to_owned()),
            ("NoDisplay", hidden.to_owned()),
            ("Actions", list(&actions)),
        ];
        let mut text = String::from("[Desktop Entry]\n");
        for (key, value) in lines.iter().filter(|(_, value)| !value.is_empty()) {
            let _ = writeln!(text, "{key}={value}");
        }
        for action in &self.action {
            let program = action.program.as_ref().unwrap_or(&self.program);
            let command = command(program, &action.arguments);
            let (name, label) = (&action.name, &action.label);
            let _ = write!(
                text,
                "\n[Desktop Action {name}]\nName={label}\nExec={command}\n"
            );
        }
        text
    }

    /// The same with its names in other languages, for desktops that don't know our translations
    pub fn translated_entry(&self, root: &Path) -> String {
        let mut entry = self.entry();
        for words in Names::all(root) {
            let find = |text: &str| words.find(text);
            // These files have countries instead of scripts.
            let language = match &*words.language {
                "zh-Hans" => "zh_CN".to_owned(),
                "zh-Hant" => "zh_TW".to_owned(),
                "es-419" => "es_MX".to_owned(),
                other => other.replace('-', "_"),
            };
            let mut new = String::new();
            for line in entry.lines() {
                let _ = writeln!(new, "{line}");
                let Some((key, text)) = line.split_once('=') else {
                    continue;
                };
                let translated = match key {
                    "Name" | "GenericName" | "Comment" => find(text).map(str::to_owned),
                    "Keywords" => find(text.trim_end_matches(';')).map(|t| format!("{t};")),
                    _ => None,
                };
                if let Some(text) = translated.filter(|t| !t.contains(char::is_control)) {
                    let _ = writeln!(new, "{key}[{language}]={text}");
                }
            }
            entry = new;
        }
        entry
    }

    /// What is wrong with what it says about itself
    pub fn mistakes(&self) -> Vec<String> {
        let mut found = Vec::new();
        let words = [&self.id, &self.program, &self.name, &self.comment];
        if words.iter().any(|w| w.trim().is_empty()) || (self.entry && self.icon.is_empty()) {
            found.push("something is empty that has to be there".to_owned());
        }
        let lists = [
            &self.keywords,
            &self.categories,
            &self.types,
            &self.schemes,
            &self.shares,
            &self.continues,
        ];
        let in_lists: Vec<&String> = lists.into_iter().flatten().collect();
        if in_lists.iter().any(|v| v.contains(';')) {
            found.push("nothing in a list can have a “;” in it".to_owned());
        }
        // One line each, or they would be other keys.
        let labels = self.action.iter().flat_map(|a| [&a.label, &a.arguments]);
        let mut all = in_lists.into_iter().chain(words).chain(labels);
        if all.any(|v| v.contains(char::is_control)) {
            found.push("something has more than one line".to_owned());
        }
        let mut names: Vec<&String> = self.action.iter().map(|a| &a.name).collect();
        names.sort();
        if names.windows(2).any(|two| two[0] == two[1]) {
            found.push("two actions have the same name".to_owned());
        }
        found
    }
}

/// Write all entries into a folder, or else those that are next to the apps.
pub fn write_entries(all: &Workspace, folder: Option<&Path>) -> Result<()> {
    for app in all.apps.iter().filter(|a| a.entry) {
        let own = all.root.join("apps").join(&app.folder);
        let folder = folder.unwrap_or(&own);
        crate::write(&folder.join(app.entry_name()), app.entry())?;
    }
    if let Some(folder) = folder {
        for file in folders(&all.root.join(OTHERS))? {
            crate::write(&folder.join(name_of(&file)), crate::read(&file)?)?;
        }
    }
    Ok(())
}
