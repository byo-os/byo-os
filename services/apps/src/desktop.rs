//! Desktop entries: files that say which apps are installed, and how to start them.
//! See https://specifications.freedesktop.org/desktop-entry-spec/latest/

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use byo_kit::component::is_installed as exists;
use byo_kit::localized::Domain;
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
    /// After how many minutes it wants to do something in the background again, see `wake.rs`
    pub background: Option<u32>,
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
    /// Whether it opens another window
    pub is_new_window: bool,
    command: String,
}

type Group = HashMap<String, String>;

/// What is in the `app.toml` files of our apps, in other languages
const NAMES: Domain = Domain("apps");

/// Languages from the most to the least specific, such as `pt_BR` and `pt`. `chosen` is `language` of the `region`,
/// and empty for those of the system.
pub fn languages(chosen: &str) -> Vec<String> {
    let mut languages: Vec<String> = Vec::new();
    for language in byo_kit::language::wanted(chosen) {
        // These files have countries instead of scripts.
        let name = match language.as_str() {
            "zh-Hans" => "zh_CN".to_owned(),
            "zh-Hant" => "zh_TW".to_owned(),
            other => other.replace('-', "_"),
        };
        let main = match language.as_str() {
            // `mn` is in Cyrillic, which not everyone reads who reads this. It is in the list itself if it is wanted.
            "mn-Mong" => String::new(),
            _ => name.split('_').next().unwrap_or_default().to_owned(),
        };
        for part in [name, main] {
            if !matches!(part.as_str(), "" | "C" | "POSIX") && !languages.contains(&part) {
                languages.push(part);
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
        let is = |key| main.get(key).is_some_and(|v| v == "true" || v == "1");
        // Those of our apps aren't in the files, but in a catalog.
        let is_ours = is("X-BYO-Protocol") && get(main, "Exec").starts_with("byo-");
        let local = |group: &Group, key: &str| {
            let mut found = languages
                .iter()
                .filter_map(|l| group.get(&format!("{key}[{l}]")));
            let found = found.next().cloned();
            found.unwrap_or_else(|| match get(group, key) {
                text if is_ours && !text.is_empty() => NAMES.of(&text).to_owned(),
                text => text,
            })
        };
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
                is_new_window: ["new-window", "NewWindow"].contains(&id)
                    || get(group, "Name") == "New Window",
                command: get(group, "Exec"),
            })
        });
        let keywords = get(main, "Keywords");
        // The catalog has all of ours as one text. In English, too, as some people are used to that.
        let translated = Some(keywords.trim_end_matches(';')).filter(|k| is_ours && !k.is_empty());
        let translated = translated
            .map(|k| NAMES.of(k))
            .filter(|t| !keywords.starts_with(t));
        let keywords = match translated {
            Some(translated) => format!("{translated};{keywords}"),
            None => local(main, "Keywords"),
        };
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
            keywords: list(&keywords).collect::<Vec<_>>().join(" "),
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
            background: Some(get(main, "X-BYO-Background"))
                .filter(|_| is("X-BYO-Protocol"))
                .and_then(|m| m.parse().ok())
                .map(|m: u32| m.clamp(15, 24 * 60)),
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
        Some(rest) => match uri::to_path(rest) {
            Some(path) => path.to_string_lossy().into_owned(),
            None => uri::decode(rest),
        },
        None => item.to_owned(),
    }
}

pub fn as_url(item: &str) -> String {
    let path = Path::new(item);
    match path.is_absolute() {
        true => uri::of_path(path),
        false => item.to_owned(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_script() {
        assert_eq!(languages("mn-Mong zh-Hans"), ["mn_Mong", "zh_CN", "zh"]);
        assert_eq!(languages("mn-Mong mn"), ["mn_Mong", "mn"]);
        assert_eq!(languages("pt-BR")[..2], ["pt_BR", "pt"]);
    }
}
