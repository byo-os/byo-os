//! Desktop entries: files that say which apps are installed, and how to start them.
//! See https://specifications.freedesktop.org/desktop-entry-spec/latest/

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use byo_kit::uri;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    /// The name of its file without `.desktop`, such as `org.gnome.Calculator`
    pub id: String,
    pub name: String,
    pub generic_name: String,
    pub comment: String,
    pub icon: String,
    /// What to use instead if it is there, like the `name` of an `icon` object
    pub own_icon: String,
    /// The color of the tile that it is on, if people want tiles
    pub icon_background: String,
    /// The accent color of its windows, as `#rrggbb`, or nothing
    pub accent: String,
    pub keywords: String,
    pub categories: String,
    /// The MIME types that it can open
    pub types: Vec<String>,
    /// What people can share with it. See `SHARE.md`.
    pub shares: Vec<String>,
    /// What of other devices it can go on with. See `services/together/TOGETHER.md`.
    pub continues: Vec<String>,
    /// What its windows say as their `app-id`, if it isn't its ID
    pub window_class: String,
    pub actions: Vec<Action>,
    /// It can open things, but isn't for menus.
    pub is_hidden: bool,
    /// It has to run in a terminal.
    pub needs_terminal: bool,
    /// What it may still do, if it is locked in. See `SANDBOX.md`.
    pub sandbox: String,
    /// It speaks our protocol.
    pub is_native: bool,
    /// It was made from a website, which may say that it opens anything.
    pub is_web: bool,
    /// While it runs, one can tell it things on D-Bus.
    pub has_bus: bool,
    /// It isn't a program, but something that the window daemon does, such as `show-desktop`.
    pub message: String,
    command: String,
    folder: String,
    path: PathBuf,
}

/// Something else that it can do, such as opening another window
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Action {
    pub id: String,
    pub name: String,
    command: String,
}

type Group = HashMap<String, String>;

/// Languages from the most to the least specific, such as `pt_BR` and `pt`
pub fn languages() -> Vec<String> {
    let names = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"];
    let all = names.iter().filter_map(|n| std::env::var(n).ok());
    let first = all.into_iter().find(|v| !v.is_empty()).unwrap_or_default();
    let mut languages = Vec::new();
    for language in first.split(':') {
        let language = language.split(['.', '@']).next().unwrap_or_default();
        let parts = [language, language.split('_').next().unwrap_or_default()];
        for part in parts {
            if !matches!(part, "" | "C" | "POSIX") && !languages.iter().any(|l| l == part) {
                languages.push(part.to_owned());
            }
        }
    }
    languages
}

fn groups(content: &str) -> HashMap<&str, Group> {
    let mut groups: HashMap<&str, Group> = HashMap::new();
    let mut current = "";
    for line in content.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
        } else if let Some((key, value)) = line.split_once('=')
            && !line.starts_with('#')
        {
            let group = groups.entry(current).or_default();
            let entry = group.entry(key.trim().to_owned());
            entry.or_insert_with(|| unescape(value.trim()));
        }
    }
    groups
}

fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => result.push(' '),
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('r') => {}
            Some('\\') => result.push('\\'),
            // Such as `\;`, which only matters to lists
            Some(other) => result.extend(['\\', other]),
            None => result.push('\\'),
        }
    }
    result
}

/// Files can say anything, but only this is the name of a message.
fn is_message(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

fn list(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').map(str::trim).filter(|v| !v.is_empty())
}

/// Whether it is one like `#b4570b`
fn is_color(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or_default();
    digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

impl App {
    /// `None` if there is nothing to start. `desktops` are what we are called.
    pub fn parse(
        id: &str,
        path: &Path,
        content: &str,
        languages: &[String],
        desktops: &[&str],
    ) -> Option<Self> {
        let groups = groups(content);
        let main = groups.get("Desktop Entry")?;
        let get = |group: &Group, key: &str| group.get(key).cloned().unwrap_or_default();
        let local = |group: &Group, key: &str| {
            let mut found = languages
                .iter()
                .filter_map(|l| group.get(&format!("{key}[{l}]")));
            found.next().cloned().unwrap_or_else(|| get(group, key))
        };
        let is = |key| main.get(key).is_some_and(|v| v == "true" || v == "1");
        if get(main, "Type") != "Application" || is("Hidden") {
            return None;
        }
        let is_for = |key| list(&get(main, key)).any(|d| desktops.contains(&d));
        if is_for("NotShowIn") || (main.contains_key("OnlyShowIn") && !is_for("OnlyShowIn")) {
            return None;
        }
        let command = get(main, "Exec");
        let program = get(main, "TryExec");
        let message = get(main, "X-BYO-Window-Manager");
        let message = Some(message).filter(|m| is_message(m)).unwrap_or_default();
        let is_empty = command.is_empty() && message.is_empty();
        if is_empty || (!program.is_empty() && !exists(&program)) {
            return None;
        }
        let actions = get(main, "Actions");
        let actions = list(&actions).filter_map(|id| {
            let group = groups.get(format!("Desktop Action {id}").as_str())?;
            Some(Action {
                id: id.to_owned(),
                name: local(group, "Name"),
                command: get(group, "Exec"),
            })
        });
        let types = get(main, "MimeType");
        // Only ours know the event for it.
        let shares = Some(get(main, "X-BYO-Share")).filter(|_| is("X-BYO-Protocol"));
        let shares = shares.unwrap_or_default();
        let continues = Some(get(main, "X-BYO-Continue")).filter(|_| is("X-BYO-Protocol"));
        let continues = continues.unwrap_or_default();
        Some(Self {
            id: id.to_owned(),
            name: local(main, "Name"),
            generic_name: local(main, "GenericName"),
            comment: local(main, "Comment"),
            icon: local(main, "Icon"),
            own_icon: get(main, "X-BYO-Icon"),
            icon_background: Some(get(main, "X-BYO-Icon-Background"))
                .filter(|c| is_color(c))
                .unwrap_or_default(),
            accent: Some(get(main, "X-BYO-Accent"))
                .filter(|c| is_color(c))
                .unwrap_or_default(),
            keywords: list(&local(main, "Keywords")).collect::<Vec<_>>().join(" "),
            categories: list(&get(main, "Categories")).collect::<Vec<_>>().join(" "),
            types: list(&types).map(str::to_owned).collect(),
            shares: list(&shares).map(str::to_owned).collect(),
            continues: list(&continues).map(str::to_owned).collect(),
            window_class: get(main, "StartupWMClass"),
            actions: actions.collect(),
            is_hidden: is("NoDisplay"),
            needs_terminal: is("Terminal"),
            sandbox: get(main, "X-BYO-Sandbox"),
            is_native: is("X-BYO-Protocol"),
            is_web: is("X-BYO-Web"),
            has_bus: is("DBusActivatable"),
            message,
            command,
            folder: get(main, "Path"),
            path: path.to_owned(),
        })
    }

    /// How to start it to open `items`, which are paths or URLs. It can take several commands,
    /// as some programs only open one thing at a time.
    pub fn commands(&self, action: Option<&str>, items: &[String]) -> Option<Vec<Vec<String>>> {
        let command = match action {
            Some(id) => &self.actions.iter().find(|a| a.id == id)?.command,
            None => &self.command,
        };
        let words = shlex::split(command)?;
        if words.is_empty() {
            return None;
        }
        let has = |codes: [&str; 2]| words.iter().any(|w| codes.iter().any(|c| w.contains(c)));
        if items.len() > 1 && !has(["%F", "%U"]) && has(["%f", "%u"]) {
            let each = items.iter().map(|item| self.fill(&words, &[item]));
            return Some(each.collect());
        }
        Some(vec![self.fill(&words, &items.iter().collect::<Vec<_>>())])
    }

    fn fill(&self, words: &[String], items: &[&String]) -> Vec<String> {
        let mut filled = Vec::new();
        for word in words {
            match word.as_str() {
                "%F" => filled.extend(items.iter().map(|i| as_path(i))),
                "%U" => filled.extend(items.iter().map(|i| as_url(i))),
                "%i" if !self.icon.is_empty() => {
                    filled.extend(["--icon".into(), self.icon.clone()]);
                }
                "%i" => {}
                word => filled.extend(self.fill_word(word, items.first().copied())),
            }
        }
        filled
    }

    /// `None` if nothing else is in it than something that isn't there.
    fn fill_word(&self, word: &str, item: Option<&String>) -> Option<String> {
        let mut result = String::new();
        let mut chars = word.chars();
        let mut is_missing = false;
        while let Some(c) = chars.next() {
            if c != '%' {
                result.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => result.push('%'),
                Some('f' | 'F') if item.is_some() => result += &as_path(item?),
                Some('u' | 'U') if item.is_some() => result += &as_url(item?),
                Some('c') => result += &self.name,
                Some('k') => result += &self.path.to_string_lossy(),
                _ => is_missing = true,
            }
        }
        (!is_missing || !result.is_empty()).then_some(result)
    }

    /// What its windows say as their `app-id`
    pub fn window_id(&self) -> &str {
        match self.window_class.is_empty() {
            true => &self.id,
            false => &self.window_class,
        }
    }

    pub fn folder(&self) -> Option<&str> {
        Some(self.folder.as_str()).filter(|f| !f.is_empty())
    }
}

pub fn as_path(item: &str) -> String {
    match item.strip_prefix("file://") {
        // There can be a host before the path.
        Some(rest) => uri::decode(&rest[rest.find('/').unwrap_or(0)..]),
        None => item.to_owned(),
    }
}

pub fn as_url(item: &str) -> String {
    if !item.starts_with('/') {
        return item.to_owned();
    }
    let mut url = String::from("file://");
    for byte in item.bytes() {
        match byte {
            b'/' | b'-' | b'.' | b'_' | b'~' => url.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => url.push(byte.into()),
            _ => url += &format!("%{byte:02X}"),
        }
    }
    url
}

/// Whether a program is installed.
pub fn exists(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|p| p.join(program).is_file())
}

/// All files in `folder` and those in it, with their IDs.
pub fn files(folder: &Path) -> Vec<(String, PathBuf)> {
    fn read(folder: &Path, before: &str, files: &mut Vec<(String, PathBuf)>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if path.is_dir() {
                // Links could lead in circles.
                if before.len() < 100 {
                    read(&path, &format!("{before}{name}-"), files);
                }
            } else if let Some(name) = name.strip_suffix(".desktop") {
                files.push((format!("{before}{name}"), path.clone()));
            }
        }
    }
    let mut files_found = Vec::new();
    read(folder, "", &mut files_found);
    files_found
}
